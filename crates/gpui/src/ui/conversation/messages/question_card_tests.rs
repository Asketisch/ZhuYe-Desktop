//! 问题选项卡（`ask_user_question`）在消息流中实时展示、页签切换、跳过/超时与历史回放渲染测试。

use gpui_kit::{Modifiers, VisualTestContext, px};
use zhuye_protocol::event_msg::{
    AskUserQuestionEvent, EventMsg, InteractionKind, InteractionOutcome, InteractionResolvedEvent,
    TokenUsage, ToolCallBeginEvent, ToolCallEndEvent, TurnCompleteEvent, TurnStartedEvent,
    TurnStatus,
};
use zhuye_protocol::{
    Answer, AskUserAnswer, ContentBlock, Event, MessageRole, Question, QuestionOption,
    RolloutRecord, ToolOutput, TurnId,
};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::stores::aux_types::QuestionCardStatus;
use crate::stores::replay::turns_from_rollout;
use crate::stores::types::TurnItem;
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn sample_questions() -> Vec<Question> {
    vec![
        Question {
            header: "构建栈".into(),
            question: "选择前端框架?".into(),
            options: vec![
                QuestionOption {
                    label: "React".into(),
                    description: "Web 组件生态".into(),
                    preview: None,
                },
                QuestionOption {
                    label: "GPUI".into(),
                    description: "纯 Rust 原生 GPU".into(),
                    preview: None,
                },
            ],
            multi_select: false,
        },
        Question {
            header: "验证策略".into(),
            question: "需要运行哪类门禁?".into(),
            options: vec![
                QuestionOption {
                    label: "静态+前端".into(),
                    description: "L1 + L2".into(),
                    preview: None,
                },
                QuestionOption {
                    label: "全量".into(),
                    description: "L1 + L2 + L3".into(),
                    preview: None,
                },
            ],
            multi_select: true,
        },
    ]
}

