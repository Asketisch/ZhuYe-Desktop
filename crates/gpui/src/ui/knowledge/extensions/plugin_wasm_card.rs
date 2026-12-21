//! 扩展中心「插件」页的 `[plugins.wasm]` 安全策略卡片（`@0.3.0` 签名验签 / HTTP 白名单 / KV 持久化）。

use std::rc::Rc;

use gpui_kit::component::input::{Input, InputState};
use gpui_kit::{
    AnyElement, App, AppContext as _, Entity, FontWeight, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled, Window, div, prelude::FluentBuilder as _, px,
};
use zhuye_desktop_host::services::plugins::PluginWasmPolicySnapshot;

use crate::theme::tokens::{RADIUS_MD, RADIUS_SM, ZhuyeTheme};
use crate::ui::primitives::{badge_pill, pill_btn, tr, tr_vars};

/// `[plugins.wasm]` 表单在 `MarketplacePageView` 中的本地草稿状态。
pub(crate) struct PluginWasmDraftState {
    pub(crate) expanded: bool,
    pub(crate) trust_mode: String,
    pub(crate) persist_kv: bool,
    pub(crate) public_keys_input: Entity<InputState>,
    pub(crate) allowlist_input: Entity<InputState>,
    pub(crate) timeout_input: Entity<InputState>,
    pub(crate) max_resp_kb_input: Entity<InputState>,
    pub(crate) max_kv_keys_input: Entity<InputState>,
    pub(crate) max_kv_kb_input: Entity<InputState>,
    pub(crate) error: Option<String>,
    pub(crate) saved_snapshot: PluginWasmPolicySnapshot,
}

impl PluginWasmDraftState {
    /// 构造默认关闭状态的 `[plugins.wasm]` 表单输入框集合。
    pub(crate) fn new(window: &mut Window, cx: &mut App) -> Self {
        let def = PluginWasmPolicySnapshot::default();
        let pk_ph = tr("marketplace.wasm.keysPh", cx);
        let al_ph = tr("marketplace.wasm.allowlistPh", cx);
        let public_keys_input = cx.new(|cx| InputState::new(window, cx).placeholder(pk_ph));
        let allowlist_input = cx.new(|cx| InputState::new(window, cx).placeholder(al_ph));
        let timeout_input = cx
            .new(|cx| InputState::new(window, cx).default_value(def.http_timeout_secs.to_string()));
        let max_resp_kb_input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value((def.http_max_response_bytes / 1024).to_string())
        });
        let max_kv_keys_input =
            cx.new(|cx| InputState::new(window, cx).default_value(def.max_kv_keys.to_string()));
        let max_kv_kb_input = cx.new(|cx| {
            InputState::new(window, cx).default_value((def.max_kv_total_bytes / 1024).to_string())
        });
        Self {
            expanded: false,
            trust_mode: def.trust_mode.clone(),
            persist_kv: def.persist_kv,
            public_keys_input,
            allowlist_input,
            timeout_input,
            max_resp_kb_input,
            max_kv_keys_input,
            max_kv_kb_input,
            error: None,
            saved_snapshot: def,
        }
    }

    /// 语言切换时更新输入框占位文案。
    pub(crate) fn sync_placeholders(&self, window: &mut Window, cx: &mut App) {
        let pk_ph = tr("marketplace.wasm.keysPh", cx);
        let al_ph = tr("marketplace.wasm.allowlistPh", cx);
        self.public_keys_input
            .update(cx, |st, cx| st.set_placeholder(pk_ph, window, cx));
        self.allowlist_input
            .update(cx, |st, cx| st.set_placeholder(al_ph, window, cx));
    }

    /// 将宿主机返回的最新 `[plugins.wasm]` 快照回填至草稿状态。
    pub(crate) fn apply_snapshot(
        &mut self,
        snap: PluginWasmPolicySnapshot,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.trust_mode = snap.trust_mode.clone();
        self.persist_kv = snap.persist_kv;
        let keys = snap.trusted_public_keys.join(", ");
        let allow = snap.http_allowlist.join(", ");
        let timeout = snap.http_timeout_secs.to_string();
        let resp_kb = (snap.http_max_response_bytes / 1024).max(1).to_string();
        let kv_keys = snap.max_kv_keys.to_string();
        let kv_kb = (snap.max_kv_total_bytes / 1024).max(1).to_string();
        self.public_keys_input
            .update(cx, |st, cx| st.set_value(keys, window, cx));
        self.allowlist_input
            .update(cx, |st, cx| st.set_value(allow, window, cx));
        self.timeout_input
            .update(cx, |st, cx| st.set_value(timeout, window, cx));
        self.max_resp_kb_input
            .update(cx, |st, cx| st.set_value(resp_kb, window, cx));
        self.max_kv_keys_input
            .update(cx, |st, cx| st.set_value(kv_keys, window, cx));
        self.max_kv_kb_input
            .update(cx, |st, cx| st.set_value(kv_kb, window, cx));
        self.saved_snapshot = snap;
        self.error = None;
    }

    /// 采集当前表单草稿构造待校验保存的策略快照。
    pub(crate) fn collect_snapshot(&self, cx: &App) -> Result<PluginWasmPolicySnapshot, String> {
        let parse_list = |s: String| -> Vec<String> {
            s.split([',', '\n', ';'])
                .map(|part| part.trim().to_string())
                .filter(|part| !part.is_empty())
                .collect()
        };
        let timeout_secs = self
            .timeout_input
            .read(cx)
            .value()
            .trim()
            .parse::<u64>()
            .map_err(|_| tr("marketplace.wasm.invalidNumber", cx))?;
        let resp_kb = self
            .max_resp_kb_input
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
            .map_err(|_| tr("marketplace.wasm.invalidNumber", cx))?;
        let max_kv_keys = self
            .max_kv_keys_input
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
            .map_err(|_| tr("marketplace.wasm.invalidNumber", cx))?;
        let kv_kb = self
            .max_kv_kb_input
            .read(cx)
            .value()
            .trim()
            .parse::<usize>()
            .map_err(|_| tr("marketplace.wasm.invalidNumber", cx))?;
        Ok(PluginWasmPolicySnapshot {
            trust_mode: self.trust_mode.clone(),
            trusted_public_keys: parse_list(self.public_keys_input.read(cx).value().to_string()),
            http_allowlist: parse_list(self.allowlist_input.read(cx).value().to_string()),
            http_timeout_secs: timeout_secs,
            http_max_response_bytes: resp_kb.saturating_mul(1024),
            persist_kv: self.persist_kv,
            max_kv_keys,
            max_kv_total_bytes: kv_kb.saturating_mul(1024),
        })
    }
}

