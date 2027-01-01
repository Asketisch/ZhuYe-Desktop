//! 全栈等待夹具：每轮推进 Tokio、测试时钟与界面，超时打印诊断。

use std::time::{Duration, Instant};

use gpui_kit::VisualTestContext;
use zhuye_desktop_host::ScopedSessionEvent;

use super::fake_model::FakeOpenAiModel;
use crate::app::HostRuntime;
use crate::stores::{AgentStoreHandle, Turn};

/// 流式 delta 合批窗口是 8ms；每轮把测试时钟拨过该窗口。
pub const COALESCE_CLOCK_STEP: Duration = Duration::from_millis(9);

/// 单轮推进宿主 Tokio 的真实等待，让 I/O 与事件泵有机会跑完。
const TOKIO_DRIVE_STEP: Duration = Duration::from_millis(5);

/// 默认等待轮次上限（约数秒墙钟，足够本地假模型回合收口）。
pub const DEFAULT_WAIT_ROUNDS: usize = 400;

/// 订阅作用域事件并保留最近若干条，供超时诊断打印。
pub struct ScopedEventLog {
    rx: tokio::sync::broadcast::Receiver<ScopedSessionEvent>,
    recent: Vec<String>,
}

impl ScopedEventLog {
    /// 在带泵启动之后立刻订阅，避免漏掉随后安装/提交产生的事件。
    pub fn subscribe(host: &HostRuntime) -> Self {
        Self {
            rx: host.agent.subscribe_scoped_events(),
            recent: Vec::new(),
        }
    }

    /// 抽出当前已到达的事件，并截断为最近 32 条摘要。
    pub fn drain(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(scoped) => {
                    let sid = scoped.session_id.as_deref().unwrap_or("-");
                    self.recent
                        .push(format!("{sid} {}", event_label(&scoped.event.msg)));
                    if self.recent.len() > 32 {
                        let overflow = self.recent.len() - 32;
                        self.recent.drain(0..overflow);
                    }
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(skipped)) => {
                    self.recent.push(format!("lagged:{skipped}"));
                }
                Err(_) => break,
            }
        }
    }

    pub fn recent(&self) -> &[String] {
        &self.recent
    }
}

fn event_label(msg: &zhuye_protocol::EventMsg) -> String {
    serde_json::to_value(msg)
        .ok()
        .and_then(|v| v.get("type").and_then(|t| t.as_str()).map(str::to_string))
        .unwrap_or_else(|| format!("{msg:?}"))
}

/// 推进一轮：Tokio → 测试时钟（>8ms）→ 刷新界面。
pub fn drive_fullstack_round(vcx: &mut VisualTestContext, events: &mut ScopedEventLog) {
    let host = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    host.block_on(async {
        tokio::time::sleep(TOKIO_DRIVE_STEP).await;
    });
    events.drain();
    vcx.executor().advance_clock(COALESCE_CLOCK_STEP);
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
    events.drain();
}

/// 反复推进直到断言成立；超时打印回合、最近事件和假模型请求。
pub fn wait_until(
    vcx: &mut VisualTestContext,
    events: &mut ScopedEventLog,
    model: Option<&FakeOpenAiModel>,
    mut pred: impl FnMut(&mut VisualTestContext) -> bool,
) {
    wait_until_rounds(vcx, events, model, DEFAULT_WAIT_ROUNDS, &mut pred);
}

/// 同 [`wait_until`]，允许调用方收紧轮次（用于超时诊断自测）。
pub fn wait_until_rounds(
    vcx: &mut VisualTestContext,
    events: &mut ScopedEventLog,
    model: Option<&FakeOpenAiModel>,
    rounds: usize,
    pred: &mut impl FnMut(&mut VisualTestContext) -> bool,
) {
    let started = Instant::now();
    for _ in 0..rounds {
        drive_fullstack_round(vcx, events);
        if pred(vcx) {
            return;
        }
    }
    drive_fullstack_round(vcx, events);
    if pred(vcx) {
        return;
    }
    panic!("{}", timeout_report(vcx, events, model, started));
}

fn timeout_report(
    vcx: &mut VisualTestContext,
    events: &ScopedEventLog,
    model: Option<&FakeOpenAiModel>,
    started: Instant,
) -> String {
    let turns = vcx.read(|cx| {
        cx.try_global::<AgentStoreHandle>()
            .map(|h| h.0.read(cx).state().turns().to_vec())
            .unwrap_or_default()
    });
    let requests = model
        .map(FakeOpenAiModel::recorded_requests)
        .unwrap_or_default();
    format!(
        "全栈等待超时（{} ms）\n回合列表:\n{}\n最近事件:\n{}\n假模型已收请求:\n{}",
        started.elapsed().as_millis(),
        format_turns(&turns),
        if events.recent().is_empty() {
            "(无)".into()
        } else {
            events.recent().join("\n")
        },
        if requests.is_empty() {
            "(无)".into()
        } else {
            requests
                .iter()
                .enumerate()
                .map(|(i, req)| format!("#{i} {} {} {}", req.method, req.path, req.body))
                .collect::<Vec<_>>()
                .join("\n")
        }
    )
}

fn format_turns(turns: &[Turn]) -> String {
    if turns.is_empty() {
        return "(无)".into();
    }
    turns
        .iter()
        .map(|turn| {
            format!(
                "- {} status={:?} items={} complete={:?}",
                turn.id,
                turn.status,
                turn.items.len(),
                turn.complete_status
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}
