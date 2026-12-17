//! 默认内置插件的说明目录、参数表单架构与保存前校验（覆盖 23 项门控与运行时插件）。

use std::collections::HashMap;

use serde_json::{Map, Value};

use super::PluginUserConfigField;
use super::upstream_catalog::upstream_catalog;
use crate::error::{HostError, HostResult};

/// 内置插件中文描述清单（优先复用上游 `catalog.toml` SSOT，补充其余纯进程内默认插件）。
pub(super) fn bundled_description(name: &str) -> String {
    if let Some(desc) = upstream_catalog().descriptions.get(name) {
        return desc.clone();
    }
    match name {
        "tool-defer" => "启用 deferred_call 与 MCP 工具目录延迟加载，显著压缩工具 Schema Token",
        "privacy-masking" => {
            "出站请求自动替换密钥与 PII 为稳定占位符，并在响应回传后还原，阻断明文泄露"
        }
        "deliverables" => {
            "回合结束自动汇总工作区文件增删改与核心交付物，派发 WorkspaceChanges 卡片"
        }
        "btw" => "开启 /btw 轻量无历史旁白侧通道即时问答（不污染主会话上下文与归档）",
        "arena" => "启用多模型并行盲测对比与胜率榜（arena_compare / arena_vote）",
        "spill-locator" => "超长工具输出落盘后保留分页定位符，支持按需分段检索而不撑爆上下文",
        "memory-curator" => "提供记忆溯源统计、巩固整并与冲突合并策展工具",
        "skill-curator" => "严格隔离 .zhuye/skills-candidates/ 候选技能区与人工审批晋升流",
        "turn-meter" => "监测单回合上下文预算水位并向 UI 提示接近阈值信号",
        "harness-profile" => "提供 balanced / minimal / strict 三档运行时护栏档位切换与提示注入",
        "code-mode" => "在受控沙箱脚本 VM 中执行多步编排与只读状态查询（execute_script）",
        "workflow-dag" => "支持声明式条件工作流 DAG 编排、增量追加节点与并发恢复运行",
        "plan-mode" => {
            "启用 Plan 只读规划模式：提供 EnterPlanMode/ExitPlanMode/PlanWrite 工具、PlanModeGate 拦截与审批协调"
        }
        "goal-mode" => {
            "启用 Goal 目标自驱模式：提供 goal 工具、Op::EnterGoalMode/ExitGoalMode 控制面、TurnSettled 验真与自动续跑"
        }
        "smart-prompt" => {
            "启用按模型自适应提示词库（11 厂商层 + 31 变体 + 工具描述覆写）与 /prompt 控制面"
        }
        _ => "内置门控插件",
    }
    .to_string()
}

pub(super) fn lookup_plugin_config_value(
    configs: &HashMap<String, Value>,
    id: &str,
) -> Option<Value> {
    let bare = id.split('@').next().unwrap_or(id);
    configs.get(id).or_else(|| configs.get(bare)).cloned()
}

pub(super) fn bundled_user_config_fields(
    name: &str,
    raw: Option<&Value>,
) -> Vec<PluginUserConfigField> {
    let obj = raw.and_then(Value::as_object);
    match name {
        "model-routing" => model_routing_fields(obj),
        "background-watch" => background_watch_fields(obj),
        "privacy-masking" => privacy_masking_fields(obj),
        "deliverables" => deliverables_fields(obj),
        "turn-meter" => turn_meter_fields(obj),
        "harness-profile" => harness_profile_fields(obj),
        "goal-mode" => goal_mode_fields(obj),
        _ => Vec::new(),
    }
}

pub(super) fn validate_bundled_plugin_config(
    bare: &str,
    values: &Value,
) -> Option<HostResult<Value>> {
    match bare {
        "model-routing" => Some(validate_model_routing(values)),
        "background-watch" => Some(validate_background_watch(values)),
        "harness-profile" => Some(validate_harness_profile(values)),
        "turn-meter" => Some(validate_turn_meter(values)),
        "deliverables" => Some(validate_deliverables(values)),
        "goal-mode" => Some(validate_goal_mode(values)),
        _ => None,
    }
}