type WasmActionCb = Rc<dyn Fn(&mut Window, &mut App)>;
type WasmModeCb = Rc<dyn Fn(String, &mut Window, &mut App)>;
type WasmToggleCb = Rc<dyn Fn(bool, &mut Window, &mut App)>;

/// `[plugins.wasm]` 策略卡片事件回调集合。
pub(crate) struct PluginWasmHandlers {
    pub(crate) on_toggle_expand: WasmActionCb,
    pub(crate) on_select_mode: WasmModeCb,
    pub(crate) on_toggle_kv: WasmToggleCb,
    pub(crate) on_save: WasmActionCb,
}

fn trust_mode_badge(
    mode: &str,
    t: &ZhuyeTheme,
    cx: &App,
) -> (String, gpui_kit::Hsla, gpui_kit::Hsla) {
    match mode {
        "require_signature" => (tr("marketplace.wasm.modeRequire", cx), t.ok_bg, t.ok),
        "optional_verified" => (
            tr("marketplace.wasm.modeOptional", cx),
            t.accent_soft,
            t.accent,
        ),
        _ => (tr("marketplace.wasm.modeOff", cx), t.warn_bg, t.warn),
    }
}

fn field_row(label: String, hint: String, control: AnyElement, t: &ZhuyeTheme) -> AnyElement {
    div()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .flex_1()
                .min_w(px(0.0))
                .flex()
                .flex_col()
                .gap(px(2.0))
                .child(
                    div()
                        .text_size(px(t.fs_xs))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(t.fg)
                        .child(label),
                )
                .child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child(hint)),
        )
        .child(control)
        .into_any_element()
}

