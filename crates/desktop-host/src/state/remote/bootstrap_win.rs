//! Windows OpenSSH 远端平台探测与 `.zip` 压缩包 PowerShell 流式安装辅助。

use std::path::Path;
use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use super::RemoteHost;
use super::bootstrap_relay::{RemotePlatform, parse_remote_platform};
use super::transport::{SshCommandOpts, spawn_error_message};

/// 通过 Windows OpenSSH PowerShell 探测远端 OS 与架构。
pub(crate) async fn probe_windows_remote_platform(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
) -> Result<RemotePlatform, String> {
    let mut argv = Vec::new();
    let bin = super::transport::resolve_ssh_tool("ssh", host.ssh_bin.as_deref());
    let clean_pw = password
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let opts = SshCommandOpts {
        use_password: clean_pw.is_some(),
        known_hosts_file: kh,
        strict_host_key: Some("yes"),
        ..Default::default()
    };
    let base_argv = super::transport::ssh_argv_with_options(host, "echo __WIN__", &opts);
    let dd = base_argv
        .iter()
        .position(|a| a == "--")
        .unwrap_or(base_argv.len());
    argv.extend_from_slice(&base_argv[1..dd]);
    argv.push("--".into());
    argv.push("powershell -NoProfile -NonInteractive -Command \"Write-Output $env:OS; Write-Output ([System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture)\"".into());

    let mut cmd = tokio::process::Command::new(&bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.args(&argv)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let _guard = clean_pw
        .map(super::askpass::AskpassGuard::new)
        .transpose()?
        .inspect(|g| g.apply_to(&mut cmd));
    let out = tokio::time::timeout(Duration::from_secs(12), cmd.output())
        .await
        .map_err(|_| "Windows 远端探测超时".to_string())?
        .map_err(|e| spawn_error_message(&bin, e))?;
    if !out.status.success() {
        return Err("非 Windows PowerShell OpenSSH".to_string());
    }
    parse_remote_platform(&String::from_utf8_lossy(&out.stdout)).map_err(|(_, msg)| msg)
}

/// 通过 SSH `stdin` Base64 流式推送 `.zip` 至 Windows 远端并用 PowerShell 解压安装到 `%USERPROFILE%\.local\bin\zhuye.exe`。
pub(crate) async fn stream_windows_zip_over_ssh(
    host: &RemoteHost,
    password: Option<&str>,
    kh: Option<String>,
    archive_path: &Path,
) -> Result<String, String> {
    let raw = tokio::fs::read(archive_path)
        .await
        .map_err(|e| format!("读取本地 Windows ZIP 失败: {e}"))?;
    let b64 = crate::domain::codec::base64_encode(&raw);
    let ps_script = "$ErrorActionPreference='Stop'; \
        $tmp=Join-Path $env:TEMP ('zhuye-relay-' + [Guid]::NewGuid().ToString('N')); \
        New-Item -ItemType Directory -Path $tmp | Out-Null; \
        try { \
          $b64=[Console]::In.ReadToEnd().Trim(); \
          $zip=Join-Path $tmp 'pkg.zip'; \
          [IO.File]::WriteAllBytes($zip, [Convert]::FromBase64String($b64)); \
          Expand-Archive -Path $zip -DestinationPath $tmp -Force; \
          $bin=Get-ChildItem -Path $tmp -Filter 'zhuye.exe' -Recurse | Select-Object -First 1; \
          if (-not $bin) { throw 'zhuye.exe missing inside zip' }; \
          $dest=Join-Path $env:USERPROFILE '.local\\bin'; \
          New-Item -ItemType Directory -Force -Path $dest | Out-Null; \
          $dstBin=Join-Path $dest 'zhuye.exe'; \
          Copy-Item -Path $bin.FullName -Destination $dstBin -Force; \
          & $dstBin --version \
        } finally { Remove-Item -Recurse -Force $tmp -ErrorAction SilentlyContinue }";
    let clean_pw = password
        .map(|s| s.trim_end_matches(['\r', '\n']))
        .filter(|s| !s.is_empty());
    let opts = SshCommandOpts {
        use_password: clean_pw.is_some(),
        known_hosts_file: kh,
        strict_host_key: Some("yes"),
        ..Default::default()
    };
    let base_argv = super::transport::ssh_argv_with_options(host, "echo", &opts);
    let bin = base_argv[0].clone();
    let dd = base_argv
        .iter()
        .position(|a| a == "--")
        .unwrap_or(base_argv.len());
    let mut cmd = tokio::process::Command::new(&bin);
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    cmd.args(&base_argv[1..dd])
        .arg("--")
        .arg(format!("powershell -NoProfile -Command \"{ps_script}\""))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let guard = clean_pw
        .map(super::askpass::AskpassGuard::new)
        .transpose()?
        .inspect(|g| g.apply_to(&mut cmd));
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    if let Some(mut stdin) = child.stdin.take() {
        stdin
            .write_all(b64.as_bytes())
            .await
            .map_err(|e| format!("推送 Windows 安装包失败: {e}"))?;
        let _ = stdin.shutdown().await;
    }
    let out = tokio::time::timeout(Duration::from_secs(180), child.wait_with_output())
        .await
        .map_err(|_| "Windows 远端推送安装超时".to_string())?
        .map_err(|e| format!("等待 Windows 远端安装失败: {e}"))?;
    drop(guard);
    if !out.status.success() {
        return Err(format!(
            "Windows SSH 推送安装失败: {}",
            String::from_utf8_lossy(&out.stderr).trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("installed")
        .trim()
        .to_string())
}