fn validate_model_routing(values: &Value) -> HostResult<Value> {
    let parsed: zhuye_model_routing::ModelRoutingConfig = serde_json::from_value(values.clone())
        .map_err(|e| HostError {
            msg: format!("invalid model-routing config: {e}"),
        })?;
    if parsed.hysteresis == 0 || parsed.hysteresis > 20 {
        return Err(HostError {
            msg: "model-routing.hysteresis must be between 1 and 20".into(),
        });
    }
    Ok(values.clone())
}

fn validate_background_watch(values: &Value) -> HostResult<Value> {
    let parsed: zhuye_plugin::BackgroundWatchConfig = serde_json::from_value(values.clone())
        .map_err(|e| HostError {
            msg: format!("invalid background-watch config: {e}"),
        })?;
    if !(1_000..=600_000).contains(&parsed.default_wait_timeout_ms) {
        return Err(HostError {
            msg: "background-watch.default_wait_timeout_ms must be between 1000 and 600000".into(),
        });
    }
    Ok(values.clone())
}

fn validate_harness_profile(values: &Value) -> HostResult<Value> {
    if let Some(profile) = values.get("profile").and_then(Value::as_str)
        && !matches!(profile.trim(), "balanced" | "minimal" | "strict")
    {
        return Err(HostError {
            msg: "harness-profile.profile must be one of balanced / minimal / strict".into(),
        });
    }
    Ok(values.clone())
}

fn validate_turn_meter(values: &Value) -> HostResult<Value> {
    if let Some(ratio) = values.get("warn_ratio").and_then(Value::as_f64)
        && (!(0.1..=1.0).contains(&ratio))
    {
        return Err(HostError {
            msg: "turn-meter.warn_ratio must be between 0.1 and 1.0".into(),
        });
    }
    Ok(values.clone())
}

fn validate_deliverables(values: &Value) -> HostResult<Value> {
    if let Some(max_files) = values.get("max_files").and_then(Value::as_u64)
        && !(1..=500).contains(&max_files)
    {
        return Err(HostError {
            msg: "deliverables.max_files must be between 1 and 500".into(),
        });
    }
    Ok(values.clone())
}

fn bool_field(
    obj: Option<&Map<String, Value>>,
    key: &str,
    title: &str,
    description: &str,
    default: bool,
) -> PluginUserConfigField {
    let value = obj
        .and_then(|m| m.get(key))
        .cloned()
        .unwrap_or(Value::Bool(default));
    PluginUserConfigField {
        key: key.into(),
        field_type: "boolean".into(),
        title: title.into(),
        description: Some(description.into()),
        required: false,
        sensitive: false,
        min: None,
        max: None,
        default_value: Some(Value::Bool(default)),
        value,
    }
}

fn number_field(
    obj: Option<&Map<String, Value>>,
    key: &str,
    title: &str,
    description: &str,
    min: f64,
    max: f64,
    default: Value,
) -> PluginUserConfigField {
    let value = obj
        .and_then(|m| m.get(key))
        .cloned()
        .unwrap_or_else(|| default.clone());
    PluginUserConfigField {
        key: key.into(),
        field_type: "number".into(),
        title: title.into(),
        description: Some(description.into()),
        required: false,
        sensitive: false,
        min: Some(min),
        max: Some(max),
        default_value: Some(default),
        value,
    }
}

fn string_field(
    obj: Option<&Map<String, Value>>,
    key: &str,
    title: &str,
    description: &str,
    default: &str,
) -> PluginUserConfigField {
    let value = obj
        .and_then(|m| m.get(key))
        .cloned()
        .unwrap_or_else(|| Value::String(default.into()));
    PluginUserConfigField {
        key: key.into(),
        field_type: "string".into(),
        title: title.into(),
        description: Some(description.into()),
        required: false,
        sensitive: false,
        min: None,
        max: None,
        default_value: Some(Value::String(default.into())),
        value,
    }
}