#[gpui_kit::test]
async fn question_card_persists_in_message_list_after_submit_and_supports_tabs(
    cx: &mut gpui_kit::TestAppContext,
) {
    let _shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_chat(cx);
    });
    settle(&mut vcx);

    let store = vcx.read(|cx| cx.global::<AgentStoreHandle>().0.clone());
    let agent = vcx.read(|cx| cx.global::<HostRuntime>().agent.clone());
    let turn_id = TurnId::new();
    let tid_str = turn_id.to_string();
    let questions = sample_questions();
    let args = serde_json::json!({ "questions": questions });

    // 1. 发起 ask_user_question 调用并广播交互请求
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        tid_str.clone(),
                        EventMsg::TurnStarted(TurnStartedEvent {
                            turn_id,
                            user_message_id: None,
                        }),
                    ),
                    Event::new(
                        tid_str.clone(),
                        EventMsg::ToolCallBegin(ToolCallBeginEvent {
                            call_id: "qcall-1".into(),
                            tool_name: "ask_user_question".into(),
                            args: args.clone(),
                            child_id: None,
                        }),
                    ),
                    Event::new(
                        tid_str.clone(),
                        EventMsg::AskUserQuestion(AskUserQuestionEvent::new(
                            "qreq-1",
                            questions.clone(),
                        )),
                    ),
                ],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    // 主消息流内呈现历史卡占位，底部呈现可点击作答卡
    assert!(
        vcx.debug_bounds("q-hist-card-qcall-1").is_some(),
        "消息流内应渲染问题选项卡卡片"
    );
    let opt_0_1 = vcx.debug_bounds("q-opt-0-1").expect("第1题第2选项");
    vcx.simulate_click(opt_0_1.center(), Modifiers::default());
    settle(&mut vcx);

    // 单选自动切换至第 2 题页签后选择第 1 个选项并提交
    let opt_1_0 = vcx.debug_bounds("q-opt-1-0").expect("第2题第1选项");
    vcx.simulate_click(opt_1_0.center(), Modifiers::default());
    settle(&mut vcx);
    let submit = vcx.debug_bounds("q-submit").expect("提交按钮");
    vcx.simulate_click(submit.center(), Modifiers::default());
    settle(&mut vcx);

    // 2. 服务端收口 InteractionResolved + ToolCallEnd 后，底部接管收起但历史卡片持久保留
    let final_answers = AskUserAnswer {
        answers: vec![
            Answer {
                selected: vec![1],
                custom: None,
            },
            Answer {
                selected: vec![0],
                custom: Some("附带 lint".into()),
            },
        ],
    };
    vcx.update(|_, cx| {
        store.update(cx, |s, cx| {
            s.ingest_foreground_batch(
                &[
                    Event::new(
                        tid_str.clone(),
                        EventMsg::InteractionResolved(InteractionResolvedEvent {
                            request_id: "qreq-1".into(),
                            kind: InteractionKind::Question,
                            outcome: InteractionOutcome::Answered,
                        }),
                    ),
                    Event::new(
                        tid_str.clone(),
                        EventMsg::ToolCallEnd(ToolCallEndEvent {
                            call_id: "qcall-1".into(),
                            output: ToolOutput {
                                content: vec![ContentBlock::text(
                                    serde_json::to_string(&final_answers).unwrap(),
                                )],
                                is_error: false,
                                metadata: serde_json::json!({ "answer_json": final_answers }),
                                elapsed_ms: 420,
                            },
                            is_error: false,
                            elapsed_ms: 420,
                            child_id: None,
                            args: Some(args.clone()),
                            tool_name: None,
                        }),
                    ),
                    Event::new(
                        tid_str.clone(),
                        EventMsg::TurnComplete(TurnCompleteEvent {
                            turn_id,
                            usage: TokenUsage::default(),
                            status: TurnStatus::Success,
                            has_pending_continuation: false,
                        }),
                    ),
                ],
                false,
                &agent,
                cx,
            );
        });
    });
    settle(&mut vcx);

    assert!(
        vcx.debug_bounds("q-submit").is_none(),
        "提交后底部接管卡应消失"
    );
    assert!(
        vcx.debug_bounds("q-hist-card-qcall-1").is_some(),
        "完成后主消息流仍须保留只读问题选项卡"
    );
    let hist_tab_1 = vcx
        .debug_bounds("q-hist-tab-qcall-1-1")
        .expect("历史卡内第 2 题页签");
    vcx.simulate_click(hist_tab_1.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("q-hist-opt-qcall-1-1-0").is_some(),
        "切换历史卡页签后应显示第 2 题选项"
    );

    // 3. 验证状态已定型且能经 rollout 历史重放渲染
    vcx.read(|cx| {
        let turn = store.read(cx).state().turns().last().unwrap();
        assert!(matches!(
            &turn.items[0],
            TurnItem::QuestionCard {
                status: QuestionCardStatus::Answered,
                answers: Some(a),
                ..
            } if a.answers[0].selected == vec![1]
        ));
    });

    let rollout_records = vec![
        RolloutRecord::Message {
            turn_id,
            role: MessageRole::Assistant,
            content: serde_json::json!([
                { "type": "tool_use", "id": "qcall-hist", "name": "ask_user_question", "args": args }
            ]),
        },
        RolloutRecord::Message {
            turn_id,
            role: MessageRole::Assistant,
            content: serde_json::json!([
                {
                    "type": "tool_result",
                    "call_id": "qcall-hist",
                    "output": {
                        "content": [{ "type": "text", "text": "tool 'ask_user_question' timed out after 30s" }],
                        "is_error": true,
                        "metadata": {},
                        "elapsed_ms": 30000
                    }
                }
            ]),
        },
    ];
    let (replayed_turns, _) = turns_from_rollout(&rollout_records);
    assert!(matches!(
        &replayed_turns[0].items[0],
        TurnItem::QuestionCard {
            status: QuestionCardStatus::TimedOut,
            ..
        }
    ));
}
