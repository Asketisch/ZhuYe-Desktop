//! SSH 远程工作区代理执行器（复用 Unix ControlMaster、Windows `CREATE_NO_WINDOW` 与 `known_hosts` 校验）。

use std::process::Stdio;
use std::time::Duration;

use tokio::io::AsyncWriteExt;

use super::RemoteHost;
use super::known_hosts::ensure_host_trusted_for_cli;
use super::transport::{
    SshCommandOpts, prepare_ssh_command_with_opts, sh_quote, spawn_error_message, unix_control_path,
};

/// 远端工作区命令执行结果。
pub(crate) struct RemoteCmdOutput {
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
    pub code: Option<i32>,
    pub success: bool,
}

/// 校验传入远端的相对/绝对工作区子路径不含空字符、控制符与 `..` 父级逃逸片段。
pub(crate) fn validate_remote_rel_path(path: &str) -> Result<(), String> {
    if path.contains('\0') {
        return Err("路径不能包含空字节".into());
    }
    let normalized = path.replace('\\', "/");
    if normalized.split('/').any(|seg| seg == "..") {
        return Err(format!("路径禁止包含 '..': {path}"));
    }
    Ok(())
}

/// 构造 POSIX sh 路径沙盒解析前导：定界 `$root`（规范路径）并将 `$target` 严格约束在 `$root` 内。
pub(crate) fn remote_target_guard_script(
    cwd: &str,
    rel_or_abs: Option<&str>,
    allow_missing_leaf: bool,
) -> Result<String, String> {
    let trimmed_cwd = cwd.trim();
    if trimmed_cwd.is_empty() {
        return Err("远程会话尚未确定工作目录".into());
    }
    let req = rel_or_abs.map(str::trim).unwrap_or("");
    if !req.is_empty() {
        validate_remote_rel_path(req)?;
    }
    let allow_flag = if allow_missing_leaf { "1" } else { "0" };
    Ok(format!(
        "_canon_dir() {{ (cd -P -- \"$1\" 2>/dev/null && pwd -P); }}\n\
         root=$(_canon_dir {}) || {{ echo 'remote workspace not accessible' >&2; exit 42; }}\n\
         req={}\n\
         if [ -z \"$req\" ]; then\n\
           raw=\"$root\"\n\
         else\n\
           case \"$req\" in\n\
             /*) raw=\"$req\" ;;\n\
             *) raw=\"$root/$req\" ;;\n\
           esac\n\
         fi\n\
         if [ -d \"$raw\" ]; then\n\
           target=$(_canon_dir \"$raw\") || {{ echo 'cannot resolve dir' >&2; exit 43; }}\n\
         elif [ -e \"$raw\" ] || [ \"{allow_flag}\" = \"1\" ]; then\n\
           pdir=$(dirname -- \"$raw\")\n\
           if [ \"{allow_flag}\" = \"1\" ] && [ ! -d \"$pdir\" ]; then mkdir -p -- \"$pdir\" || exit 43; fi\n\
           pcanon=$(_canon_dir \"$pdir\") || {{ echo 'parent dir outside workspace' >&2; exit 43; }}\n\
           base=$(basename -- \"$raw\")\n\
           target=\"$pcanon/$base\"\n\
           if [ -L \"$raw\" ]; then\n\
             if [ -d \"$raw\" ]; then lcanon=$(_canon_dir \"$raw\"); else ldir=$(dirname -- \"$(readlink \"$raw\" 2>/dev/null || echo \"$pcanon\")\"); case \"$ldir\" in /*) ;; *) ldir=\"$pcanon/$ldir\" ;; esac; lcanon=$(_canon_dir \"$ldir\"); fi\n\
             case \"$lcanon\" in \"$root\"|\"$root\"/*) ;; *) echo 'symlink escapes workspace' >&2; exit 43 ;; esac\n\
           fi\n\
         else\n\
           echo \"path not found: $raw\" >&2; exit 44;\n\
         fi\n\
         case \"$target\" in\n\
           \"$root\"|\"$root\"/*) ;;\n\
           *) echo \"path escapes remote workspace: $target\" >&2; exit 43 ;;\n\
         esac\n",
        sh_quote(trimmed_cwd),
        sh_quote(req)
    ))
}

/// 在远程主机执行一次性工作区/Git 脚本（自动启用 Unix ControlMaster 与 Windows 无窗模式）。
pub(crate) async fn run_remote_ws_cmd(
    host: &RemoteHost,
    password: Option<&str>,
    script: &str,
    stdin_bytes: Option<&[u8]>,
    timeout: Duration,
) -> Result<RemoteCmdOutput, String> {
    let kh = ensure_host_trusted_for_cli(host).await?;
    let opts = SshCommandOpts {
        known_hosts_file: kh.clone(),
        strict_host_key: kh.as_ref().map(|_| "yes"),
        control_path: unix_control_path(),
        ..Default::default()
    };
    let (mut cmd, bin, guard) = prepare_ssh_command_with_opts(host, script, password, opts)?;
    if stdin_bytes.is_none() {
        cmd.stdin(Stdio::null());
    }
    let mut child = cmd.spawn().map_err(|e| spawn_error_message(&bin, e))?;
    if let Some(bytes) = stdin_bytes
        && let Some(mut stdin) = child.stdin.take()
    {
        stdin
            .write_all(bytes)
            .await
            .map_err(|e| format!("写入远端标准输入失败: {e}"))?;
        let _ = stdin.shutdown().await;
    }
    let out = tokio::time::timeout(timeout, child.wait_with_output())
        .await
        .map_err(|_| "远端工作区命令执行超时".to_string())?
        .map_err(|e| format!("读取远端工作区命令输出失败: {e}"))?;
    drop(guard);
    Ok(RemoteCmdOutput {
        code: out.status.code(),
        success: out.status.success(),
        stdout: out.stdout,
        stderr: out.stderr,
    })
}
