//! 斜杠命令注册表与前端直达命令执行器（对齐 `slashCommands.ts` / `slashEngine.ts`）。

use gpui_kit::App;
use zhuye_desktop_host::services;
use zhuye_protocol::ThreadId;

use crate::app::HostRuntime;
use crate::stores::policy::write_permission_preference;
use crate::stores::types::ToastKind;
use crate::stores::{AgentStoreHandle, DockTabKind, PreferencesStore};
use crate::ui::nav::{NavController, NavHandle, NavRoute, ShellActions};
use crate::ui::primitives::tr_vars;

/// 一条内置 Slash 命令元数据。
#[derive(Debug, Clone, Copy)]
pub struct SlashCmd {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub category: &'static str,
    pub summary_key: &'static str,
    pub hidden: bool,
}

/// 与 `src/logic/input/composer/slashCommands.ts` 对齐的核心命令清单。
pub const SLASH_COMMANDS: &[SlashCmd] = &[
    SlashCmd {
        name: "plan",
        aliases: &[],
        category: "mode",
        summary_key: "slash.enterPlan.desc",
        hidden: false,
    },
    SlashCmd {
        name: "goal",
        aliases: &[],
        category: "mode",
        summary_key: "slash.goal.desc",
        hidden: false,
    },
    SlashCmd {
        name: "compact",
        aliases: &[],
        category: "session",
        summary_key: "slash.compact.desc",
        hidden: false,
    },
    SlashCmd {
        name: "init",
        aliases: &[],
        category: "system",
        summary_key: "slash.init.desc",
        hidden: false,
    },
    SlashCmd {
        name: "btw",
        aliases: &[],
        category: "session",
        summary_key: "slash.side.desc",
        hidden: false,
    },
    SlashCmd {
        name: "side",
        aliases: &[],
        category: "session",
        summary_key: "slash.side.desc",
        hidden: false,
    },
    SlashCmd {
        name: "effort",
        aliases: &[],
        category: "mode",
        summary_key: "slash.effort.desc",
        hidden: false,
    },
    SlashCmd {
        name: "mode",
        aliases: &[],
        category: "permissions",
        summary_key: "slash.mode.desc",
        hidden: false,
    },
    SlashCmd {
        name: "model",
        aliases: &[],
        category: "model",
        summary_key: "slash.model.desc",
        hidden: false,
    },
    SlashCmd {
        name: "provider",
        aliases: &["prov"],
        category: "model",
        summary_key: "slash.provider.desc",
        hidden: false,
    },
    SlashCmd {
        name: "status",
        aliases: &[],
        category: "system",
        summary_key: "slash.status.desc",
        hidden: false,
    },
    SlashCmd {
        name: "help",
        aliases: &["?"],
        category: "help",
        summary_key: "slash.help.desc",
        hidden: false,
    },
    SlashCmd {
        name: "clear",
        aliases: &[],
        category: "session",
        summary_key: "slash.clear.desc",
        hidden: false,
    },
    SlashCmd {
        name: "interrupt",
        aliases: &[],
        category: "session",
        summary_key: "slash.interrupt.desc",
        hidden: false,
    },
    SlashCmd {
        name: "resume",
        aliases: &[],
        category: "session",
        summary_key: "slash.resume.desc",
        hidden: false,
    },
    SlashCmd {
        name: "rename",
        aliases: &[],
        category: "session",
        summary_key: "slash.rename.desc",
        hidden: false,
    },
    SlashCmd {
        name: "export",
        aliases: &[],
        category: "session",
        summary_key: "slash.export.desc",
        hidden: false,
    },
    SlashCmd {
        name: "usage",
        aliases: &[],
        category: "system",
        summary_key: "slash.usage.desc",
        hidden: false,
    },
    SlashCmd {
        name: "prompt",
        aliases: &[],
        category: "system",
        summary_key: "slash.prompt.desc",
        hidden: false,
    },
    SlashCmd {
        name: "context",
        aliases: &[],
        category: "system",
        summary_key: "slash.context.desc",
        hidden: false,
    },
    SlashCmd {
        name: "exit-plan",
        aliases: &["exitplan"],
        category: "mode",
        summary_key: "slash.exitPlan.desc",
        hidden: false,
    },
];

