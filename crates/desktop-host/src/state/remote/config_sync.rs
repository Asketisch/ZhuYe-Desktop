//! 全量本地模型组（`[[model_group]]`、`[active]`、`[context_windows]`、`[routing]`、`[model_discovery]`）
//! 与 `secret://` 加密凭据向远端主机 `$ZHUYE_HOME` 的安全同步。
//!
//! 设计约束：
//! - 保留远端既有 `[mcp_servers]`、`[sandbox]`、`[plugins]`、`[hooks]` 等非模型配置段落，不整文件盲盖；
//! - 引用的 `secret://<key>`（含 5 种 OAuth 与 `api_key_secret`）本地解密后通过 `zhuye secrets set <name>` 的
//!   `stdin` 管道传入，绝不经 SSH 命令行或磁盘明文持久化，由远端自有 `.machine.key` 加密落盘。

use std::collections::BTreeSet;
use std::process::Stdio;

use serde::{Deserialize, Serialize};
use tokio::io::AsyncWriteExt;
use zhuye_config::ZhuyeConfig;
use zhuye_secrets::{SecretStore, parse_secret_uri};

use super::transport::{
    SshCommandOpts, prepare_ssh_command_with_opts, sh_quote, spawn_error_message,
};
use super::{MinimalAgent, RemoteHost};

/// 远端模型同步报告。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelSyncSummary {
    pub synced: bool,
    pub group_count: usize,
    pub secret_count: usize,
    pub active_group: Option<String>,
}

/// 提取模型配置树（供单测与远端拼装共用）。
pub fn build_synced_config_toml(
    local_cfg: &ZhuyeConfig,
    remote_existing_toml: &str,
) -> Result<String, String> {
    let mut remote_table: toml::Table = if remote_existing_toml.trim().is_empty() {
        toml::Table::new()
    } else {
        toml::from_str(remote_existing_toml)
            .map_err(|e| format!("解析远端 config.toml 失败（已中止覆写以保护原配置）: {e}"))?
    };

    let local_table =
        toml::Table::try_from(local_cfg).map_err(|e| format!("序列化本地配置失败: {e}"))?;

    // 1. 仅同步 `[active]` 中与模型相关的字段（group / credential），保留远端工具/技能等行为开关。
    if let Some(toml::Value::Table(local_active)) = local_table.get("active") {
        let mut active_tbl = match remote_table.remove("active") {
            Some(toml::Value::Table(existing)) => existing,
            _ => toml::Table::new(),
        };
        for key in ["group", "credential"] {
            if let Some(val) = local_active.get(key) {
                active_tbl.insert(key.to_string(), val.clone());
            } else {
                active_tbl.remove(key);
            }
        }
        if !active_tbl.is_empty() {
            remote_table.insert("active".to_string(), toml::Value::Table(active_tbl));
        }
    }

    // 2. 全量同步模型配置段；当本地存在配置时写入，缺省可选段按需清理以免残余失效路由。
    if let Some(groups) = local_table.get("model_group") {
        remote_table.insert("model_group".to_string(), groups.clone());
    }
    for key in ["context_windows", "routing", "model_discovery", "model"] {
        if let Some(val) = local_table.get(key) {
            remote_table.insert(key.to_string(), val.clone());
        } else {
            remote_table.remove(key);
        }
    }

    toml::to_string_pretty(&remote_table).map_err(|e| format!("生成同步 config.toml 失败: {e}"))
}

/// 校验 `secret://<key>` 名称仅含安全字符，防止远端 shell/CLI 注入。
fn validate_secret_name(name: &str) -> Result<&str, String> {
    let trimmed = name.trim();
    if trimmed.is_empty()
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '.' | '/' | ':' | '-'))
    {
        return Err(format!("非法的 secret 引用键名: {name:?}"));
    }
    Ok(trimmed)
}

/// 收集本地全部模型组引用到的 `secret://<key>` 键名（去重保序）。
pub fn collect_referenced_secret_names(cfg: &ZhuyeConfig) -> Vec<String> {
    let mut keys = BTreeSet::new();
    for g in &cfg.model_group {
        if let Some(ref ak) = g.api_key
            && let Some(k) = parse_secret_uri(ak)
        {
            keys.insert(k.to_string());
        }
        for c in &g.credentials {
            if let Some(k) = parse_secret_uri(&c.api_key) {
                keys.insert(k.to_string());
            }
        }
    }
    keys.into_iter().collect()
}