/// 渲染默认折叠的 `[plugins.wasm]` 安全策略卡片。
pub(crate) fn render_plugin_wasm_card(
    state: &PluginWasmDraftState,
    busy: bool,
    t: &ZhuyeTheme,
    cx: &App,
    h: PluginWasmHandlers,
) -> AnyElement {
    let (mode_label, mode_bg, mode_fg) = trust_mode_badge(&state.saved_snapshot.trust_mode, t, cx);
    let summary = tr_vars(
        "marketplace.wasm.summary",
        &[
            (
                "allow",
                state.saved_snapshot.http_allowlist.len().to_string(),
            ),
            (
                "kv",
                if state.saved_snapshot.persist_kv {
                    tr("common.on", cx)
                } else {
                    tr("common.off", cx)
                },
            ),
        ],
        cx,
    );
    let on_toggle = h.on_toggle_expand.clone();
    let on_save = h.on_save.clone();

    div()
        .p(px(12.0))
        .rounded(px(RADIUS_MD))
        .bg(t.surface)
        .border_1()
        .border_color(t.line)
        .flex()
        .flex_col()
        .gap(px(10.0))
        .child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap(px(12.0))
                .child(
                    div()
                        .flex_1()
                        .min_w(px(0.0))
                        .flex()
                        .flex_col()
                        .gap(px(4.0))
                        .child(
                            div()
                                .flex()
                                .flex_wrap()
                                .items_center()
                                .gap(px(6.0))
                                .child(
                                    div()
                                        .text_size(px(t.fs_sm))
                                        .font_weight(FontWeight::SEMIBOLD)
                                        .text_color(t.fg)
                                        .child(tr("marketplace.wasm.title", cx)),
                                )
                                .child(badge_pill(mode_label, mode_bg, mode_fg, t))
                                .child(badge_pill(summary, t.surface_2, t.fg_3, t)),
                        )
                        .child(
                            div()
                                .text_size(px(t.fs_xs))
                                .text_color(t.fg_3)
                                .child(tr("marketplace.wasm.desc", cx)),
                        ),
                )
                .child(
                    pill_btn(
                        "pl-wasm-expand",
                        if state.expanded {
                            tr("common.collapse", cx)
                        } else {
                            tr("marketplace.csConfigBtn", cx)
                        },
                        state.expanded,
                        t,
                    )
                    .on_click(move |_, w, cx| on_toggle(w, cx)),
                ),
        )
        .when(state.expanded, |card| {
            let modes = [
                ("off", tr("marketplace.wasm.modeOff", cx)),
                ("optional_verified", tr("marketplace.wasm.modeOptional", cx)),
                ("require_signature", tr("marketplace.wasm.modeRequire", cx)),
            ];
            let on_kv = h.on_toggle_kv.clone();
            let next_kv = !state.persist_kv;
            card.child(
                div()
                    .pt(px(8.0))
                    .border_t_1()
                    .border_color(t.line)
                    .flex()
                    .flex_col()
                    .gap(px(8.0))
                    .child(field_row(
                        tr("marketplace.wasm.trustModeLabel", cx),
                        tr("marketplace.wasm.trustModeHint", cx),
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .gap(px(4.0))
                            .children(modes.into_iter().map(|(id, lbl)| {
                                let selected = state.trust_mode == id;
                                let cb = h.on_select_mode.clone();
                                let id_owned = id.to_string();
                                pill_btn(format!("pl-wasm-mode-{id}"), lbl, selected, t)
                                    .on_click(move |_, w, cx| cb(id_owned.clone(), w, cx))
                            }))
                            .into_any_element(),
                        t,
                    ))
                    .child(field_row(
                        tr("marketplace.wasm.keysLabel", cx),
                        tr("marketplace.wasm.keysHint", cx),
                        div()
                            .w(px(280.0))
                            .child(Input::new(&state.public_keys_input))
                            .into_any_element(),
                        t,
                    ))
                    .child(field_row(
                        tr("marketplace.wasm.allowlistLabel", cx),
                        tr("marketplace.wasm.allowlistHint", cx),
                        div()
                            .w(px(280.0))
                            .child(Input::new(&state.allowlist_input))
                            .into_any_element(),
                        t,
                    ))
                    .child(field_row(
                        tr("marketplace.wasm.httpLimitsLabel", cx),
                        tr("marketplace.wasm.httpLimitsHint", cx),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(div().w(px(84.0)).child(Input::new(&state.timeout_input)))
                            .child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child("s"))
                            .child(
                                div()
                                    .w(px(96.0))
                                    .child(Input::new(&state.max_resp_kb_input)),
                            )
                            .child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child("KiB"))
                            .into_any_element(),
                        t,
                    ))
                    .child(field_row(
                        tr("marketplace.wasm.kvLabel", cx),
                        tr("marketplace.wasm.kvHint", cx),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                pill_btn(
                                    "pl-wasm-kv-toggle",
                                    if state.persist_kv {
                                        tr("common.on", cx)
                                    } else {
                                        tr("common.off", cx)
                                    },
                                    state.persist_kv,
                                    t,
                                )
                                .on_click(move |_, w, cx| on_kv(next_kv, w, cx)),
                            )
                            .child(
                                div()
                                    .w(px(72.0))
                                    .child(Input::new(&state.max_kv_keys_input)),
                            )
                            .child(div().w(px(84.0)).child(Input::new(&state.max_kv_kb_input)))
                            .child(div().text_size(px(t.fs_xs)).text_color(t.fg_4).child("KiB"))
                            .into_any_element(),
                        t,
                    ))
                    .when_some(state.error.clone(), |col, err| {
                        col.child(
                            div()
                                .px(px(8.0))
                                .py(px(5.0))
                                .rounded(px(RADIUS_SM))
                                .bg(t.danger_bg)
                                .text_size(px(t.fs_xs))
                                .text_color(t.danger)
                                .child(err),
                        )
                    })
                    .child(
                        div().flex().justify_end().child(
                            pill_btn("pl-wasm-save", tr("marketplace.wasm.saveBtn", cx), true, t)
                                .when(!busy, |btn| btn.on_click(move |_, w, cx| on_save(w, cx))),
                        ),
                    ),
            )
        })
        .into_any_element()
}
