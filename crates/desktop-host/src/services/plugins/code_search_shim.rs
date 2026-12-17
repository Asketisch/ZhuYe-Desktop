//! `code-search` 插件内嵌资源暂存、二进制 shim 探测/编译与 `--mcp-code-search` stdio 入口。

use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;

use serde_json::{Value, json};
use zhuye_code_search::config::{
    BootTarget, DegradeReason, EnvSnapshot, UPSTREAM_MCP_BIN, resolve_boot_target,
};
use zhuye_code_search::local::{LocalProxyConfig, run_local_proxy};
use zhuye_code_search::protocol::degraded_response;
use zhuye_code_search::remote::RemoteClient;

use crate::domain::download_mirrors::current_plugin_target_triple;
use crate::error::{HostError, HostResult};
use crate::state::MinimalAgent;

pub(super) const EMBEDDED_PLUGIN_TOML: &str =
    include_str!("../../../../../zhuye-agent/plugins/code-search/plugin.toml");
const EMBEDDED_MCP_JSON: &str =
    include_str!("../../../../../zhuye-agent/plugins/code-search/.mcp.json");
const EMBEDDED_CMD_SEARCH: &str =
    include_str!("../../../../../zhuye-agent/plugins/code-search/commands/code-search.md");
const EMBEDDED_CMD_INDEX: &str =
    include_str!("../../../../../zhuye-agent/plugins/code-search/commands/code-index.md");
const EMBEDDED_SKILL_MD: &str =
    include_str!("../../../../../zhuye-agent/plugins/code-search/skills/code-search/SKILL.md");

pub(super) const SHIM_BIN_NAME: &str = "zhuye-code-search-server";
pub(super) const COIDX_BUILD_BIN: &str = "coidx-build-index";

pub(super) fn exe_file_name(base: &str) -> String {
    if cfg!(windows) {
        format!("{base}.exe")
    } else {
        base.to_string()
    }
}

pub(super) fn is_desktop_cli_executable(path: &Path) -> bool {
    let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
        return false;
    };
    let in_deps = path
        .parent()
        .and_then(|p| p.file_name())
        .and_then(|n| n.to_str())
        == Some("deps");
    !in_deps && stem.eq_ignore_ascii_case("zhuye-desktop")
}