/// 执行单条带 stdin 的 SSH 同步命令。
async fn run_ssh_script_with_stdin(
    host: &RemoteHost,
    password: Option<&str>,
    known_hosts_file: Option<String>,
    script: &str,
    stdin_bytes: Option<&[u8]>,
) -> Result<String, String> {
    let opts = SshCommandOpts {
        known_hosts_file: known_hosts_file.clone(),
        strict_host_key: known_hosts_file.as_ref().map(|_| "yes"),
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
            .map_err(|e| format!("写入远端配置/凭据管道失败: {e}"))?;
        let _ = stdin.shutdown().await;
    }
    let out = tokio::time::timeout(std::time::Duration::from_secs(20), child.wait_with_output())
        .await
        .map_err(|_| "同步远端模型配置超时".to_string())?
        .map_err(|e| format!("等待远端模型同步退出失败: {e}"))?;
    drop(guard);
    if !out.status.success() {
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!(
            "远端同步失败(退出码 {:?}): {}",
            out.status.code(),
            stderr.trim()
        ));
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// 当开关开启且本地已配置模型组时，将全量本地模型组与凭据同步至远端 `~/.zhuye/`。
pub async fn sync_local_models_to_remote(
    agent: &MinimalAgent,
    host: &RemoteHost,
    password: Option<&str>,
    known_hosts_file: Option<String>,
) -> Result<ModelSyncSummary, String> {
    if !host.sync_local_models {
        return Ok(ModelSyncSummary::default());
    }
    let local_cfg = agent.inner.cfg.read().clone();
    if local_cfg.model_group.is_empty() && local_cfg.active.group.is_none() {
        return Ok(ModelSyncSummary::default());
    }

    // 1. 推送全部引用到的加密凭据到远端 `zhuye secrets set <name>`（stdin）。
    let secret_names = collect_referenced_secret_names(&local_cfg);
    let mut pushed_secrets = 0usize;
    if !secret_names.is_empty() {
        let store = SecretStore::open(zhuye_config::default_secrets_dir())
            .map_err(|e| format!("打开本地密钥库失败: {e}"))?;
        for name in &secret_names {
            let safe_name = validate_secret_name(name)?;
            let Some(secret_val) = store
                .get(safe_name)
                .map_err(|e| format!("读取本地密钥 `{safe_name}` 失败: {e}"))?
            else {
                continue;
            };
            let script = format!(
                "{}; exec zhuye secrets set {}",
                super::transport::REMOTE_PATH_PRELUDE,
                sh_quote(safe_name)
            );
            let mut payload = secret_val.into_bytes();
            payload.push(b'\n');
            run_ssh_script_with_stdin(
                host,
                password,
                known_hosts_file.clone(),
                &script,
                Some(&payload),
            )
            .await?;
            pushed_secrets += 1;
        }
    }

    // 2. 读取远端现有 config.toml 并合并仅模型配置段。
    let read_script = "dir=\"${ZHUYE_HOME:-$HOME/.zhuye}\"; [ -f \"$dir/config.toml\" ] && cat \"$dir/config.toml\" || true";
    let remote_raw =
        run_ssh_script_with_stdin(host, password, known_hosts_file.clone(), read_script, None)
            .await?;

    let merged_toml = build_synced_config_toml(&local_cfg, &remote_raw)?;

    // 3. 首次备份远端 config.toml，再以 0600 原子替换。
    let write_script = "dir=\"${ZHUYE_HOME:-$HOME/.zhuye}\"; mkdir -p \"$dir\" && chmod 700 \"$dir\" && { [ ! -f \"$dir/config.toml\" ] || [ -f \"$dir/config.toml.bak\" ] || cp \"$dir/config.toml\" \"$dir/config.toml.bak\"; } && (umask 077; cat > \"$dir/config.toml.tmp\") && mv \"$dir/config.toml.tmp\" \"$dir/config.toml\"";
    run_ssh_script_with_stdin(
        host,
        password,
        known_hosts_file,
        write_script,
        Some(merged_toml.as_bytes()),
    )
    .await?;

    Ok(ModelSyncSummary {
        synced: true,
        group_count: local_cfg.model_group.len(),
        secret_count: pushed_secrets,
        active_group: local_cfg.active.group.clone(),
    })
}