/// 纯解析后的斜杠指令分类（不依赖 GPUI 上下文或宿主状态）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParsedSlashCommand {
    /// 非 `/` 开头文本，作为普通消息提交。
    NotSlash,
    /// 桌面本地立即消费或路由的斜杠指令（如 `/clear`、`/compact`、`/help`、无参 `/goal`）。
    LocalOnly { cmd: String, arg: String },
    /// 未知 `/cmd` 或插件/宿主斜杠指令，按原样发往 Agent。
    ForwardToAgent,
    /// 无参 `/plan`（无附件时本地切换 Plan 模式；携带附件时进入 Plan 模式并投递附件）。
    BarePlan,
    /// `/plan <任务>`：切换 Plan 模式并直接提交首条/当前任务。
    PlanTask(String),
    /// `/goal <目标>`：挂载目标自校验器后再发送目标任务。
    StartGoal(String),
}

/// 执行斜杠命令结果分类。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlashOutcome {
    /// 已在本地直接消费（清空输入框）。
    Handled,
    /// 非内置本地指令，按原样提交给 Agent（含插件斜杠命令与 `/init` `/btw` `/side` 等）。
    ForwardToAgent,
    /// `/plan <任务>`：已写入 `plan` 偏好，交由提交流程建绑会话后以 plan 模式直接发送任务。
    PlanTask(String),
    /// `/goal <目标>`：交由提交流程先建绑会话并挂载目标自校验器，再发送首条目标任务。
    StartGoal(String),
}

/// 拆分斜杠命令与参数；非 `/` 开头返回 `None`。
fn split_slash(raw: &str) -> Option<(String, String)> {
    let trimmed = raw.trim();
    let body = trimmed.strip_prefix('/')?;
    let mut parts = body.splitn(2, char::is_whitespace);
    let cmd = parts.next().unwrap_or("").to_ascii_lowercase();
    let arg = parts.next().unwrap_or("").trim().to_string();
    Some((cmd, arg))
}

/// 纯函数解析斜杠指令意图，供 `submit_plan` 决策核心与命令执行器共享。
pub fn parse_slash_command(raw: &str) -> ParsedSlashCommand {
    let Some((cmd, arg)) = split_slash(raw) else {
        return ParsedSlashCommand::NotSlash;
    };
    match cmd.as_str() {
        "plan" if arg.is_empty() => ParsedSlashCommand::BarePlan,
        "plan" => ParsedSlashCommand::PlanTask(arg),
        "goal" if arg.is_empty() => ParsedSlashCommand::LocalOnly { cmd, arg },
        "goal" => ParsedSlashCommand::StartGoal(arg),
        "clear" | "interrupt" | "stop" | "compact" | "exit-plan" | "exitplan" | "mode"
        | "effort" | "export" | "rename" | "usage" | "context" | "status" | "model"
        | "provider" | "prov" | "prompt" | "help" | "?" => {
            ParsedSlashCommand::LocalOnly { cmd, arg }
        }
        _ => ParsedSlashCommand::ForwardToAgent,
    }
}

/// 将当前会话权限模式切换为 `plan` 并写入持久化偏好（供 Composer 与 `/plan` 共用）。
pub(crate) fn apply_plan_mode_selection(cx: &mut App, pending_sync: bool) {
    let loaded_sid = cx
        .try_global::<AgentStoreHandle>()
        .and_then(|h| h.0.read(cx).state().loaded_session_id().map(str::to_owned));
    // Plan 模式的指引由 `PermissionMode::Plan` 自动注入（`system.plan-mode`），
    // 不伪造不存在的 `"plan"` PromptSelection，以免覆盖模型/默认提示词或触发 `PROMPT_PROFILE_NOT_FOUND`。
    if let Some(prefs) = cx.try_global::<PreferencesStore>() {
        write_permission_preference(prefs, loaded_sid.as_deref(), "plan");
    }
    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
        h.0.update(cx, |store, cx| {
            store.set_permission_mode("plan", pending_sync, cx);
        });
    }
}

