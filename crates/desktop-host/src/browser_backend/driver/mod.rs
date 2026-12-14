//! `BrowserViewerTabDriver` —— 对标嵌入式浏览器的页面级 CDP 统一驱动器。
//!
//! 全部页面控制（导航、可及性快照、按 `[ref=eN]` 点击/填写、隔离世界 JS 求值、截图）
//! 与用户鼠标/键盘输入共享同一底层 [`BrowserEngine`] 实例与页面会话。

pub mod driver_debug;
pub mod driver_emulation;

use serde_json::{Value, json};
use zhuye_browser_ipc::BrowserTabId;

use super::engine::BrowserEngine;
use super::input::{BrowserInputEvent, virtual_key_code};
use super::nav::normalize_url;
use crate::domain::browser::snapshot::AxRefEntry;

/// 页面导航后读回的基础元数据。
#[derive(Debug, Clone)]
pub struct PageMeta {
    /// 当前页面 URL。
    pub url: String,
    /// 当前页面标题。
    pub title: String,
    /// 是否可后退。
    pub can_go_back: bool,
    /// 是否可前进。
    pub can_go_forward: bool,
}

/// 隔离世界（Isolated World）中的求值执行器（不污染宿主页面 `window`）。
pub async fn eval_isolated(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    expression: &str,
) -> Result<Value, String> {
    let frame_tree = engine
        .send_cdp(tab_id, "Page.getFrameTree", json!({}))
        .await?;
    let frame_id = frame_tree
        .pointer("/frameTree/frame/id")
        .and_then(Value::as_str)
        .ok_or_else(|| "无法获取主 frameId".to_string())?;
    let world = engine
        .send_cdp(
            tab_id,
            "Page.createIsolatedWorld",
            json!({
                "frameId": frame_id,
                "worldName": "zhuye_actuator",
                "grantUniveralAccess": true
            }),
        )
        .await?;
    let ctx_id = world
        .get("executionContextId")
        .and_then(Value::as_i64)
        .ok_or_else(|| "createIsolatedWorld 未返回 executionContextId".to_string())?;

    let reply = engine
        .send_cdp(
            tab_id,
            "Runtime.evaluate",
            json!({
                "expression": expression,
                "contextId": ctx_id,
                "returnByValue": true,
                "awaitPromise": true
            }),
        )
        .await?;

    if let Some(exc) = reply.get("exceptionDetails") {
        let msg = exc
            .pointer("/exception/description")
            .or_else(|| exc.get("text"))
            .and_then(Value::as_str)
            .unwrap_or("脚本执行异常");
        return Err(msg.to_string());
    }
    Ok(reply
        .pointer("/result/value")
        .cloned()
        .unwrap_or(Value::Null))
}

/// 导航至目标 URL（经 `normalize_url` 补全协议）并返回更新后的页面元数据。
pub async fn navigate(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    raw_url: &str,
) -> Result<PageMeta, String> {
    let url = normalize_url(raw_url);
    if url.is_empty() {
        return Err("地址为空，无法导航".to_string());
    }
    let reply = engine
        .send_cdp(tab_id, "Page.navigate", json!({ "url": url }))
        .await?;
    if let Some(error_text) = reply.get("errorText").and_then(Value::as_str) {
        return Err(format!("导航失败: {error_text}"));
    }
    wait_document_settled(engine, tab_id).await;
    read_page_meta(engine, tab_id).await
}

/// 后退或前进导航（`delta = -1` 后退，`+1` 前进）。
pub async fn history_step(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    delta: i64,
) -> Result<PageMeta, String> {
    let history = engine
        .send_cdp(tab_id, "Page.getNavigationHistory", json!({}))
        .await?;
    let index = history
        .get("currentIndex")
        .and_then(Value::as_i64)
        .ok_or_else(|| "导航历史缺 currentIndex".to_string())?;
    let entries = history
        .get("entries")
        .and_then(Value::as_array)
        .ok_or_else(|| "导航历史缺 entries".to_string())?;
    let target = index + delta;
    if target >= 0 && (target as usize) < entries.len() {
        let entry_id = entries[target as usize]
            .get("id")
            .and_then(Value::as_i64)
            .ok_or_else(|| "导航历史条目缺 id".to_string())?;
        engine
            .send_cdp(
                tab_id,
                "Page.navigateToHistoryEntry",
                json!({ "entryId": entry_id }),
            )
            .await?;
        wait_document_settled(engine, tab_id).await;
    }
    read_page_meta(engine, tab_id).await
}

