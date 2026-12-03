//! 模型设置「智能路由」表单受控状态与校验保存逻辑（从 `routing_panel.rs` 拆出，守 500 行预算）。

use gpui_kit::component::input::InputState;
use gpui_kit::{App, AppContext as _, Context, Entity, Window};
use zhuye_config::schema::RoutingSection;
use zhuye_config::schema::agent::ComplexityRoutes;
use zhuye_desktop_host::services::plugins::{
    ModelRoutingConfig, TierBindingsConfig, bundled_plugin_default_on,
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

pub(crate) fn parsed_model_routing_cfg(cfg: &zhuye_config::ZhuyeConfig) -> ModelRoutingConfig {
    cfg.plugins
        .config
        .get("model-routing")
        .and_then(|v| serde_json::from_value::<ModelRoutingConfig>(v.clone()).ok())
        .unwrap_or_default()
}

pub(crate) fn set_bundled_plugin_flag(
    cfg: &mut zhuye_config::ZhuyeConfig,
    name: &str,
    enable: bool,
) {
    let matches_name = |v: &String| v.split('@').next() == Some(name);
    if enable {
        cfg.plugins.disabled_plugins.retain(|v| !matches_name(v));
        if !bundled_plugin_default_on(name) && !cfg.plugins.enabled_plugins.iter().any(matches_name)
        {
            cfg.plugins.enabled_plugins.push(name.to_string());
        }
    } else {
        cfg.plugins.enabled_plugins.retain(|v| !matches_name(v));
        if !cfg.plugins.disabled_plugins.iter().any(matches_name) {
            cfg.plugins.disabled_plugins.push(name.to_string());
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
        let mut val = self
            .cfg
            .plugins
            .config
            .get("model-routing")
            .and_then(|v| v.as_object().cloned())
            .unwrap_or_default();
        val.insert(field.to_string(), serde_json::Value::Bool(next));
        self.cfg
            .plugins
            .config
            .insert("model-routing".to_string(), serde_json::Value::Object(val));
        self.error = None;
        self.persist_all(false, cx);
    }

    /// 校验并提交 `[plugins.config.model-routing]` 与 `[routing.main]` 表单。
    pub fn commit_routing_policy(&mut self, cx: &mut Context<Self>) {
        let opt = |ent: &Entity<InputState>| -> Option<String> {
            let v = ent.read(cx).value().trim().to_string();
            (!v.is_empty()).then_some(v)
        };
        let hyst_raw = self
            .routing_inputs
            .in_hysteresis
            .read(cx)
            .value()
            .trim()
            .to_string();
        let hysteresis: u32 = match hyst_raw.parse::<u32>() {
            Ok(v) if (1..=20).contains(&v) => v,
            _ => {
                self.error = Some("hysteresis must be an integer between 1 and 20".into());
                cx.notify();
                return;
            }
        };
        let max_attempts_raw = self
            .routing_inputs
            .in_max_attempts
            .read(cx)
            .value()
            .trim()
            .to_string();
        let max_attempts = if max_attempts_raw.is_empty() {
            None
        } else {
            match max_attempts_raw.parse::<u32>() {
                Ok(v) if v >= 1 => Some(v),
                _ => {
                    self.error = Some("max_attempts must be a positive integer".into());
                    cx.notify();
                    return;
                }
            }
        };

        let mut mr = parsed_model_routing_cfg(&self.cfg);
        mr.hysteresis = hysteresis;
        mr.tiers = TierBindingsConfig {
            cheap: opt(&self.routing_inputs.in_tier_cheap),
            standard: opt(&self.routing_inputs.in_tier_standard),
            flagship: opt(&self.routing_inputs.in_tier_flagship),
        };
        if let Ok(val) = serde_json::to_value(&mr) {
            self.cfg
                .plugins
                .config
                .insert("model-routing".to_string(), val);
        }

        let complexity = ComplexityRoutes {
            low: opt(&self.routing_inputs.in_eff_low),
            medium: opt(&self.routing_inputs.in_eff_medium),
            high: opt(&self.routing_inputs.in_eff_high),
            xhigh: opt(&self.routing_inputs.in_eff_xhigh),
            max: opt(&self.routing_inputs.in_eff_max),
            ultra: opt(&self.routing_inputs.in_eff_ultra),
        };
        let has_complexity = complexity.low.is_some()
            || complexity.medium.is_some()
            || complexity.high.is_some()
            || complexity.xhigh.is_some()
            || complexity.max.is_some()
            || complexity.ultra.is_some();

        let fallbacks: Vec<String> = self
            .routing_inputs
            .in_fallbacks
            .read(cx)
            .value()
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(ToString::to_string)
            .collect();

        let routing = self.cfg.routing.get_or_insert_with(RoutingSection::default);
        routing.max_attempts = max_attempts;
        routing.main.fallbacks = fallbacks;
        routing.main.complexity = has_complexity.then_some(complexity);

        self.error = None;
        self.notice = Some(tr("settings.routing.saved", cx));
        self.persist_all(false, cx);
    }
}
