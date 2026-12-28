//! 进程级 PATH 补全 —— GUI 启动环境修复（对齐 ZCode 的
//! `runtimeLoginShellEnvCapture` 方案）。
//!
//! 从 Finder/Dock/登录项启动的 macOS GUI 进程，PATH 只有 launchd 最小集
//! （`/usr/bin:/bin:/usr/sbin:/sbin`），用户 shell profile 里追加的目录
//! （homebrew `/usr/local/bin`、nvm 等）全部缺失。agent bash 工具
//! （`zhuye-tools::BashTool`）`env_clear` 后从本进程白名单拷贝 PATH，
//! MCP stdio / LSP 同样如此 —— 结果是「GUI 里 agent 拿不到 node，
//! 终端里一切正常」（2026-11 会话实证：node 在 `/usr/local/bin`）。
//!
//! 两级修复：
//! 1. **快路径**（同步，无进程派生）：PATH 缺 bootstrap 集里的常见目录时
//!    立即合并（覆盖 homebrew / 本机 node 场景）；
//! 2. **慢路径**（后台线程，不阻塞启动）：`$SHELL -ilc 'env -0'` 采样
//!    login+interactive shell 的完整环境（4s 超时、独立进程组），取其中
//!    PATH 与进程 PATH 合并 —— 覆盖 nvm 这类只在 interactive rc 注入的
//!    版本管理器；失败静默（快路径结果兜底）。
//!
//! 只补 PATH：bash 白名单只透传 PATH/HOME/LANG/LC_ALL/USER/SHELL/TMPDIR，
//! 快照里的其他键（NODE_OPTIONS 等）没有消费方，也不该引入 runtime。
//! `ZHUYE_NO_PATH_FIX=1` 为逃生开关。

/// unix bootstrap PATH 目录（桌面 GUI 从 launchd / .desktop 启动时补充常见工具目录）。
#[cfg(target_os = "macos")]
const BOOTSTRAP_DIRS: &[&str] = &[
    "/usr/local/bin",
    "/opt/homebrew/bin",
    "/usr/bin",
    "/bin",
    "/usr/sbin",
    "/sbin",
];
#[cfg(target_os = "linux")]
const BOOTSTRAP_DIRS: &[&str] = &[
    "/usr/local/bin",
    "/home/linuxbrew/.linuxbrew/bin",
    "/usr/bin",
    "/bin",
];
#[cfg(not(any(target_os = "macos", target_os = "linux")))]
const BOOTSTRAP_DIRS: &[&str] = &[];

#[cfg(windows)]
const PATH_SEPARATOR: char = ';';
#[cfg(not(windows))]
const PATH_SEPARATOR: char = ':';

/// 采样输出的定界标记（`BEGIN\0VAR=v\0…END`）。
#[cfg_attr(not(unix), allow(dead_code))]
const ENV_BEGIN_MARKER: &[u8] = b"__ZHUYE_ENV_BEGIN__";
#[cfg_attr(not(unix), allow(dead_code))]
const ENV_END_MARKER: &[u8] = b"__ZHUYE_ENV_END__";

use parking_lot::RwLock;
use std::collections::HashMap;
use std::sync::LazyLock;

/// 解析后的进程扩展 `PATH` 快照（避免在多线程环境中 `unsafe { std::env::set_var }` 引发数据竞争 UB）。
static EFFECTIVE_PATH: LazyLock<RwLock<Option<String>>> = LazyLock::new(|| RwLock::new(None));

/// 返回当前生效的扩展 `PATH`（优先返回 `fix_process_path` 快照，否则回退进程当前 `PATH`）。
pub fn effective_path() -> Option<String> {
    if let Some(cached) = EFFECTIVE_PATH.read().as_ref() {
        return Some(cached.clone());
    }
    std::env::var("PATH").ok().filter(|p| !p.is_empty())
}