fn model_routing_fields(obj: Option<&Map<String, Value>>) -> Vec<PluginUserConfigField> {
    vec![
        bool_field(
            obj,
            "auto_tier",
            "启发式自动分级 (auto_tier)",
            "按上下文规模与提示特征在 cheap / standard / flagship 间切换",
            true,
        ),
        number_field(
            obj,
            "hysteresis",
            "降档迟滞轮数 (hysteresis)",
            "连续多少轮低复杂度任务才从高档退回低档以保护 prompt cache",
            1.0,
            20.0,
            serde_json::json!(2),
        ),
        bool_field(
            obj,
            "quota_tracking",
            "配额统计与耗尽冷却 (quota_tracking)",
            "在 AfterModelCall 统计用量并在触达阈值时触发凭据冷却",
            true,
        ),
        bool_field(
            obj,
            "models_dev_refresh",
            "models.dev 后台刷新 (models_dev_refresh)",
            "按 24h TTL 异步刷新模型目录元数据（mock 模式自动跳过）",
            true,
        ),
    ]
}

fn background_watch_fields(obj: Option<&Map<String, Value>>) -> Vec<PluginUserConfigField> {
    vec![
        bool_field(
            obj,
            "auto_wake_on_finish",
            "空闲期自动唤醒续跑 (auto_wake_on_finish)",
            "后台进程在当前回合结束后的空闲期完成时，自动唤醒会话并注入结果",
            true,
        ),
        bool_field(
            obj,
            "include_failed",
            "失败任务同样投递唤醒 (include_failed)",
            "非零退出码或启动失败的后台进程同样触发边界投递与自动唤醒",
            true,
        ),
        number_field(
            obj,
            "default_wait_timeout_ms",
            "默认等待超时毫秒数 (default_wait_timeout_ms)",
            "background_wait 未显式传 timeout_ms 时的默认挂起上限",
            1000.0,
            600000.0,
            serde_json::json!(120000),
        ),
        bool_field(
            obj,
            "kill_tool_enabled",
            "向模型暴露终止工具 (kill_tool_enabled)",
            "启用后模型可调用 background_kill 主动终止卡死或不再需要的后台命令",
            true,
        ),
    ]
}

fn privacy_masking_fields(obj: Option<&Map<String, Value>>) -> Vec<PluginUserConfigField> {
    vec![
        bool_field(
            obj,
            "enabled",
            "启用隐私双向脱敏 (enabled)",
            "出站替换敏感信息为占位符并在回包后本地还原",
            true,
        ),
        bool_field(
            obj,
            "mask_secrets",
            "脱敏 API Key / Bearer Token (mask_secrets)",
            "识别密钥与令牌模式并替换为稳定占位符",
            true,
        ),
        bool_field(
            obj,
            "mask_pii",
            "脱敏个人敏感信息 PII (mask_pii)",
            "识别邮箱、手机号、身份证与非回环 IP 等 PII 字段",
            true,
        ),
        bool_field(
            obj,
            "ignore_loopback_ip",
            "放行回环与本地测试 IP (ignore_loopback_ip)",
            "保留 127.0.0.1 / ::1 避免干扰本地调试与回环服务",
            true,
        ),
        bool_field(
            obj,
            "block_unmasked_leak",
            "拦截异常未脱敏外泄 (block_unmasked_leak)",
            "发现兜底规则仍残留高风险明文时阻断出站",
            false,
        ),
    ]
}

