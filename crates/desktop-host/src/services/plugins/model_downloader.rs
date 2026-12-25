//! `memory-distill` 端侧本地 GGUF 模型探测、加速下载（`hf-mirror.com` ↔ HuggingFace）与配置自动绑定。

use std::io::Read;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tokio::sync::mpsc;

use crate::domain::download_mirrors::{DownloadAccelerationOptions, resolve_hf_candidates};
use crate::error::{HostError, HostResult};
use crate::services::download::{DownloadProgress, build_download_client, download_verified_file};
use crate::state::MinimalAgent;

use super::bundled::save_plugin_config;
use super::bundled_catalog::lookup_plugin_config_value;

/// 默认 HuggingFace 推荐模型仓。
pub const DEFAULT_HF_MODEL_REPO: &str = "LiquidAI/LFM2.5-350M-GGUF";
/// `LFM Open License v1.0` 合规提醒文本。
pub const LFM_LICENSE_NOTICE: &str = "LiquidAI/LFM2.5-350M-GGUF 遵循 LFM Open License v1.0（年营收 >= $10,000,000 USD 的商业实体无商用授权；企业商用请在模型路径中改为 Apache-2.0 / MIT 协议的兼容 GGUF 模型）。";

/// 推荐模型量化预设规格。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LfmModelPreset {
    pub quant: String,
    pub filename: String,
    pub approx_size_mib: u32,
    pub description: String,
}

/// 本地已下载的 `.gguf` 模型文件记录。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LocalModelFileInfo {
    pub filename: String,
    pub path: String,
    pub size_bytes: u64,
}

/// 模型下载与配置绑定完成结果。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LfmDownloadOutcome {
    pub path: String,
    pub filename: String,
    pub used_mirror: String,
    pub sha256: String,
    pub size_bytes: u64,
    pub bound_plugin_key: String,
}

/// 返回推荐 LFM2.5-350M GGUF 量化预设列表。
pub fn list_lfm_model_presets() -> Vec<LfmModelPreset> {
    vec![
        LfmModelPreset {
            quant: "QAD-Q4_0".into(),
            filename: "LFM2.5-350M-QAD-Q4_0.gguf".into(),
            approx_size_mib: 209,
            description: "默认推荐：QAD 量化平衡，速度最快、内存极省 (~209 MiB)".into(),
        },
        LfmModelPreset {
            quant: "Q4_K_M".into(),
            filename: "LFM2.5-350M-Q4_K_M.gguf".into(),
            approx_size_mib: 219,
            description: "K-Quant 4-bit 中档质量 (~219 MiB)".into(),
        },
        LfmModelPreset {
            quant: "Q8_0".into(),
            filename: "LFM2.5-350M-Q8_0.gguf".into(),
            approx_size_mib: 362,
            description: "8-bit 高精度量化 (~362 MiB)".into(),
        },
    ]
}

/// 返回本地模型默认存储目录（`$ZHUYE_HOME/models`）。
pub fn models_root_dir() -> PathBuf {
    zhuye_config::paths::data_path_or_relative(&["models"])
}

/// 扫描 `$ZHUYE_HOME/models/` 下已就绪的 `.gguf` 文件。
pub fn probe_local_models() -> Vec<LocalModelFileInfo> {
    let dir = models_root_dir();
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return Vec::new();
    };
    let mut out: Vec<LocalModelFileInfo> = entries
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !p.is_file() {
                return None;
            }
            let name = p.file_name()?.to_str()?.to_string();
            if !name.to_ascii_lowercase().ends_with(".gguf") {
                return None;
            }
            let meta = std::fs::metadata(&p).ok()?;
            Some(LocalModelFileInfo {
                filename: name,
                path: p.display().to_string(),
                size_bytes: meta.len(),
            })
        })
        .collect();
    out.sort_by(|a, b| a.filename.cmp(&b.filename));
    out
}