/// 若给定子进程环境变量映射未显式覆盖 `PATH`，则注入当前生效的扩展 `PATH`。
pub(crate) fn inject_effective_path(env: &mut HashMap<String, String>) {
    if !env.contains_key("PATH")
        && let Some(path) = effective_path()
    {
        env.insert("PATH".to_string(), path);
    }
}

/// 启动期调用一次：跨平台补全托管运行时/常见用户工具目录；Unix 下额外后台采样登录 Shell PATH。
pub fn fix_process_path() {
    if std::env::var_os("ZHUYE_NO_PATH_FIX").is_some_and(|v| v == "1") {
        tracing::info!("[path-fix] ZHUYE_NO_PATH_FIX=1, skipping");
        return;
    }
    let current = std::env::var("PATH").unwrap_or_default();
    let extra = runtime_bin_dirs();
    let extra_refs: Vec<&str> = BOOTSTRAP_DIRS
        .iter()
        .copied()
        .chain(extra.iter().map(String::as_str))
        .collect();
    let fast_merged = merge_path(&current, &extra_refs);
    set_path(&fast_merged);

    #[cfg(unix)]
    {
        if !current
            .split(PATH_SEPARATOR)
            .any(|d| d == "/usr/local/bin" || d == "/opt/homebrew/bin")
        {
            tracing::info!(
                before = %current,
                after = %fast_merged,
                "[path-fix] bootstrap PATH merged (desktop minimal PATH detected)"
            );
        }
        // 慢路径:后台采样用户 login+interactive shell 环境(覆盖 nvm 等)，结果仅写入受锁保护快照。
        std::thread::Builder::new()
            .name("zhuye-path-snapshot".into())
            .spawn(|| match capture_login_shell_path() {
                Ok(snapshot_path) => {
                    let current = effective_path().unwrap_or_default();
                    let extra = runtime_bin_dirs();
                    let current_parts: Vec<&str> = current
                        .split(PATH_SEPARATOR)
                        .chain(extra.iter().map(String::as_str))
                        .collect();
                    let merged = merge_path(&snapshot_path, &current_parts);
                    set_path(&merged);
                    tracing::info!("[path-fix] login shell PATH applied");
                }
                Err(error) => {
                    tracing::warn!(
                        error = %error,
                        "[path-fix] login shell env capture failed; keeping fast-path PATH"
                    );
                }
            })
            .ok();
    }
}