/// 刷新当前页面。
pub async fn reload(engine: &dyn BrowserEngine, tab_id: &BrowserTabId) -> Result<PageMeta, String> {
    engine
        .send_cdp(tab_id, "Page.reload", json!({ "ignoreCache": false }))
        .await?;
    wait_document_settled(engine, tab_id).await;
    read_page_meta(engine, tab_id).await
}

/// 停止正在进行的页面加载。
pub async fn stop_loading(engine: &dyn BrowserEngine, tab_id: &BrowserTabId) -> Result<(), String> {
    engine
        .send_cdp(tab_id, "Page.stopLoading", json!({}))
        .await?;
    Ok(())
}

/// 读取当前页面 URL、标题与前进/后退可用状态。
pub async fn read_page_meta(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
) -> Result<PageMeta, String> {
    let history = engine
        .send_cdp(tab_id, "Page.getNavigationHistory", json!({}))
        .await?;
    let index = history
        .get("currentIndex")
        .and_then(Value::as_i64)
        .unwrap_or(0);
    let entries = history
        .get("entries")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let entry = (index >= 0).then(|| entries.get(index as usize)).flatten();
    let url = entry
        .and_then(|e| e.get("url"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let title = entry
        .and_then(|e| e.get("title"))
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    Ok(PageMeta {
        url,
        title,
        can_go_back: index > 0,
        can_go_forward: index + 1 < entries.len() as i64,
    })
}

/// 根据 `[ref=eN]` 解析元素在当前视口的归一化坐标 `(0..1, 0..1)` 并滚动到可见区。
pub async fn resolve_ref_norm_center(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    entry: &AxRefEntry,
) -> Result<(f64, f64), String> {
    let backend_id = entry.backend_node_id.ok_or_else(|| {
        format!(
            "元素 [ref={}] 缺少 backendDOMNodeId，请重新 snapshot",
            entry.ref_id
        )
    })?;
    let _ = engine
        .send_cdp(
            tab_id,
            "DOM.scrollIntoViewIfNeeded",
            json!({ "backendNodeId": backend_id }),
        )
        .await;

    let quads = engine
        .send_cdp(
            tab_id,
            "DOM.getContentQuads",
            json!({ "backendNodeId": backend_id }),
        )
        .await?;
    let quad = quads
        .get("quads")
        .and_then(Value::as_array)
        .and_then(|arr| arr.first())
        .and_then(Value::as_array)
        .ok_or_else(|| {
            format!(
                "元素 [ref={}] 不可见或已从 DOM 移除，请重新 snapshot",
                entry.ref_id
            )
        })?;
    if quad.len() < 8 {
        return Err("元素包围盒顶点不足".to_string());
    }
    let xs = [0, 2, 4, 6]
        .iter()
        .filter_map(|&i| quad[i].as_f64())
        .collect::<Vec<_>>();
    let ys = [1, 3, 5, 7]
        .iter()
        .filter_map(|&i| quad[i].as_f64())
        .collect::<Vec<_>>();
    let cx = xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    let cy = ys.iter().sum::<f64>() / ys.len().max(1) as f64;

    let (vw, vh) = current_css_viewport(engine, tab_id).await;
    Ok(((cx / vw).clamp(0.0, 1.0), (cy / vh).clamp(0.0, 1.0)))
}

/// 点击归一化坐标点（鼠标按下 + 抬起）。
pub async fn click_norm(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    nx: f64,
    ny: f64,
    button: &str,
    click_count: u32,
) -> Result<(), String> {
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::MouseMove {
                x: nx,
                y: ny,
                modifiers: 0,
            },
        )
        .await?;
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::MouseDown {
                x: nx,
                y: ny,
                button: button.to_string(),
                click_count,
                modifiers: 0,
            },
        )
        .await?;
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::MouseUp {
                x: nx,
                y: ny,
                button: button.to_string(),
                click_count,
                modifiers: 0,
            },
        )
        .await
}

