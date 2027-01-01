# 缺陷回归登记

本文登记已经修过、用户能看见的缺陷。机器可读事实源是 [regressions.json](regressions.json)。静态检查由 [static/regressions.mjs](static/regressions.mjs) 执行，并接入 `bash tests/run_all.sh static`。

使用清单见 [AGENT_USAGE.md](AGENT_USAGE.md)。两份登记分开：使用清单保证路径齐全，本表保证修过的问题不再漏。不得用场景数量或使用清单项代替本表。

每一条必须对应一个测试文件和用例名。登记的文件或用例不存在时，静态检查失败。

| 编号 | 用户可见缺陷 | 测试文件 | 用例 |
|---|---|---|---|
| `reg.inflight_hot_switch` | 回合进行中切换模型、模型组、思考强度或权限模式会取消在途回合 | `tests/live/desktop_e2e_scenarios/sc_regressions.py` | `inflight_hot_switch` |
| `reg.compact_smaller_window` | 大上下文会话切到更小窗口模型后连续失败，必须人工接管 | `tests/live/desktop_e2e_scenarios/sc_regressions.py` | `compact_after_smaller_window` |
| `reg.plan_idle_unmatched` | 空闲时批准计划后不开始执行，或未命中的计划审批被静默丢弃 | `tests/live/desktop_e2e_scenarios/sc_regressions.py` | `plan_idle_unmatched_isolation` |
| `reg.plan_session_isolation` | 同一工作区两个会话串用计划 | `tests/live/desktop_e2e_scenarios/sc_regressions.py` | `plan_idle_unmatched_isolation` |
| `reg.background_plan_gate` | 切走会话后后台计划审批被当成会话结束而卸载 | `tests/live/desktop_e2e_scenarios/sc_regressions.py` | `plan_idle_unmatched_isolation` |
| `reg.stream_closed_abort` | 回合流没有终态就关闭后，宿主卡在运行中 | `tests/live/desktop_e2e_scenarios/sc_regressions.py` | `turn_stream_closed_abort` |
| `reg.kill_recover_pending` | 工具执行中或审批挂起时强杀进程后，重开把未完成回合当成成功，或挂起交互丢失 | `tests/live/desktop_e2e_scenarios/sc_regressions_env.py` | `kill_recover_pending_interactions` |
| `reg.traces_rotation_ghost` | Traces 在 model-io 分片轮转后看不到早期调用，或列出幽灵会话 | `tests/live/desktop_e2e_scenarios/sc_regressions_env.py` | `traces_model_io_rotation` |
| `reg.plugin_mcp_tool_names` | 插件 MCP 工具名非法时，Anthropic 方言整请求失败 | `tests/live/desktop_e2e_scenarios/sc_regressions_env.py` | `plugin_mcp_anthropic_tool_names` |
| `reg.secret_plaintext_echo` | 带密钥的配置读取后再保存，明文密钥回显 | `tests/live/desktop_e2e_scenarios/sc_regressions_env.py` | `config_workspace_and_git_edges` |
| `reg.invalid_config_silent_default` | 非法配置启动时静默落到默认值，而不是给出明确失败 | `tests/live/desktop_e2e_scenarios/sc_regressions_env.py` | `config_workspace_and_git_edges` |
| `reg.restart_context_in_next_turn` | 跨进程重启后，上一轮上下文没有进入下一轮请求 | `tests/live/desktop_e2e_scenarios/sc_sessions.py` | `cross_process_restart` |
| `reg.git_write_protect` | 完全访问且开启 `.git` 写保护时，`write` 工具仍能写入工作区元数据目录 | `tests/live/desktop_e2e_scenarios/sc_usage_tools.py` | `usage_perm_network_git` |
| `reg.single_429_keeps_group` | 一次临时 429 把当前模型组改写掉 | `crates/gpui/src/ui/fullstack/cases_gates.rs` | `single_429_does_not_rewrite_current_model_group` |
| `reg.incomplete_turn_hint` | 非成功终态没有未完成提示 | `crates/gpui/src/ui/fullstack/cases_stream.rs` | `unsuccessful_terminal_state_shows_incomplete_hint` |
| `reg.subagent_progress_leak` | 子代理进度进入主对话和上下文统计 | `crates/gpui/src/ui/fullstack/cases_replay.rs` | `subagent_progress_stays_out_of_main_conversation_and_context` |
| `reg.plan_approval_send_fail` | 计划审批发送失败后，审批卡消失且没有错误提示 | `crates/gpui/src/ui/fullstack/cases_gates.rs` | `plan_approval_send_failure_restores_card_and_shows_error` |
| `reg.session_stream_crosstalk` | 切换会话时，原会话的流式输出进入当前窗口 | `crates/gpui/src/ui/fullstack/cases_stream.rs` | `switching_session_keeps_original_stream_out_of_current_window` |
| `reg.submit_fail_rollback` | 提交失败后，界面乐观消息不回滚 | `crates/gpui/src/ui/fullstack/cases_input.rs` | `submit_failure_rolls_back_optimistic_message` |
| `reg.replay_live_mismatch` | 落盘回放还原后的可见内容与实时界面不一致 | `crates/gpui/src/ui/fullstack/cases_replay.rs` | `disk_replay_matches_live_visible_content` |
| `reg.reopen_interrupted_turn` | 重开后，未完成回合没有显示为中断 | `crates/gpui/src/ui/fullstack/cases_recover.rs` | `reopen_marks_interrupted_turn_as_aborted` |
| `reg.stream_cut_ui_running` | 断流后界面仍停在运行中，且不能继续下一轮 | `crates/gpui/src/ui/fullstack/cases_recover.rs` | `stream_cut_leaves_running_and_allows_continue` |
| `reg.queue_while_running` | 回合进行中再次发送的消息丢失，首轮成功后没有自动发出 | `crates/gpui/src/ui/fullstack/cases_stream.rs` | `send_while_running_queues_then_auto_sends_after_success` |