fn runtime_bin_dirs() -> Vec<String> {
    let mut dirs = vec![
        zhuye_config::paths::data_path_or_relative(&[
            "runtimes",
            "playwright-cli",
            "node_modules",
            ".bin",
        ])
        .to_string_lossy()
        .into_owned(),
    ];
    let home = std::env::var_os("HOME")
        .filter(|v| !v.is_empty())
        .or_else(|| std::env::var_os("USERPROFILE").filter(|v| !v.is_empty()));
    if let Some(home) = home {
        let h = std::path::PathBuf::from(home);
        dirs.push(
            h.join(".npm-global")
                .join("bin")
                .to_string_lossy()
                .into_owned(),
        );
        dirs.push(h.join(".local").join("bin").to_string_lossy().into_owned());
        dirs.push(h.join(".cargo").join("bin").to_string_lossy().into_owned());
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").filter(|v| !v.is_empty()) {
            dirs.push(
                std::path::PathBuf::from(appdata)
                    .join("npm")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        if let Some(local) = std::env::var_os("LOCALAPPDATA").filter(|v| !v.is_empty()) {
            dirs.push(
                std::path::PathBuf::from(&local)
                    .join("Programs")
                    .join("nodejs")
                    .to_string_lossy()
                    .into_owned(),
            );
            dirs.push(
                std::path::PathBuf::from(local)
                    .join("Programs")
                    .join("Git")
                    .join("usr")
                    .join("bin")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        if let Some(sysroot) = std::env::var_os("SystemRoot").filter(|v| !v.is_empty()) {
            dirs.push(
                std::path::PathBuf::from(sysroot)
                    .join("System32")
                    .join("OpenSSH")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
        if let Some(pf) = std::env::var_os("ProgramFiles").filter(|v| !v.is_empty()) {
            dirs.push(
                std::path::PathBuf::from(pf)
                    .join("Git")
                    .join("usr")
                    .join("bin")
                    .to_string_lossy()
                    .into_owned(),
            );
        }
    }
    dirs
}

/// 安全写回扩展 `PATH` 内存快照（不再修改全局进程环境，消除多线程 env 竞争）。
fn set_path(value: &str) {
    *EFFECTIVE_PATH.write() = Some(value.to_string());
}

/// 按当前平台分隔符（Windows `;`、Unix `:`）合并 PATH 条目并去重保序。
fn merge_path(existing: &str, additions: &[&str]) -> String {
    merge_path_with_sep(existing, additions, PATH_SEPARATOR)
}

fn merge_path_with_sep(existing: &str, additions: &[&str], sep: char) -> String {
    let mut seen = std::collections::HashSet::new();
    let mut parts = Vec::new();
    for part in existing.split(sep).chain(additions.iter().copied()) {
        if part.is_empty() || part.chars().all(|c| c == sep) || !seen.insert(part) {
            continue;
        }
        parts.push(part);
    }
    let mut sep_buf = [0u8; 4];
    let sep_str = sep.encode_utf8(&mut sep_buf);
    parts.join(sep_str)
}

/// 采样用户 shell 的 PATH（macOS / Linux 共用）。
#[cfg(unix)]
fn capture_login_shell_path() -> Result<String, String> {
    use std::io::Read;
    use std::os::unix::process::CommandExt;
    use std::process::{Command, Stdio};

    let shell = ["$SHELL", "/bin/zsh", "/bin/bash", "/bin/sh"]
        .into_iter()
        .find_map(|candidate| {
            let path = if candidate == "$SHELL" {
                std::env::var("SHELL").ok()?
            } else {
                candidate.to_string()
            };
            std::path::Path::new(&path).is_file().then_some(path)
        })
        .ok_or_else(|| "no shell candidate found".to_string())?;
    let interactive = shell.ends_with("/zsh") || shell.ends_with("/bash");
    let script = format!(
        "printf '%s\\0' '{begin}'; env -0; printf '%s\\0' '{end}'",
        begin = String::from_utf8_lossy(ENV_BEGIN_MARKER),
        end = String::from_utf8_lossy(ENV_END_MARKER),
    );

    let mut command = Command::new(&shell);
    command
        .args(if interactive {
            vec!["-ilc", script.as_str()]
        } else {
            vec!["-lc", script.as_str()]
        })
        .env("PATH", {
            let current = std::env::var("PATH").unwrap_or_default();
            merge_path(&current, BOOTSTRAP_DIRS)
        })
        .env("TERM", "dumb")
        .env("CI", "1")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        // SAFETY:仅设置子进程的进程组标志;无并发副作用。
        .process_group(0);

    let mut child = command.spawn().map_err(|e| format!("spawn {shell}: {e}"))?;
    let mut stdout = child
        .stdout
        .take()
        .ok_or_else(|| "capture stdout unavailable".to_string())?;
    // 后台并发排空 stdout，避免用户 shell 输出超过 64KiB 管道缓冲区时死锁等待，同时封顶缓冲防 OOM。
    let reader = std::thread::Builder::new()
        .name("zhuye-path-stdout".into())
        .spawn(move || {
            const MAX_ENV_CAPTURE_BYTES: usize = 512 * 1024;
            let mut out = Vec::with_capacity(4096);
            let mut chunk = [0u8; 8192];
            loop {
                match stdout.read(&mut chunk) {
                    Ok(0) => return Ok(out),
                    Ok(n) => {
                        let room = MAX_ENV_CAPTURE_BYTES.saturating_sub(out.len());
                        if room > 0 {
                            out.extend_from_slice(&chunk[..n.min(room)]);
                        }
                    }
                    Err(e) => return Err(e),
                }
            }
        })
        .map_err(|e| format!("spawn stdout reader: {e}"))?;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(4);
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Ok(None) => {
                // 修复原因/依据：已设置 process_group(0)，超时必须向负 pid 进程组发 SIGKILL，避免 shell 子孙进程滞留。
                let pid = child.id() as i32;
                if pid > 0 {
                    // SAFETY: 对刚派生且自建进程组的子进程组发送 SIGKILL。
                    unsafe {
                        libc::kill(-pid, libc::SIGKILL);
                    }
                }
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("{shell} env capture timed out after 4s"));
            }
            Err(error) => return Err(format!("wait {shell}: {error}")),
        }
    }
    let output = reader
        .join()
        .map_err(|_| "stdout reader panicked".to_string())?
        .map_err(|e| format!("read capture output: {e}"))?;
    parse_snapshot_path(&output).ok_or_else(|| "env capture output missing PATH".to_string())
}

/// 从 `BEGIN\0VAR=v\0…END` 形态的采样输出里取 `PATH` 的值。
///
/// 非 macOS 下生产路径无调用者(采样 shell 是 darwin 专属),但单测跨平台
/// 复用 —— 放行 dead_code,免得非 mac 平台编译出无意义警告。
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
fn parse_snapshot_path(output: &[u8]) -> Option<String> {
    let begin = output
        .windows(ENV_BEGIN_MARKER.len() + 1)
        .position(|w| w.starts_with(ENV_BEGIN_MARKER) && w[ENV_BEGIN_MARKER.len()] == 0)?;
    let rest = &output[begin + ENV_BEGIN_MARKER.len() + 1..];
    let end = rest
        .windows(ENV_END_MARKER.len())
        .position(|w| w == ENV_END_MARKER)
        .unwrap_or(rest.len());
    rest[..end]
        .split(|byte| *byte == 0)
        .filter_map(|entry| entry.strip_prefix(b"PATH=".as_slice()))
        .next()
        .map(|value| String::from_utf8_lossy(value).into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merge_path_appends_and_dedups_preserving_order() {
        let merged = merge_path(
            "/usr/bin:/bin",
            &["/usr/local/bin", "/bin", "/opt/homebrew/bin"],
        );
        assert_eq!(merged, "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin");
    }

    #[test]
    fn merge_path_skips_empty_segments() {
        let merged = merge_path("/usr/bin::/bin", &[":", "/bin"]);
        assert_eq!(merged, "/usr/bin:/bin");
    }

    #[test]
    fn merge_path_is_idempotent() {
        let first = merge_path("/usr/bin", &["/bin", "/usr/local/bin"]);
        assert_eq!(merge_path(&first, &["/bin", "/usr/local/bin"]), first);
    }

    #[test]
    fn parse_snapshot_path_extracts_value() {
        let output = b"noise\n__ZHUYE_ENV_BEGIN__\0HOME=/Users/x\0PATH=/usr/local/bin:/bin\0LANG=en\0__ZHUYE_ENV_END__\0";
        assert_eq!(
            parse_snapshot_path(output).as_deref(),
            Some("/usr/local/bin:/bin")
        );
    }

    #[test]
    fn merge_path_supports_windows_semicolon_separator() {
        let merged = merge_path_with_sep(
            "C:\\Windows\\System32;;C:\\Tools",
            &[";", "C:\\Tools", "C:\\Program Files\\nodejs"],
            ';',
        );
        assert_eq!(
            merged,
            "C:\\Windows\\System32;C:\\Tools;C:\\Program Files\\nodejs"
        );
    }

    #[test]
    fn parse_snapshot_path_returns_none_without_marker() {
        assert_eq!(parse_snapshot_path(b"PATH=/bin\0"), None);
    }
}
