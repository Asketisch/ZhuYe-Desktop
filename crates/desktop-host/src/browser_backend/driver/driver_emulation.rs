//! 浏览器截屏/PDF 导出、Auto-Wait 等待条件与设备/媒体/离线仿真原语。

use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
use zhuye_browser_ipc::BrowserTabId;

use super::driver_debug::{DEEP_QUERY_FN, eval_in_session};
use crate::browser_backend::actuator::BrowserActuator;
use crate::browser_backend::engine::BrowserEngine;
use crate::domain::codec::base64_decode;

/// 截取当前标签页高清 PNG（`full_page = true` 时启用整页超视口长截图）。
pub async fn capture_screenshot_png_ext(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    full_page: bool,
) -> Result<Vec<u8>, String> {
    let res = engine
        .send_cdp(
            tab_id,
            "Page.captureScreenshot",
            json!({
                "format": "png",
                "fromSurface": true,
                "captureBeyondViewport": full_page
            }),
        )
        .await?;
    let b64 = res
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| "Page.captureScreenshot 未返回数据".to_string())?;
    base64_decode(b64).ok_or_else(|| "截图 Base64 解码失败".to_string())
}

/// 通过 `Page.printToPDF` 将当前页面渲染保存为 PDF 文件并返回字节数。
pub async fn export_pdf_file(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    dest_path: &Path,
) -> Result<usize, String> {
    let res = engine
        .send_cdp(
            tab_id,
            "Page.printToPDF",
            json!({ "printBackground": true, "preferCSSPageSize": true }),
        )
        .await?;
    let b64 = res
        .get("data")
        .and_then(Value::as_str)
        .ok_or_else(|| "Page.printToPDF 未返回 PDF 数据".to_string())?;
    let bytes = base64_decode(b64).ok_or_else(|| "PDF Base64 解码失败".to_string())?;
    if let Some(parent) = dest_path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("创建 PDF 目录失败: {e}"))?;
    }
    std::fs::write(dest_path, &bytes).map_err(|e| format!("保存 PDF 文件失败: {e}"))?;
    Ok(bytes.len())
}

/// Auto-Wait：轮询等待 `selector` 可见、`text` 出现、`url_contains`、`network_idle` 或 `js` 为真。
pub async fn wait_condition(
    actuator: &BrowserActuator,
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    session_id: Option<&str>,
    kind: &str,
    value: &str,
    timeout_ms: u64,
) -> Result<String, String> {
    let limit = Duration::from_millis(timeout_ms.clamp(100, 30_000));
    let start = tokio::time::Instant::now();
    loop {
        let matched = match kind {
            "network_idle" => {
                let quiet_ms = value.trim().parse::<u64>().unwrap_or(400).clamp(100, 5000);
                actuator.is_network_idle(tab_id, quiet_ms).await
            }
            "url_contains" => {
                let v = eval_in_session(engine, tab_id, session_id, "window.location.href").await;
                v.ok()
                    .and_then(|u| u.as_str().map(|s| s.contains(value)))
                    .unwrap_or(false)
            }
            "text" => {
                let text_json = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
                let expr = format!(
                    "Boolean(document.body && document.body.innerText && document.body.innerText.includes({text_json}))"
                );
                eval_in_session(engine, tab_id, session_id, &expr)
                    .await
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            }
            "selector" => {
                let sel_json = serde_json::to_string(value).unwrap_or_else(|_| "\"\"".into());
                let expr = format!(
                    r#"(() => {{
                        {DEEP_QUERY_FN}
                        const el = querySelectorDeep(document, {sel_json});
                        if (!el) return false;
                        const r = el.getBoundingClientRect();
                        const st = window.getComputedStyle(el);
                        return r.width > 0 && r.height > 0 && st.visibility !== "hidden" && st.display !== "none";
                    }})()"#
                );
                eval_in_session(engine, tab_id, session_id, &expr)
                    .await
                    .ok()
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false)
            }
            "js" => eval_in_session(engine, tab_id, session_id, &format!("Boolean({value})"))
                .await
                .ok()
                .and_then(|v| v.as_bool())
                .unwrap_or(false),
            other => return Err(format!("不支持的等待条件类型: {other}")),
        };
        if matched {
            return Ok(format!(
                "等待条件已满足 ({kind}={value}, 耗时 {}ms)",
                start.elapsed().as_millis()
            ));
        }
        if start.elapsed() >= limit {
            return Err(format!(
                "等待超时 ({kind}={value}, 超过 {}ms)",
                limit.as_millis()
            ));
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
}

