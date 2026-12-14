//! 面向开发调试与高阶网页操控的驱动扩展原语（OOPIF 子帧透传、Shadow DOM、拖拽、文件注入、Auto-Wait、仿真与 PDF）。

use std::path::PathBuf;

use serde_json::{Value, json};
use zhuye_browser_ipc::BrowserTabId;

use crate::browser_backend::engine::BrowserEngine;
use crate::browser_backend::input::BrowserInputEvent;
use crate::domain::browser::snapshot::{AxSnapshot, build_ax_snapshot};

pub(in crate::browser_backend) const DEEP_QUERY_FN: &str = r#"function querySelectorDeep(root, sel) {
  const direct = root.querySelector(sel);
  if (direct) return direct;
  const all = root.querySelectorAll('*');
  for (const el of all) {
    if (el.shadowRoot) {
      const hit = querySelectorDeep(el.shadowRoot, sel);
      if (hit) return hit;
    }
  }
  return null;
}"#;

/// 在主文档或指定跨域子帧（`session_id`）的隔离世界执行 JS 并返回 JSON 值。
pub async fn eval_in_session(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    expression: &str,
) -> Result<Value, String> {
    let mut ctx_id: Option<i64> = None;
    if let Ok(tree) = engine
        .send_cdp_session(tab_id, session_id, "Page.getFrameTree", json!({}))
        .await
        && let Some(frame_id) = tree.pointer("/frameTree/frame/id").and_then(Value::as_str)
        && let Ok(world) = engine
            .send_cdp_session(
                tab_id,
                session_id,
                "Page.createIsolatedWorld",
                json!({
                    "frameId": frame_id,
                    "worldName": "zhuye_actuator",
                    "grantUniveralAccess": true
                }),
            )
            .await
    {
        ctx_id = world.get("executionContextId").and_then(Value::as_i64);
    }

    let mut params = json!({
        "expression": expression,
        "returnByValue": true,
        "awaitPromise": true
    });
    if let Some(cid) = ctx_id {
        params["contextId"] = json!(cid);
    }
    let reply = engine
        .send_cdp_session(tab_id, session_id, "Runtime.evaluate", params)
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

/// 捕获主页面或跨域子帧的裁剪可及性树快照。
pub async fn capture_ax_snapshot_in_session(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    max_lines: usize,
) -> Result<AxSnapshot, String> {
    let _ = engine
        .send_cdp_session(tab_id, session_id, "Accessibility.enable", json!({}))
        .await;
    let _ = engine
        .send_cdp_session(tab_id, session_id, "DOM.enable", json!({}))
        .await;
    let tree = engine
        .send_cdp_session(tab_id, session_id, "Accessibility.getFullAXTree", json!({}))
        .await?;
    Ok(build_ax_snapshot(&tree, max_lines))
}

/// 解析 CSS 选择器（穿透开放 Shadow DOM），滚入视口并校验可见性后返回归一化中心坐标。
pub async fn resolve_selector_norm_center(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    selector: &str,
) -> Result<(f64, f64), String> {
    let sel_json = serde_json::to_string(selector).unwrap_or_else(|_| "\"\"".into());
    let expr = format!(
        r#"(() => {{
            {DEEP_QUERY_FN}
            const el = querySelectorDeep(document, {sel_json});
            if (!el) return {{ err: "未找到元素" }};
            el.scrollIntoView({{ block: "center", inline: "center", behavior: "instant" }});
            const r = el.getBoundingClientRect();
            const style = window.getComputedStyle(el);
            if (r.width <= 0 || r.height <= 0 || style.visibility === "hidden" || style.display === "none") {{
                return {{ err: "元素不可见或尺寸为零" }};
            }}
            const vw = Math.max(window.innerWidth || 1, 1);
            const vh = Math.max(window.innerHeight || 1, 1);
            return {{ nx: (r.left + r.width / 2) / vw, ny: (r.top + r.height / 2) / vh }};
        }})()"#
    );
    let val = eval_in_session(engine, tab_id, session_id, &expr).await?;
    if let Some(err) = val.get("err").and_then(Value::as_str) {
        return Err(format!("{err}: {selector}"));
    }
    let nx = val
        .get("nx")
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("解析元素位置失败: {selector}"))?;
    let ny = val
        .get("ny")
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("解析元素位置失败: {selector}"))?;
    Ok((nx.clamp(0.0, 1.0), ny.clamp(0.0, 1.0)))
}

/// 平滑插值拖拽（按下起点 → 多步移动 → 释放终点，适配滑块、看板与画布）。
pub async fn drag_norm(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    from: (f64, f64),
    to: (f64, f64),
    steps: usize,
) -> Result<(), String> {
    let total_steps = steps.clamp(4, 30);
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::MouseMove {
                x: from.0,
                y: from.1,
                modifiers: 0,
            },
        )
        .await?;
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::MouseDown {
                x: from.0,
                y: from.1,
                button: "left".into(),
                click_count: 1,
                modifiers: 0,
            },
        )
        .await?;
    for i in 1..=total_steps {
        let t = i as f64 / total_steps as f64;
        engine
            .dispatch_input(
                tab_id,
                BrowserInputEvent::MouseMove {
                    x: from.0 + (to.0 - from.0) * t,
                    y: from.1 + (to.1 - from.1) * t,
                    modifiers: 0,
                },
            )
            .await?;
    }
    engine
        .dispatch_input(
            tab_id,
            BrowserInputEvent::MouseUp {
                x: to.0,
                y: to.1,
                button: "left".into(),
                click_count: 1,
                modifiers: 0,
            },
        )
        .await
}

