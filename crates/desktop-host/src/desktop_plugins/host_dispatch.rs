//! 桌面 WASM 宿主导入绑定（`host-context` / `host-ui` / `host-capabilities`）与能力鉴权分发。

use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use wasmtime::{StoreLimits, StoreLimitsBuilder};
use wasmtime_wasi::{WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};
use zhuye_plugin_api::{
    DesktopUiEvent, PluginLogLevel, PluginPermission, StatusItemState, UiPatch, UiTone,
    parse_and_validate_ui_tree, validate_ui_tree,
};
use zhuye_wasm::PluginKvStore;

use super::host_http::execute_plugin_http;
use super::permissions::{PermissionGate, read_plugin_secret, write_plugin_secret};
use super::wasm_engine::{wit_full, wit_mini, wit_renderer};
use super::{DesktopPluginManager, emit_ui_event};
use crate::state::MinimalAgent;

const MAX_WORKSPACE_FILE_BYTES: usize = 1024 * 1024;

/// 单个 WASM 实例化 `Store` 持有的宿主上下文（零环境权限，一切能力经 `PermissionGate`）。
pub(crate) struct DesktopHostState {
    wasi: WasiCtx,
    table: wasmtime::component::ResourceTable,
    limits: StoreLimits,
    agent: MinimalAgent,
    mgr: Arc<DesktopPluginManager>,
    plugin_id: String,
    declared_permissions: Vec<PluginPermission>,
    config_json: String,
    kv: PluginKvStore,
    rt_handle: Option<tokio::runtime::Handle>,
}

impl DesktopHostState {
    pub(crate) fn new(
        agent: MinimalAgent,
        mgr: Arc<DesktopPluginManager>,
        plugin_id: String,
        declared_permissions: Vec<PluginPermission>,
        config_json: String,
        memory_limit_mb: u32,
        rt_handle: Option<tokio::runtime::Handle>,
    ) -> Self {
        let max_bytes = (memory_limit_mb as usize).saturating_mul(1024 * 1024);
        let limits = StoreLimitsBuilder::new()
            .memory_size(max_bytes)
            .tables(16)
            .instances(8)
            .build();
        let kv = mgr.kv_for(&plugin_id);
        Self {
            wasi: WasiCtxBuilder::new().build(),
            table: wasmtime::component::ResourceTable::new(),
            limits,
            agent,
            mgr,
            plugin_id,
            declared_permissions,
            config_json,
            kv,
            rt_handle,
        }
    }

    pub(crate) fn limits_mut(&mut self) -> &mut StoreLimits {
        &mut self.limits
    }

    fn perms(&self) -> &PermissionGate {
        &self.mgr.permissions
    }

    fn check_perm(&self, req: &PluginPermission) -> Result<(), String> {
        self.perms()
            .check(&self.plugin_id, &self.declared_permissions, req)
    }

    fn host_info_json(&self) -> String {
        serde_json::json!({
            "plugin_id": self.plugin_id,
            "platform": std::env::consts::OS,
            "arch": std::env::consts::ARCH,
            "desktop_version": env!("CARGO_PKG_VERSION"),
        })
        .to_string()
    }

    fn log_msg(&self, level: &str, message: &str) {
        let lv = match level.trim().to_ascii_lowercase().as_str() {
            "debug" => PluginLogLevel::Debug,
            "warn" | "warning" => PluginLogLevel::Warn,
            "error" => PluginLogLevel::Error,
            _ => PluginLogLevel::Info,
        };
        let entry = self.mgr.push_log(&self.plugin_id, lv, message);
        emit_ui_event(&self.agent, DesktopUiEvent::LogAppended(entry));
    }

    fn resolve_workspace_file(&self, rel: &str) -> Result<(PathBuf, PathBuf), String> {
        if rel.contains('\0') || rel.contains('\\') {
            return Err("路径含非法 NUL 字节或反斜杠".into());
        }
        let p = Path::new(rel);
        if p.is_absolute()
            || p.components().any(|c| {
                matches!(
                    c,
                    Component::ParentDir | Component::RootDir | Component::Prefix(_)
                )
            })
        {
            return Err(format!("拒绝越界工作区路径: '{rel}'"));
        }
        let root = self
            .agent
            .workspace()
            .canonicalize()
            .map_err(|e| format!("无法解析工作区根目录: {e}"))?;
        let target = root.join(p);
        Ok((root, target))
    }