fn notify_toast(kind: ToastKind, msg: String, cx: &mut App) {
    if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
        h.0.update(cx, |store, cx| {
            store.push_toast(kind, msg, cx);
        });
    }
}

/// 执行斜杠命令。返回 `Handled` 表示由桌面直处理；`ForwardToAgent` / `PlanTask` / `StartGoal` 交提交流程。
pub fn execute_slash_command(raw: &str, cx: &mut App) -> SlashOutcome {
    match parse_slash_command(raw) {
        ParsedSlashCommand::NotSlash | ParsedSlashCommand::ForwardToAgent => {
            SlashOutcome::ForwardToAgent
        }
        ParsedSlashCommand::StartGoal(goal) => SlashOutcome::StartGoal(goal),
        ParsedSlashCommand::PlanTask(task) => {
            apply_plan_mode_selection(cx, false);
            SlashOutcome::PlanTask(task)
        }
        ParsedSlashCommand::BarePlan => {
            apply_plan_mode_selection(cx, true);
            if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                cx.spawn(async move |_| {
                    let _ = host
                        .tokio
                        .spawn(async move {
                            let _ = services::agent::set_permission_mode(&host.agent, "plan").await;
                        })
                        .await;
                })
                .detach();
            }
            SlashOutcome::Handled
        }
        ParsedSlashCommand::LocalOnly { cmd, arg } => execute_local_slash(&cmd, arg, cx),
    }
}