/// 下发设备视口预设、媒体色彩方案（dark/light）与网络离线/节流仿真。
#[allow(clippy::too_many_arguments)]
pub async fn apply_emulation(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    preset: Option<&str>,
    width: Option<u32>,
    height: Option<u32>,
    dpr: Option<f64>,
    color_scheme: Option<&str>,
    offline: Option<bool>,
) -> Result<String, String> {
    let mut notes = Vec::new();
    match preset {
        Some("reset") => {
            engine
                .send_cdp(tab_id, "Emulation.clearDeviceMetricsOverride", json!({}))
                .await?;
            let _ = engine
                .send_cdp(
                    tab_id,
                    "Emulation.setEmulatedMedia",
                    json!({ "features": [] }),
                )
                .await;
            let _ = engine
                .send_cdp(
                    tab_id,
                    "Network.emulateNetworkConditions",
                    json!({ "offline": false, "latency": 0, "downloadThroughput": -1, "uploadThroughput": -1 }),
                )
                .await;
            return Ok("已重置所有设备、主题与网络仿真覆盖".into());
        }
        Some("mobile") => {
            let (w, h, s) = (
                width.unwrap_or(390),
                height.unwrap_or(844),
                dpr.unwrap_or(3.0),
            );
            set_device_metrics(engine, tab_id, w, h, s, true).await?;
            notes.push(format!("mobile {w}x{h}@{s}x"));
        }
        Some("tablet") => {
            let (w, h, s) = (
                width.unwrap_or(768),
                height.unwrap_or(1024),
                dpr.unwrap_or(2.0),
            );
            set_device_metrics(engine, tab_id, w, h, s, true).await?;
            notes.push(format!("tablet {w}x{h}@{s}x"));
        }
        Some("desktop") => {
            let (w, h, s) = (
                width.unwrap_or(1280),
                height.unwrap_or(800),
                dpr.unwrap_or(1.0),
            );
            set_device_metrics(engine, tab_id, w, h, s, false).await?;
            notes.push(format!("desktop {w}x{h}@{s}x"));
        }
        None if width.is_some() && height.is_some() => {
            let (w, h, s) = (
                width.unwrap_or(1280),
                height.unwrap_or(800),
                dpr.unwrap_or(1.0),
            );
            set_device_metrics(engine, tab_id, w, h, s, false).await?;
            notes.push(format!("viewport {w}x{h}@{s}x"));
        }
        _ => {}
    }

    if let Some(scheme) = color_scheme {
        engine
            .send_cdp(
                tab_id,
                "Emulation.setEmulatedMedia",
                json!({ "features": [{ "name": "prefers-color-scheme", "value": scheme }] }),
            )
            .await?;
        notes.push(format!("color-scheme={scheme}"));
    }

    if let Some(is_off) = offline {
        engine
            .send_cdp(
                tab_id,
                "Network.emulateNetworkConditions",
                json!({
                    "offline": is_off,
                    "latency": 0,
                    "downloadThroughput": -1,
                    "uploadThroughput": -1
                }),
            )
            .await?;
        notes.push(format!("offline={is_off}"));
    }

    if notes.is_empty() {
        return Err("请至少指定 preset、width/height、color_scheme 或 offline".into());
    }
    Ok(format!("已应用仿真: {}", notes.join(", ")))
}

async fn set_device_metrics(
    engine: &dyn BrowserEngine,
    tab_id: &BrowserTabId,
    width: u32,
    height: u32,
    dpr: f64,
    mobile: bool,
) -> Result<(), String> {
    engine
        .send_cdp(
            tab_id,
            "Emulation.setDeviceMetricsOverride",
            json!({
                "width": width,
                "height": height,
                "deviceScaleFactor": dpr,
                "mobile": mobile
            }),
        )
        .await?;
    Ok(())
}