pub(super) fn find_submodule_manifest(agent: &MinimalAgent) -> Option<PathBuf> {
    let mut candidates = Vec::new();
    let ws = agent.workspace();
    if !ws.as_os_str().is_empty() {
        candidates.push(ws.join("zhuye-agent/Cargo.toml"));
    }
    if let Ok(cwd) = std::env::current_dir() {
        for anc in cwd.ancestors().take(4) {
            candidates.push(anc.join("zhuye-agent/Cargo.toml"));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        for anc in exe.ancestors().take(6) {
            candidates.push(anc.join("zhuye-agent/Cargo.toml"));
        }
    }
    candidates.into_iter().find(|manifest| {
        manifest.is_file()
            && manifest.parent().is_some_and(|root| {
                root.join("crates/integrations/code-search/Cargo.toml")
                    .is_file()
            })
    })
}

pub(super) fn discover_prebuilt_shim(
    agent: &MinimalAgent,
    install_path: Option<&Path>,
) -> Option<PathBuf> {
    let bin_name = exe_file_name(SHIM_BIN_NAME);
    let triple = current_plugin_target_triple();
    let mut dirs = Vec::new();
    if let Some(inst) = install_path {
        if let Some(t) = triple {
            dirs.push(inst.join("bin").join(t));
        }
        dirs.push(inst.join("bin"));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(parent) = exe.parent()
    {
        dirs.push(parent.to_path_buf());
    }
    if let Some(manifest) = find_submodule_manifest(agent)
        && let Some(sub_root) = manifest.parent()
    {
        if let Some(t) = triple {
            dirs.push(sub_root.join("plugins/code-search/bin").join(t));
        }
        dirs.push(sub_root.join("plugins/code-search/bin"));
        if let Some(repo_root) = sub_root.parent() {
            for prof in ["release", "release-fast", "debug"] {
                dirs.push(repo_root.join("target").join(prof));
            }
        }
        for prof in ["release", "release-fast", "debug"] {
            dirs.push(sub_root.join("target").join(prof));
        }
    }
    if let Some(path_var) = std::env::var_os("PATH") {
        dirs.extend(std::env::split_paths(&path_var));
    }
    dirs.into_iter()
        .map(|d| d.join(&bin_name))
        .find(|cand| cand.is_file())
}

pub(super) fn detect_installed_mcp_target(
    install_path: &Path,
) -> (Option<String>, Option<String>, bool) {
    let mcp_path = install_path.join(".mcp.json");
    if let Ok(raw) = std::fs::read_to_string(&mcp_path)
        && let Ok(parsed) = serde_json::from_str::<Value>(&raw)
        && let Some(server) = parsed.get("code-search")
        && let Some(cmd) = server.get("command").and_then(Value::as_str)
    {
        let uses_cli = server
            .get("args")
            .and_then(Value::as_array)
            .is_some_and(|arr| arr.iter().any(|v| v.as_str() == Some("--mcp-code-search")));
        if uses_cli {
            let cmd_path = PathBuf::from(cmd);
            let exists = cmd_path.is_file();
            return (
                Some("desktop-cli".to_string()),
                Some(cmd.to_string()),
                exists,
            );
        }
    }
    let bin_name = exe_file_name(SHIM_BIN_NAME);
    let mut candidates = Vec::new();
    if let Some(t) = current_plugin_target_triple() {
        candidates.push(install_path.join("bin").join(t).join(&bin_name));
    }
    candidates.push(install_path.join("bin").join(&bin_name));
    if let Some(found) = candidates.into_iter().find(|p| p.is_file()) {
        return (
            Some("binary".to_string()),
            Some(found.display().to_string()),
            true,
        );
    }
    (None, None, false)
}

pub(super) async fn build_shim_from_submodule(manifest_path: &Path) -> HostResult<PathBuf> {
    let manifest_owned = manifest_path.to_path_buf();
    let mut cmd = tokio::process::Command::new("cargo");
    crate::win_process::apply_windows_no_window_tokio(&mut cmd);
    let output = cmd
        .arg("build")
        .arg("--release")
        .arg("--manifest-path")
        .arg(&manifest_owned)
        .arg("-p")
        .arg("zhuye-code-search")
        .arg("--bin")
        .arg(SHIM_BIN_NAME)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .output()
        .await
        .map_err(|e| HostError {
            msg: format!("执行 cargo build zhuye-code-search 失败: {e}"),
        })?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail = stderr
            .lines()
            .rev()
            .take(6)
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
            .collect::<Vec<_>>()
            .join(" | ");
        return Err(HostError {
            msg: format!("构建 zhuye-code-search-server 失败: {tail}"),
        });
    }
    let bin_name = exe_file_name(SHIM_BIN_NAME);
    let sub_root = manifest_owned.parent().unwrap_or_else(|| Path::new("."));
    let mut candidates = vec![sub_root.join("target/release").join(&bin_name)];
    if let Some(parent_root) = sub_root.parent() {
        candidates.push(parent_root.join("target/release").join(&bin_name));
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| HostError {
            msg: "cargo build 成功但未定位到 zhuye-code-search-server 产物".into(),
        })
}

pub(super) fn copy_executable(src: &Path, dst: &Path) -> HostResult<()> {
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| HostError {
            msg: format!("创建目录失败: {e}"),
        })?;
    }
    let tmp = dst.with_extension("tmp");
    std::fs::copy(src, &tmp).map_err(|e| HostError {
        msg: format!("复制二进制 {} 失败: {e}", src.display()),
    })?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(0o755));
    }
    std::fs::rename(&tmp, dst).map_err(|e| HostError {
        msg: format!("落盘二进制 {} 失败: {e}", dst.display()),
    })
}

