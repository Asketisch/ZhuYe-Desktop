//! 桌面事件总线与基于 `activation_events` 的惰性插件匹配索引。

use std::collections::BTreeSet;

use zhuye_plugin_api::{ActivationEvent, DesktopEvent};

use super::loader::LoadedDesktopPlugin;

/// 判断某桌面事件是否应当激活或投递给指定插件。
pub(crate) fn plugin_matches_event(plugin: &LoadedDesktopPlugin, event: &DesktopEvent) -> bool {
    let topic = event.topic();
    plugin
        .manifest
        .activation_events
        .iter()
        .any(|ev| match (ev, event) {
            (ActivationEvent::Startup, _) => true,
            (ActivationEvent::Event { topic: t }, _) => t == "*" || t == topic,
            (ActivationEvent::Command { id }, DesktopEvent::CommandInvoked { command_id, .. }) => {
                id == command_id
            }
            (ActivationEvent::View { id }, DesktopEvent::UiAction { view_id, .. }) => id == view_id,
            (ActivationEvent::Uri { path_prefix }, DesktopEvent::UriOpened { path, .. }) => {
                uri_path_matches_prefix(path, path_prefix)
            }
            _ => false,
        })
}

fn uri_path_matches_prefix(path: &str, prefix: &str) -> bool {
    // 修复原因/依据：裸 starts_with 会让 /open 误匹配 /open-admin，必须按路径段边界匹配。
    if prefix.is_empty() {
        return false;
    }
    if prefix.ends_with('/') {
        path.starts_with(prefix)
    } else {
        path == prefix
            || path
                .strip_prefix(prefix)
                .is_some_and(|rest| rest.starts_with('/'))
    }
}

/// 从已加载桌面插件清单中筛出对指定事件感兴趣的目标插件 ID（有序去重）。
pub(crate) fn matching_plugins_for_event(
    plugins: &[LoadedDesktopPlugin],
    event: &DesktopEvent,
) -> Vec<String> {
    let mut out = BTreeSet::new();
    for p in plugins {
        if p.manifest.wasm.is_some() && plugin_matches_event(p, event) {
            out.insert(p.plugin_id.clone());
        }
    }
    out.into_iter().collect()
}

/// 筛出声明了匹配 Markdown 围栏语言渲染器的插件 ID。
pub(crate) fn find_fence_renderer_plugin(
    plugins: &[LoadedDesktopPlugin],
    lang: &str,
) -> Option<String> {
    let needle = lang.trim().to_ascii_lowercase();
    plugins.iter().find_map(|p| {
        p.manifest.wasm.as_ref()?;
        let hit = p.manifest.contributes.renderers.iter().any(|r| {
            matches!(&r.target, zhuye_plugin_api::RendererTarget::Fence { lang: l } if l.eq_ignore_ascii_case(&needle))
        });
        hit.then(|| p.plugin_id.clone())
    })
}

/// 筛出声明了匹配工具卡片渲染器的插件 ID（支持精确匹配与末尾 `*` 前缀通配）。
pub(crate) fn find_tool_renderer_plugin(
    plugins: &[LoadedDesktopPlugin],
    tool_name: &str,
) -> Option<String> {
    plugins.iter().find_map(|p| {
        p.manifest.wasm.as_ref()?;
        let hit = p.manifest.contributes.renderers.iter().any(|r| {
            let zhuye_plugin_api::RendererTarget::ToolCard { pattern } = &r.target else {
                return false;
            };
            pattern_matches(pattern, tool_name)
        });
        hit.then(|| p.plugin_id.clone())
    })
}

/// 筛出声明了匹配 `custom:<kind>` 对话卡片渲染器的插件 ID。
pub(crate) fn find_custom_card_plugin(
    plugins: &[LoadedDesktopPlugin],
    kind: &str,
) -> Option<String> {
    plugins.iter().find_map(|p| {
        p.manifest.wasm.as_ref()?;
        let hit = p.manifest.contributes.renderers.iter().any(|r| {
            matches!(&r.target, zhuye_plugin_api::RendererTarget::CustomCard { kind: k } if k == kind)
        });
        hit.then(|| p.plugin_id.clone())
    })
}

/// 筛出声明了 `@prefix` 提及提供者的插件 ID。
pub(crate) fn find_mention_provider_plugin(
    plugins: &[LoadedDesktopPlugin],
    prefix: &str,
) -> Option<String> {
    let needle = prefix.trim().to_ascii_lowercase();
    plugins.iter().find_map(|p| {
        p.manifest.wasm.as_ref()?;
        let hit = p
            .manifest
            .contributes
            .mentions
            .iter()
            .any(|m| m.prefix.eq_ignore_ascii_case(&needle));
        hit.then(|| p.plugin_id.clone())
    })
}

fn pattern_matches(pattern: &str, target: &str) -> bool {
    if let Some(prefix) = pattern.strip_suffix('*') {
        target.starts_with(prefix)
    } else {
        target == pattern
    }
}

#[cfg(test)]
mod uri_boundary_tests {
    use super::uri_path_matches_prefix;

    #[test]
    fn uri_prefix_enforces_segment_boundary() {
        assert!(uri_path_matches_prefix("/open", "/open"));
        assert!(uri_path_matches_prefix("/open/item", "/open"));
        assert!(uri_path_matches_prefix("/open/item", "/open/"));
        assert!(!uri_path_matches_prefix("/open-admin", "/open"));
        assert!(!uri_path_matches_prefix("/open", ""));
    }
}