fn deliverables_fields(obj: Option<&Map<String, Value>>) -> Vec<PluginUserConfigField> {
    vec![
        bool_field(
            obj,
            "include_diff_preview",
            "随事件携带 diff 预览 (include_diff_preview)",
            "在回合结束 WorkspaceChanges 事件中附带局部 unified diff",
            true,
        ),
        number_field(
            obj,
            "max_files",
            "单轮最大交付物文件数 (max_files)",
            "单次 WorkspaceChanges 最多列举的变更文件数",
            1.0,
            500.0,
            serde_json::json!(50),
        ),
        number_field(
            obj,
            "max_preview_bytes",
            "单文件预览字节上限 (max_preview_bytes)",
            "diff_preview 截断保护阈值",
            256.0,
            65536.0,
            serde_json::json!(4096),
        ),
    ]
}

fn turn_meter_fields(obj: Option<&Map<String, Value>>) -> Vec<PluginUserConfigField> {
    vec![
        number_field(
            obj,
            "warn_ratio",
            "预算水位预警比例 (warn_ratio)",
            "当回合上下文占比超过该比例时输出 TurnMeter 水位提醒（0.1 - 1.0）",
            0.1,
            1.0,
            serde_json::json!(0.85),
        ),
        bool_field(
            obj,
            "show_always",
            "每轮总是展示计量摘要 (show_always)",
            "即使未触发高水位阈值也输出上下文预算计量 hint",
            false,
        ),
    ]
}

fn harness_profile_fields(obj: Option<&Map<String, Value>>) -> Vec<PluginUserConfigField> {
    vec![string_field(
        obj,
        "profile",
        "运行护栏档位 (balanced / minimal / strict)",
        "切换系统提示与自检护栏强度；可选 balanced、minimal 或 strict",
        "balanced",
    )]
}

fn goal_mode_fields(obj: Option<&Map<String, Value>>) -> Vec<PluginUserConfigField> {
    vec![number_field(
        obj,
        "max_turns",
        "默认最大自动续跑轮次 (max_turns)",
        "直连 /goal 进入目标模式且未显式覆盖时的最大续跑回合上限（1 - 256）",
        1.0,
        256.0,
        serde_json::json!(16),
    )]
}

fn validate_goal_mode(values: &Value) -> HostResult<Value> {
    if let Some(v) = values.get("max_turns") {
        let valid = v.as_u64().is_some_and(|n| (1..=256).contains(&n));
        if !valid {
            return Err(HostError {
                msg: "goal-mode.max_turns must be an integer between 1 and 256".into(),
            });
        }
    }
    Ok(values.clone())
}

/// 校验 `[plugins.config.remote-connect]` 表单输入字段。
pub(crate) fn validate_remote_connect_user_config(values: &Value) -> HostResult<Value> {
    let mut normalized = values.clone();
    let Some(obj) = normalized.as_object_mut() else {
        return Err(HostError {
            msg: "remote-connect config must be a JSON object".into(),
        });
    };
    if let Some(port_val) = obj.get("listen_port") {
        let port = port_val.as_u64().ok_or_else(|| HostError {
            msg: "listen_port 必须为整数".into(),
        })?;
        if !(1024..=65535).contains(&port) {
            return Err(HostError {
                msg: "listen_port 必须在 1024..=65535 之间".into(),
            });
        }
    }
    if let Some(raw_mode) = obj.get("trust_mode").and_then(Value::as_str) {
        let canonical = match raw_mode.trim().to_ascii_lowercase().as_str() {
            "same-user-auto" | "same_user_auto" => "same-user-auto",
            "same-user-plus-token" | "same_user_plus_token" => "same-user-plus-token",
            "token-only" | "token_only" => "token-only",
            other => {
                return Err(HostError {
                    msg: format!(
                        "无效的 trust_mode: {other}（支持 same-user-auto / same-user-plus-token / token-only）"
                    ),
                });
            }
        };
        obj.insert("trust_mode".into(), Value::String(canonical.into()));
    }
    if let Some(peers) = obj.get("manual_peers").and_then(Value::as_str) {
        obj.insert("manual_peers".into(), Value::String(peers.trim().into()));
    }
    Ok(normalized)
}