/// 下载推荐 LFM2.5 GGUF 模型（支持 `hf-mirror.com` 加速与断点续传），核验 `GGUF` 头后自动绑定到 `memory-distill` 配置。
pub async fn download_lfm_model_and_bind(
    agent: &MinimalAgent,
    quant: &str,
    accel: DownloadAccelerationOptions,
    progress_tx: Option<&mpsc::UnboundedSender<DownloadProgress>>,
) -> HostResult<LfmDownloadOutcome> {
    let presets = list_lfm_model_presets();
    let preset = presets
        .iter()
        .find(|p| p.quant.eq_ignore_ascii_case(quant.trim()))
        .ok_or_else(|| HostError {
            msg: format!("不支持的模型量化预设: {quant}"),
        })?;

    let client = build_download_client().map_err(|msg| HostError { msg })?;
    let cands = resolve_hf_candidates(DEFAULT_HF_MODEL_REPO, "main", &preset.filename, &accel);
    let dest = models_root_dir().join(&preset.filename);
    if std::fs::symlink_metadata(&dest).is_ok_and(|m| m.file_type().is_symlink()) {
        return Err(HostError {
            msg: format!("拒绝覆写符号链接模型文件: {}", dest.display()),
        });
    }

    let (used_mirror, sha256) =
        download_verified_file(&client, &cands, &dest, None, None, 98, progress_tx)
            .await
            .map_err(|msg| HostError { msg })?;

    if let Err(err) = validate_gguf_header(&dest) {
        let _ = std::fs::remove_file(&dest);
        return Err(HostError { msg: err });
    }
    let size_bytes = std::fs::metadata(&dest).map_or(0, |m| m.len());
    let dest_str = dest.display().to_string();

    let bound_plugin_key = bind_model_path_to_memory_distill(agent, &dest_str).await?;
    Ok(LfmDownloadOutcome {
        path: dest_str,
        filename: preset.filename.clone(),
        used_mirror,
        sha256,
        size_bytes,
        bound_plugin_key,
    })
}

async fn bind_model_path_to_memory_distill(
    agent: &MinimalAgent,
    model_path: &str,
) -> HostResult<String> {
    let cfg = agent.cfg_snapshot();
    let existing = super::load_plugin_manager()
        .ok()
        .and_then(|mgr| {
            mgr.list_installed()
                .into_iter()
                .find(|(id, _)| id.as_str().split('@').next() == Some("memory-distill"))
                .map(|(id, _)| id.as_str().to_string())
        })
        .unwrap_or_else(|| "memory-distill".to_string());

    let mut obj = lookup_plugin_config_value(&cfg.plugins.config, &existing)
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default();
    obj.insert(
        "model_path".to_string(),
        serde_json::Value::String(model_path.to_string()),
    );
    save_plugin_config(agent, existing.clone(), serde_json::Value::Object(obj)).await?;
    Ok(existing)
}

fn validate_gguf_header(path: &Path) -> Result<(), String> {
    let mut f = std::fs::File::open(path).map_err(|e| format!("打开模型文件失败: {e}"))?;
    let mut magic = [0u8; 4];
    f.read_exact(&mut magic)
        .map_err(|e| format!("模型文件不完整或过小: {e}"))?;
    if &magic != b"GGUF" {
        return Err("下载文件不是有效 GGUF 模型格式（魔数校验失败，已清理）".to_string());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::download_mirrors::MirrorMode;
    use wiremock::matchers::{method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn downloads_gguf_validates_magic_and_binds_plugin_config() {
        let agent = MinimalAgent::new_empty_isolated();
        let server = MockServer::start().await;
        let fake_gguf = b"GGUF\x03\x00\x00\x00test-model-weights".to_vec();
        Mock::given(method("GET"))
            .and(path(format!(
                "/{DEFAULT_HF_MODEL_REPO}/resolve/main/LFM2.5-350M-QAD-Q4_0.gguf"
            )))
            .respond_with(ResponseTemplate::new(200).set_body_bytes(fake_gguf.clone()))
            .mount(&server)
            .await;

        let res = download_lfm_model_and_bind(
            &agent,
            "QAD-Q4_0",
            DownloadAccelerationOptions {
                mode: MirrorMode::CustomOnly,
                custom_mirror: Some(server.uri()),
            },
            None,
        )
        .await
        .expect("model download should succeed");

        assert!(Path::new(&res.path).is_file());
        assert_eq!(res.size_bytes, fake_gguf.len() as u64);
        let cfg = agent.cfg_snapshot();
        let bound = cfg
            .plugins
            .config
            .get(&res.bound_plugin_key)
            .and_then(|v| v.get("model_path"))
            .and_then(|v| v.as_str());
        assert_eq!(bound, Some(res.path.as_str()));
        let _ = std::fs::remove_file(&res.path);
    }
}