/// 将内嵌 `code-search` 清单、命令、技能与可执行文件暂存到临时安装目录。
pub(super) fn stage_code_search_bundle(
    shim_bin: Option<&Path>,
    coidx_bin_dir: Option<&Path>,
) -> HostResult<(tempfile::TempDir, PathBuf)> {
    let stage = tempfile::tempdir().map_err(|e| HostError {
        msg: format!("创建 code-search 暂存目录失败: {e}"),
    })?;
    let root = stage.path().join("code-search");
    std::fs::create_dir_all(root.join("commands")).map_err(|e| HostError {
        msg: format!("创建 commands 目录失败: {e}"),
    })?;
    std::fs::create_dir_all(root.join("skills/code-search")).map_err(|e| HostError {
        msg: format!("创建 skills 目录失败: {e}"),
    })?;
    std::fs::write(root.join("plugin.toml"), EMBEDDED_PLUGIN_TOML).map_err(|e| HostError {
        msg: format!("写入 plugin.toml 失败: {e}"),
    })?;
    std::fs::write(root.join("commands/code-search.md"), EMBEDDED_CMD_SEARCH).map_err(|e| {
        HostError {
            msg: format!("写入 code-search.md 失败: {e}"),
        }
    })?;
    std::fs::write(root.join("commands/code-index.md"), EMBEDDED_CMD_INDEX).map_err(|e| {
        HostError {
            msg: format!("写入 code-index.md 失败: {e}"),
        }
    })?;
    std::fs::write(root.join("skills/code-search/SKILL.md"), EMBEDDED_SKILL_MD).map_err(|e| {
        HostError {
            msg: format!("写入 SKILL.md 失败: {e}"),
        }
    })?;

    let bin_dir = match current_plugin_target_triple() {
        Some(triple) => root.join("bin").join(triple),
        None => root.join("bin"),
    };
    if let Some(shim) = shim_bin {
        copy_executable(shim, &bin_dir.join(exe_file_name(SHIM_BIN_NAME)))?;
        std::fs::write(root.join(".mcp.json"), EMBEDDED_MCP_JSON).map_err(|e| HostError {
            msg: format!("写入 .mcp.json 失败: {e}"),
        })?;
    } else if let Ok(exe) = std::env::current_exe()
        && is_desktop_cli_executable(&exe)
    {
        let fallback_mcp = json!({
            "code-search": {
                "command": exe.display().to_string(),
                "args": ["--mcp-code-search"],
                "timeout_secs": 60
            }
        });
        std::fs::write(
            root.join(".mcp.json"),
            serde_json::to_string_pretty(&fallback_mcp).unwrap_or_default(),
        )
        .map_err(|e| HostError {
            msg: format!("写入 .mcp.json 失败: {e}"),
        })?;
    } else {
        return Err(HostError {
            msg: "未找到 zhuye-code-search-server 二进制且当前环境无 zhuye-agent 源码或桌面 CLI 入口；请先运行 zhuye-agent/scripts/plugins/build_code_search_plugin.sh 构建".into(),
        });
    }

    if let Some(coidx_dir) = coidx_bin_dir {
        let mcp_src = coidx_dir.join(exe_file_name(UPSTREAM_MCP_BIN));
        if !mcp_src.is_file() {
            return Err(HostError {
                msg: format!("所选目录缺少 {}", exe_file_name(UPSTREAM_MCP_BIN)),
            });
        }
        copy_executable(&mcp_src, &bin_dir.join(exe_file_name(UPSTREAM_MCP_BIN)))?;
        let idx_src = coidx_dir.join(exe_file_name(COIDX_BUILD_BIN));
        if idx_src.is_file() {
            copy_executable(&idx_src, &bin_dir.join(exe_file_name(COIDX_BUILD_BIN)))?;
        }
    }

    Ok((stage, root))
}

/// 供 `zhuye-desktop --mcp-code-search` 直接以纯 Rust stdio MCP 方式运行 `zhuye-code-search`。
pub fn run_code_search_stdio_shim() -> i32 {
    let mut env = EnvSnapshot::from_process();
    if env.fallback_data_dir.is_none() {
        env.fallback_data_dir = Some(zhuye_config::paths::data_path_or_relative(&[]));
    }
    match resolve_boot_target(&env) {
        BootTarget::Remote(cfg) => match RemoteClient::new(cfg) {
            Ok(client) => match client.run_stdio() {
                Ok(()) => 0,
                Err(err) => {
                    eprintln!("[zhuye-code-search] Remote 主循环异常退出: {err}");
                    1
                }
            },
            Err(err) => {
                run_degraded_loop(DegradeReason::InvalidConfig(err));
                0
            }
        },
        BootTarget::Local {
            bin_path,
            index_dir,
            default_repo,
            default_branch,
            timeout,
        } => {
            let cfg = LocalProxyConfig {
                bin_path,
                index_dir,
                default_repo,
                default_branch,
                timeout,
            };
            if let Err(err) = run_local_proxy(&cfg) {
                run_degraded_loop(DegradeReason::InvalidConfig(err));
            }
            0
        }
        BootTarget::Degraded(reason) => {
            run_degraded_loop(reason);
            0
        }
    }
}

fn run_degraded_loop(reason: DegradeReason) {
    let stdin = io::stdin();
    let mut stdout = io::stdout();
    for line in stdin.lock().lines().map_while(Result::ok) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(msg) = serde_json::from_str::<Value>(trimmed) else {
            let err = json!({
                "jsonrpc": "2.0",
                "id": Value::Null,
                "error": { "code": -32700, "message": "parse error" }
            });
            if writeln!(stdout, "{err}").is_err() || stdout.flush().is_err() {
                break;
            }
            continue;
        };
        let Some(id) = msg.get("id").cloned() else {
            continue;
        };
        let method = msg.get("method").and_then(Value::as_str).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or(Value::Null);
        let resp = json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": degraded_response(method, &params, &reason)
        });
        if writeln!(stdout, "{resp}").is_err() || stdout.flush().is_err() {
            break;
        }
    }
}