fn execute_local_slash(cmd: &str, arg: String, cx: &mut App) -> SlashOutcome {
    match cmd {
        "clear" => {
            if let Some(h) = cx.try_global::<AgentStoreHandle>().cloned() {
                h.0.update(cx, |s, cx| s.clear_to_home(cx));
            }
            NavController::go_home(cx);
            SlashOutcome::Handled
        }
        "interrupt" | "stop" => {
            if let (Some(host), Some(h)) = (
                cx.try_global::<HostRuntime>().cloned(),
                cx.try_global::<AgentStoreHandle>().cloned(),
            ) {
                h.0.update(cx, |s, _| s.interrupt(None, host.agent.clone()));
            }
            SlashOutcome::Handled
        }
        "compact" => {
            let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                return SlashOutcome::Handled;
            };
            let inst = (!arg.is_empty()).then_some(arg);
            cx.spawn(async move |_| {
                let _ = host
                    .tokio
                    .spawn(async move { services::agent::compact(&host.agent, inst).await })
                    .await;
            })
            .detach();
            notify_toast(ToastKind::Info, "Compacting context...".to_string(), cx);
            SlashOutcome::Handled
        }
        "plan" => SlashOutcome::Handled,
        "exit-plan" | "exitplan" => {
            let Some(host) = cx.try_global::<HostRuntime>().cloned() else {
                return SlashOutcome::Handled;
            };
            cx.spawn(async move |_| {
                let _ = host
                    .tokio
                    .spawn(async move { services::agent::exit_plan_mode(&host.agent).await })
                    .await;
            })
            .detach();
            SlashOutcome::Handled
        }
        "mode" => {
            if arg.is_empty() {
                notify_toast(
                    ToastKind::Info,
                    "Usage: /mode <auto|prompt|plan>".to_string(),
                    cx,
                );
                return SlashOutcome::Handled;
            }
            if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                let mode_str = arg.clone();
                cx.spawn(async move |_| {
                    let _ = host
                        .tokio
                        .spawn(async move {
                            services::agent::set_permission_mode(&host.agent, &mode_str).await
                        })
                        .await;
                })
                .detach();
            }
            SlashOutcome::Handled
        }
        "effort" => {
            if arg.is_empty() {
                notify_toast(
                    ToastKind::Info,
                    "Usage: /effort <low|medium|high|xhigh|max|ultra>".to_string(),
                    cx,
                );
                return SlashOutcome::Handled;
            }
            if let Some(host) = cx.try_global::<HostRuntime>().cloned() {
                cx.spawn(async move |_| {
                    let _ = host
                        .tokio
                        .spawn(async move { services::effort::set_effort(&host.agent, &arg).await })
                        .await;
                })
                .detach();
            }
            SlashOutcome::Handled
        }
        "goal" => {
            NavController::navigate(NavRoute::Goals, cx);
            SlashOutcome::Handled
        }
        "export" => {
            let sid = cx
                .try_global::<NavHandle>()
                .and_then(|n| n.0.read(cx).active_session_id.clone());
            if let (Some(sid), Some(host)) = (sid, cx.try_global::<HostRuntime>().cloned())
                && let Ok(tid) = ThreadId::parse_str(&sid)
            {
                let h = cx.try_global::<AgentStoreHandle>().cloned();
                cx.spawn(async move |cx| {
                    let res = host
                        .tokio
                        .spawn(async move { services::export::export_session_markdown(tid).await })
                        .await;
                    if let Some(store_h) = h {
                        store_h.0.update(cx, |st, cx| {
                            let msg = match res {
                                Ok(Ok(out)) => {
                                    tr_vars("sidebar.exportOk", &[("path", out.path)], cx)
                                }
                                Ok(Err(e)) => tr_vars("sidebar.exportErr", &[("err", e.msg)], cx),
                                Err(e) => {
                                    tr_vars("sidebar.exportErr", &[("err", e.to_string())], cx)
                                }
                            };
                            st.push_toast(ToastKind::Info, msg, cx);
                        });
                    }
                })
                .detach();
            }
            SlashOutcome::Handled
        }
        "rename" => {
            if !arg.is_empty()
                && let Some(sid) = cx
                    .try_global::<NavHandle>()
                    .and_then(|n| n.0.read(cx).active_session_id.clone())
                && let Ok(tid) = ThreadId::parse_str(&sid)
                && let Some(host) = cx.try_global::<HostRuntime>().cloned()
            {
                let agent = host.agent.clone();
                cx.spawn(async move |cx| {
                    let res = host
                        .tokio
                        .spawn(async move {
                            services::sessions::rename_session(&agent, tid, &arg).await
                        })
                        .await;
                    if let Ok(Ok(())) = res {
                        cx.update(|cx| NavController::trigger_session_refresh(cx));
                    }
                })
                .detach();
            }
            SlashOutcome::Handled
        }
        "usage" | "context" | "status" => {
            ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
            SlashOutcome::Handled
        }
        "model" | "provider" | "prov" => {
            NavController::navigate(NavRoute::Models, cx);
            SlashOutcome::Handled
        }
        "prompt" => {
            NavController::navigate(NavRoute::Prompts, cx);
            SlashOutcome::Handled
        }
        "help" | "?" => {
            ShellActions::toggle_palette(Some(true), cx);
            SlashOutcome::Handled
        }
        _ => SlashOutcome::ForwardToAgent,
    }
}

/// 将 `/plan ` 或 `/goal ` 前置到当前输入最前面（保留已有正文，并替换已有的同类模式前缀）。
pub(crate) fn merge_leading_slash_mode(current: &str, prefix: &str) -> String {
    let mut rest = current.trim_start();
    for tag in ["/plan", "/goal"] {
        if let Some(after) = rest.strip_prefix(tag)
            && (after.is_empty() || after.chars().next().is_some_and(char::is_whitespace))
        {
            rest = after.trim_start();
            break;
        }
    }
    if rest.is_empty() {
        prefix.to_string()
    } else {
        format!("{prefix}{rest}")
    }
}