    fn execute_http(&self, request_json: &str) -> Result<String, String> {
        execute_plugin_http(
            self.perms(),
            &self.plugin_id,
            &self.declared_permissions,
            self.rt_handle.as_ref(),
            request_json,
        )
    }
}

impl WasiView for DesktopHostState {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

macro_rules! impl_host_context {
    ($m:ident) => {
        impl $m::zhuye::desktop::host_context::Host for DesktopHostState {
            fn get_config(&mut self) -> String {
                self.config_json.clone()
            }
            fn get_host_info(&mut self) -> String {
                self.host_info_json()
            }
            fn kv_get(&mut self, key: String) -> Option<String> {
                self.check_perm(&PluginPermission::StorageKv).ok()?;
                self.kv.get(&key)
            }
            fn kv_set(&mut self, key: String, value: String) -> Result<(), String> {
                self.check_perm(&PluginPermission::StorageKv)?;
                self.kv.set(&key, &value)
            }
            fn kv_delete(&mut self, key: String) -> bool {
                if self.check_perm(&PluginPermission::StorageKv).is_err() {
                    return false;
                }
                self.kv.delete(&key)
            }
            fn kv_list(&mut self) -> String {
                // `PluginKvStore` 仅提供点查；列表返回空数组占位或待后续补充枚举方法。
                "[]".to_string()
            }
            fn log(&mut self, level: String, message: String) {
                self.log_msg(&level, &message);
            }
            fn secret_get(&mut self, key: String) -> Result<Option<String>, String> {
                self.check_perm(&PluginPermission::SecretsVault)?;
                read_plugin_secret(&self.plugin_id, &key)
            }
            fn secret_set(&mut self, key: String, value: String) -> Result<(), String> {
                self.check_perm(&PluginPermission::SecretsVault)?;
                write_plugin_secret(&self.plugin_id, &key, &value)
            }
        }
    };
}

impl_host_context!(wit_full);
impl_host_context!(wit_mini);
impl_host_context!(wit_renderer);

impl wit_full::zhuye::desktop::host_ui::Host for DesktopHostState {
    fn set_view(&mut self, view_id: String, tree_json: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::UiContribute)?;
        let root = parse_and_validate_ui_tree(&tree_json)?;
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::ViewRendered {
                plugin_id: self.plugin_id.clone(),
                view_id,
                root,
            },
        );
        Ok(())
    }

    fn patch_view(&mut self, view_id: String, patches_json: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::UiContribute)?;
        if patches_json.len() > zhuye_plugin_api::MAX_UI_PAYLOAD_BYTES {
            return Err("UiPatch 载荷超过 1 MiB 上限".into());
        }
        let patches: Vec<UiPatch> =
            serde_json::from_str(&patches_json).map_err(|e| format!("解析 UiPatch 失败: {e}"))?;
        if patches.len() > zhuye_plugin_api::MAX_UI_PATCHES {
            return Err(format!(
                "UiPatch 条数超过上限 ({} > {})",
                patches.len(),
                zhuye_plugin_api::MAX_UI_PATCHES
            ));
        }
        for p in &patches {
            if let UiPatch::Replace { node, .. } | UiPatch::AppendChild { node, .. } = p {
                validate_ui_tree(node).map_err(|e| e.to_string())?;
            }
        }
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::ViewPatched {
                plugin_id: self.plugin_id.clone(),
                view_id,
                patches,
            },
        );
        Ok(())
    }

    fn set_status_item(&mut self, item_id: String, payload_json: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::UiContribute)?;
        let state: StatusItemState = serde_json::from_str(&payload_json)
            .map_err(|e| format!("解析 StatusItemState 失败: {e}"))?;
        self.mgr
            .status_items
            .write()
            .insert((self.plugin_id.clone(), item_id.clone()), state.clone());
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::StatusItemUpdated {
                plugin_id: self.plugin_id.clone(),
                item_id,
                state,
            },
        );
        Ok(())
    }

    fn open_view(&mut self, view_id: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::UiContribute)?;
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::OpenViewRequested {
                plugin_id: self.plugin_id.clone(),
                view_id,
            },
        );
        Ok(())
    }

    fn show_toast(&mut self, level: String, message: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::UiContribute)?;
        let tone = match level.trim().to_ascii_lowercase().as_str() {
            "accent" | "info" => UiTone::Accent,
            "success" => UiTone::Success,
            "warning" | "warn" => UiTone::Warning,
            "danger" | "error" => UiTone::Danger,
            _ => UiTone::Default,
        };
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::ToastRequested {
                plugin_id: self.plugin_id.clone(),
                tone,
                message,
            },
        );
        Ok(())
    }

    fn set_badge(&mut self, count: Option<u32>) -> Result<(), String> {
        self.check_perm(&PluginPermission::UiContribute)?;
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::BadgeUpdated {
                plugin_id: self.plugin_id.clone(),
                count,
            },
        );
        Ok(())
    }
}

