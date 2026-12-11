//! 模型设置「智能路由」表单受控状态与校验保存逻辑（从 `routing_panel.rs` 拆出，守 500 行预算）。

use gpui_kit::component::input::InputState;
use gpui_kit::{App, AppContext as _, Context, Entity, Window};
use zhuye_desktop_host::services::models::editor::{
    RoutingPolicyPatch, apply_routing_policy, parsed_model_routing_cfg, toggle_model_routing_bool,
};

use crate::ui::primitives::tr;
use crate::ui::settings::groups_section::GroupsSectionView;

/// 智能路由表单受控实体集合，由 `GroupsSectionView` 持有并与 `ZhuyeConfig` 双向同步。
pub struct RoutingPanelInputs {
    pub in_hysteresis: Entity<InputState>,
    pub in_tier_cheap: Entity<InputState>,
    pub in_tier_standard: Entity<InputState>,
    pub in_tier_flagship: Entity<InputState>,
    pub in_eff_low: Entity<InputState>,
    pub in_eff_medium: Entity<InputState>,
    pub in_eff_high: Entity<InputState>,
    pub in_eff_xhigh: Entity<InputState>,
    pub in_eff_max: Entity<InputState>,
    pub in_eff_ultra: Entity<InputState>,
    pub in_max_attempts: Entity<InputState>,
    pub in_fallbacks: Entity<InputState>,
}

impl RoutingPanelInputs {
    pub fn new(window: &mut Window, cx: &mut App) -> Self {
        let mut mk = |ph: &str, cx: &mut App| {
            let ph_s = ph.to_string();
            cx.new(|cx| InputState::new(window, cx).placeholder(ph_s))
        };
        Self {
            in_hysteresis: mk("2", cx),
            in_tier_cheap: mk("provider/fast-model", cx),
            in_tier_standard: mk("provider/balanced-model", cx),
            in_tier_flagship: mk("provider/flagship-model", cx),
            in_eff_low: mk("provider/fast-model", cx),
            in_eff_medium: mk("provider/balanced-model", cx),
            in_eff_high: mk("provider/pro-model", cx),
            in_eff_xhigh: mk("provider/flagship-model", cx),
            in_eff_max: mk("provider/flagship-model", cx),
            in_eff_ultra: mk("provider/flagship-model", cx),
            in_max_attempts: mk("10", cx),
            in_fallbacks: mk("openai/gpt-4o-mini, anthropic/claude-haiku-4-5", cx),
        }
    }
}

impl GroupsSectionView {
    /// 将当前 `self.cfg` 中的路由与 `model-routing` 参数同步到输入框实体。
    pub fn sync_routing_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mr = parsed_model_routing_cfg(&self.cfg);
        let main = self
            .cfg
            .routing
            .as_ref()
            .map(|r| r.main.clone())
            .unwrap_or_default();
        let comp = main.complexity.clone().unwrap_or_default();
        let max_attempts = self
            .cfg
            .routing
            .as_ref()
            .and_then(|r| r.max_attempts)
            .map(|n| n.to_string())
            .unwrap_or_default();
        let fallbacks = main.fallbacks.join(", ");

        let mut set = |ent: &Entity<InputState>, val: String, cx: &mut Context<Self>| {
            ent.update(cx, |st, cx| st.set_value(val, window, cx));
        };
        set(
            &self.routing_inputs.in_hysteresis,
            mr.hysteresis.to_string(),
            cx,
        );
        set(
            &self.routing_inputs.in_tier_cheap,
            mr.tiers.cheap.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_tier_standard,
            mr.tiers.standard.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_tier_flagship,
            mr.tiers.flagship.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_eff_low,
            comp.low.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_eff_medium,
            comp.medium.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_eff_high,
            comp.high.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_eff_xhigh,
            comp.xhigh.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_eff_max,
            comp.max.unwrap_or_default(),
            cx,
        );
        set(
            &self.routing_inputs.in_eff_ultra,
            comp.ultra.unwrap_or_default(),
            cx,
        );
        set(&self.routing_inputs.in_max_attempts, max_attempts, cx);
        set(&self.routing_inputs.in_fallbacks, fallbacks, cx);
    }

    /// 切换 `model-routing` 插件配置中的单个布尔项并立即保存热重载。
    pub(crate) fn toggle_mr_bool(&mut self, field: &str, next: bool, cx: &mut Context<Self>) {
        toggle_model_routing_bool(&mut self.cfg, field, next);
        self.error = None;
        self.persist_all(false, cx);
    }

    /// 校验并提交 `[plugins.config.model-routing]` 与 `[routing.main]` 表单。
    pub fn commit_routing_policy(&mut self, cx: &mut Context<Self>) {
        let opt = |ent: &Entity<InputState>| -> Option<String> {
            let v = ent.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let patch = RoutingPolicyPatch {
            hysteresis_raw: self
                .routing_inputs
                .in_hysteresis
                .read(cx)
                .value()
                .to_string(),
            max_attempts_raw: self
                .routing_inputs
                .in_max_attempts
                .read(cx)
                .value()
                .to_string(),
            tier_cheap: opt(&self.routing_inputs.in_tier_cheap),
            tier_standard: opt(&self.routing_inputs.in_tier_standard),
            tier_flagship: opt(&self.routing_inputs.in_tier_flagship),
            eff_low: opt(&self.routing_inputs.in_eff_low),
            eff_medium: opt(&self.routing_inputs.in_eff_medium),
            eff_high: opt(&self.routing_inputs.in_eff_high),
            eff_xhigh: opt(&self.routing_inputs.in_eff_xhigh),
            eff_max: opt(&self.routing_inputs.in_eff_max),
            eff_ultra: opt(&self.routing_inputs.in_eff_ultra),
            fallbacks_raw: self
                .routing_inputs
                .in_fallbacks
                .read(cx)
                .value()
                .to_string(),
        };
        if let Err(err) = apply_routing_policy(&mut self.cfg, patch) {
            self.error = Some(err.message().into());
            cx.notify();
            return;
        }
        self.error = None;
        self.notice = Some(tr("settings.routing.saved", cx));
        self.persist_all(false, cx);
    }
}