/// 选择 `<select>` 下拉项（支持按 option `value` 或显示文本精确匹配并触发 `input`/`change` 事件）。
pub async fn select_option_in_session(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    backend_node_id: Option<i64>,
    selector: Option<&str>,
    target_value: &str,
) -> Result<String, String> {
    let target_json = serde_json::to_string(target_value).unwrap_or_else(|_| "\"\"".into());
    if let Some(bid) = backend_node_id {
        let resolved = engine
            .send_cdp_session(
                tab_id,
                session_id,
                "DOM.resolveNode",
                json!({ "backendNodeId": bid }),
            )
            .await?;
        let obj_id = resolved
            .pointer("/object/objectId")
            .and_then(Value::as_str)
            .ok_or_else(|| "无法解析 <select> 运行时对象".to_string())?;
        let fn_decl = r#"function(val) {
            const opts = Array.from(this.options || []);
            const hit = opts.find(o => o.value === val || o.textContent.trim() === val);
            if (!hit) return { err: "未找到匹配的选项" };
            hit.selected = true;
            this.value = hit.value;
            this.dispatchEvent(new Event("input", { bubbles: true }));
            this.dispatchEvent(new Event("change", { bubbles: true }));
            return { value: hit.value };
        }"#;
        let call = engine
            .send_cdp_session(
                tab_id,
                session_id,
                "Runtime.callFunctionOn",
                json!({
                    "objectId": obj_id,
                    "functionDeclaration": fn_decl,
                    "arguments": [{ "value": target_value }],
                    "returnByValue": true
                }),
            )
            .await?;
        if let Some(err) = call.pointer("/result/value/err").and_then(Value::as_str) {
            return Err(err.to_string());
        }
        return Ok(call
            .pointer("/result/value/value")
            .and_then(Value::as_str)
            .unwrap_or(target_value)
            .to_string());
    }

    let sel = selector.ok_or_else(|| "select_option 需要提供 ref 或 selector".to_string())?;
    let sel_json = serde_json::to_string(sel).unwrap_or_else(|_| "\"\"".into());
    let expr = format!(
        r#"(() => {{
            {DEEP_QUERY_FN}
            const el = querySelectorDeep(document, {sel_json});
            if (!el || !el.options) return {{ err: "未找到目标 <select> 元素" }};
            const hit = Array.from(el.options).find(o => o.value === {target_json} || o.textContent.trim() === {target_json});
            if (!hit) return {{ err: "未找到匹配的下拉选项" }};
            hit.selected = true;
            el.value = hit.value;
            el.dispatchEvent(new Event("input", {{ bubbles: true }}));
            el.dispatchEvent(new Event("change", {{ bubbles: true }}));
            return {{ value: hit.value }};
        }})()"#
    );
    let val = eval_in_session(engine, tab_id, session_id, &expr).await?;
    if let Some(err) = val.get("err").and_then(Value::as_str) {
        return Err(err.to_string());
    }
    Ok(val
        .get("value")
        .and_then(Value::as_str)
        .unwrap_or(target_value)
        .to_string())
}

/// 将本地安全文件路径直接注入 `<input type="file">`（绕开原生系统文件选择器）。
pub async fn upload_files_to_input(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    backend_node_id: Option<i64>,
    selector: Option<&str>,
    files: &[PathBuf],
) -> Result<usize, String> {
    let _ = engine
        .send_cdp_session(tab_id, session_id, "DOM.enable", json!({}))
        .await;
    let paths: Vec<String> = files
        .iter()
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    if let Some(bid) = backend_node_id {
        engine
            .send_cdp_session(
                tab_id,
                session_id,
                "DOM.setFileInputFiles",
                json!({ "backendNodeId": bid, "files": paths }),
            )
            .await?;
        return Ok(files.len());
    }

    let sel = selector.unwrap_or("input[type=\"file\"]");
    let doc = engine
        .send_cdp_session(
            tab_id,
            session_id,
            "DOM.getDocument",
            json!({ "depth": 0, "pierce": true }),
        )
        .await?;
    let root_id = doc
        .pointer("/root/nodeId")
        .and_then(Value::as_i64)
        .ok_or_else(|| "无法获取 DOM 根节点".to_string())?;
    let found = engine
        .send_cdp_session(
            tab_id,
            session_id,
            "DOM.querySelector",
            json!({ "nodeId": root_id, "selector": sel }),
        )
        .await?;
    let node_id = found
        .get("nodeId")
        .and_then(Value::as_i64)
        .filter(|&id| id > 0)
        .ok_or_else(|| format!("未找到文件输入框: {sel}"))?;
    engine
        .send_cdp_session(
            tab_id,
            session_id,
            "DOM.setFileInputFiles",
            json!({ "nodeId": node_id, "files": paths }),
        )
        .await?;
    Ok(files.len())
}