impl wit_full::zhuye::desktop::host_capabilities::Host for DesktopHostState {
    fn http_request(&mut self, request_json: String) -> Result<String, String> {
        self.execute_http(&request_json)
    }

    fn clipboard_read(&mut self) -> Result<Option<String>, String> {
        self.check_perm(&PluginPermission::ClipboardRead)?;
        Err("剪贴板读取需由前台 UI 桥接执行".into())
    }

    fn clipboard_write(&mut self, _text: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::ClipboardWrite)?;
        Err("剪贴板写入需由前台 UI 桥接执行".into())
    }

    fn notify(&mut self, notification_json: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::Notifications)?;
        let v: serde_json::Value = serde_json::from_str(&notification_json)
            .map_err(|e| format!("解析通知 JSON 失败: {e}"))?;
        let title = v
            .get("title")
            .and_then(|s| s.as_str())
            .unwrap_or("插件通知");
        let body = v.get("body").and_then(|s| s.as_str()).unwrap_or("");
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::ToastRequested {
                plugin_id: self.plugin_id.clone(),
                tone: UiTone::Accent,
                message: format!("{title}: {body}"),
            },
        );
        Ok(())
    }

    fn open_external_url(&mut self, url: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::OpenExternalUrl)?;
        let parsed = url::Url::parse(&url).map_err(|e| format!("无效 URL: {e}"))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err("仅允许打开 http/https 外链".into());
        }
        Err("外部链接打开需由前端确认并调用系统浏览器".into())
    }

    fn workspace_info(&mut self) -> Result<String, String> {
        self.check_perm(&PluginPermission::WorkspaceRead)?;
        Ok(serde_json::json!({
            "path": self.agent.workspace().display().to_string(),
        })
        .to_string())
    }

    fn workspace_read_file(&mut self, rel_path: String) -> Result<String, String> {
        use std::io::Read;
        self.check_perm(&PluginPermission::WorkspaceRead)?;
        let (root, target) = self.resolve_workspace_file(&rel_path)?;
        let canon = target
            .canonicalize()
            .map_err(|e| format!("读取文件失败: {e}"))?;
        if !canon.starts_with(&root) {
            return Err("拒绝读取工作区外文件（符号链接越界）".into());
        }
        let file = std::fs::File::open(&canon).map_err(|e| format!("打开文件失败: {e}"))?;
        let meta = file
            .metadata()
            .map_err(|e| format!("读取文件信息失败: {e}"))?;
        if !meta.is_file() {
            return Err("目标不是普通文件".into());
        }
        if meta.len() > MAX_WORKSPACE_FILE_BYTES as u64 {
            return Err("文件超过 1 MiB 读取上限".into());
        }
        let mut buf = Vec::new();
        file.take(MAX_WORKSPACE_FILE_BYTES as u64 + 1)
            .read_to_end(&mut buf)
            .map_err(|e| format!("读取文件失败: {e}"))?;
        if buf.len() > MAX_WORKSPACE_FILE_BYTES {
            return Err("文件超过 1 MiB 读取上限".into());
        }
        String::from_utf8(buf).map_err(|e| format!("文件不是有效 UTF-8 文本: {e}"))
    }

    fn workspace_write_file(&mut self, rel_path: String, content: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::WorkspaceWrite)?;
        if content.len() > MAX_WORKSPACE_FILE_BYTES {
            return Err("写入内容超过 1 MiB 上限".into());
        }
        let (root, target) = self.resolve_workspace_file(&rel_path)?;
        if let Some(parent) = target.parent() {
            // 修复原因/依据：create_dir_all 前先定位最深已存在祖先并 canonicalize，防经越界软链建目录。
            let mut anc = parent;
            while std::fs::symlink_metadata(anc).is_err() {
                let Some(next) = anc.parent() else {
                    return Err("无法解析工作区父目录".into());
                };
                anc = next;
            }
            let canon_anc = anc
                .canonicalize()
                .map_err(|e| format!("规范化现有父目录失败: {e}"))?;
            if !canon_anc.starts_with(&root) {
                return Err("拒绝写入工作区外目录（符号链接越界）".into());
            }
            std::fs::create_dir_all(parent).map_err(|e| format!("创建目录失败: {e}"))?;
            let canon_parent = parent
                .canonicalize()
                .map_err(|e| format!("规范化父目录失败: {e}"))?;
            if !canon_parent.starts_with(&root) {
                return Err("拒绝写入工作区外目录".into());
            }
        }
        crate::persistence::write_atomic_with_policy(
            &target,
            crate::persistence::SymlinkPolicy::RejectLink,
            |f| {
                use std::io::Write;
                f.write_all(content.as_bytes())
            },
        )
        .map_err(|e| format!("写入文件失败: {e}"))
    }

    fn workspace_list(&mut self, rel_dir: String) -> Result<String, String> {
        self.check_perm(&PluginPermission::WorkspaceRead)?;
        let (root, target) = self.resolve_workspace_file(&rel_dir)?;
        let canon = target
            .canonicalize()
            .map_err(|e| format!("目录不可用: {e}"))?;
        if !canon.starts_with(&root) {
            return Err("拒绝列举工作区外目录".into());
        }
        let mut names = Vec::new();
        for e in std::fs::read_dir(&canon)
            .map_err(|e| format!("读取目录失败: {e}"))?
            .flatten()
        {
            names.push(e.file_name().to_string_lossy().into_owned());
        }
        names.sort();
        serde_json::to_string(&names).map_err(|e| e.to_string())
    }

    fn agent_context(&mut self) -> Result<String, String> {
        self.check_perm(&PluginPermission::AgentReadState)?;
        let sid = self.agent.bound_session_id().map(|id| id.to_string());
        Ok(serde_json::json!({
            "session_id": sid,
            "workspace": self.agent.workspace().display().to_string(),
        })
        .to_string())
    }

    fn agent_prefill_composer(&mut self, text: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::AgentSubmit)?;
        emit_ui_event(
            &self.agent,
            DesktopUiEvent::ComposerPrefillRequested {
                plugin_id: self.plugin_id.clone(),
                text,
            },
        );
        Ok(())
    }

    fn agent_submit_turn(&mut self, prompt: String) -> Result<(), String> {
        self.check_perm(&PluginPermission::AgentSubmit)?;
        let agent = self.agent.clone();
        let fut = async move {
            let op = zhuye_protocol::Op::UserInput {
                items: vec![zhuye_protocol::UserInputItem::Text { text: prompt }],
                thread_settings: zhuye_protocol::ThreadSettingsOverrides::default(),
            };
            let _ = agent.submit_op(op).await;
        };
        if let Some(ref handle) = self.rt_handle {
            handle.spawn(fut);
            Ok(())
        } else {
            Err("后台异步运行时不可用".into())
        }
    }

    fn plugin_call(
        &mut self,
        target_plugin: String,
        _method: String,
        _params_json: String,
    ) -> Result<String, String> {
        self.check_perm(&PluginPermission::PluginRpc {
            targets: vec![target_plugin],
        })?;
        Err("跨插件 RPC 将在运行时互联阶段启用".into())
    }
}