/// 聚焦后端 DOM 节点并通过 `Input.insertText` 填写文本（完美兼容中文与特殊符号）。
pub async fn fill_ref(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    entry: &AxRefEntry,
    text: &str,
    clear_existing: bool,
) -> Result<(f64, f64), String> {
    let norm = resolve_ref_norm_center(engine, tab_id, entry).await?;
    click_norm(engine, tab_id, norm.0, norm.1, "left", 1).await?;
    if let Some(bid) = entry.backend_node_id {
        let _ = engine
            .send_cdp(tab_id, "DOM.focus", json!({ "backendNodeId": bid }))
            .await;
    }
    if clear_existing {
        let _ = eval_isolated(
            engine,
            tab_id,
            "if (document.activeElement && 'value' in document.activeElement) { \
             document.activeElement.select?.(); }",
        )
        .await;
        let mod_mask = if cfg!(target_os = "macos") { 4 } else { 2 };
        let _ = press_combo(engine, tab_id, "a", mod_mask).await;
        let _ = press_combo(engine, tab_id, "Backspace", 0).await;
    }
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::InsertText {
                text: text.to_string(),
            },
        )
        .await?;
    Ok(norm)
}

/// 按组合键（如 `"Enter"` / `"ctrl+a"` / `"cmd+k"`）。
pub async fn press_keys(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    combo: &str,
) -> Result<(), String> {
    let mut modifiers = 0u32;
    let mut main_key = "";
    for part in combo.split('+').map(str::trim).filter(|p| !p.is_empty()) {
        match part.to_ascii_lowercase().as_str() {
            "alt" | "option" => modifiers |= 1,
            "ctrl" | "control" => modifiers |= 2,
            "meta" | "cmd" | "command" => modifiers |= 4,
            "shift" => modifiers |= 8,
            _ => main_key = part,
        }
    }
    if main_key.is_empty() {
        return Err(format!("无效按键描述: {combo}"));
    }
    let normalized = match main_key.to_ascii_lowercase().as_str() {
        "enter" | "return" => "Enter",
        "tab" => "Tab",
        "esc" | "escape" => "Escape",
        "backspace" => "Backspace",
        "delete" | "del" => "Delete",
        "space" => " ",
        "arrowup" | "up" => "ArrowUp",
        "arrowdown" | "down" => "ArrowDown",
        "arrowleft" | "left" => "ArrowLeft",
        "arrowright" | "right" => "ArrowRight",
        _ => main_key,
    };
    press_combo(engine, tab_id, normalized, modifiers).await
}

async fn press_combo(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    key: &str,
    modifiers: u32,
) -> Result<(), String> {
    let vkey = virtual_key_code(key);
    let code = if key.len() == 1 && key.chars().all(|c| c.is_ascii_alphabetic()) {
        format!("Key{}", key.to_ascii_uppercase())
    } else {
        key.to_string()
    };
    let text = (key.chars().count() == 1 && modifiers == 0).then(|| key.to_string());
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::Key {
                action: "down".into(),
                key: key.to_string(),
                code: code.clone(),
                text,
                virtual_key_code: Some(vkey),
                modifiers,
            },
        )
        .await?;
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::Key {
                action: "up".into(),
                key: key.to_string(),
                code,
                text: None,
                virtual_key_code: Some(vkey),
                modifiers,
            },
        )
        .await
}

async fn current_css_viewport(engine: &dyn BrowserEngine, tab_id: &BrowserTabId) -> (f64, f64) {
    if let Ok(metrics) = engine
        .send_cdp(tab_id, "Page.getLayoutMetrics", json!({}))
        .await
    {
        for key in ["cssVisualViewport", "cssLayoutViewport", "layoutViewport"] {
            if let Some(vp) = metrics.get(key)
                && let (Some(w), Some(h)) = (
                    vp.get("clientWidth").and_then(Value::as_f64),
                    vp.get("clientHeight").and_then(Value::as_f64),
                )
                && w > 0.0
                && h > 0.0
            {
                return (w, h);
            }
        }
    }
    (1280.0, 800.0)
}

async fn wait_document_settled(engine: &dyn BrowserEngine, tab_id: &BrowserTabId) {
    for _ in 0..20 {
        let ready = eval_isolated(engine, tab_id, "document.readyState")
            .await
            .ok()
            .and_then(|v| v.as_str().map(str::to_string));
        if matches!(ready.as_deref(), Some("interactive" | "complete")) {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}
