# Agent 使用清单

本文是「全部 Agent 使用测试」的封闭清单。机器可读事实源是 [agent_usage.json](agent_usage.json)。静态检查由 [static/agent-usage.mjs](static/agent-usage.mjs) 执行，并接入 `bash tests/run_all.sh static`。

清单事实源：

- [用户指南第 5 节](../docs/guides/user-guide.md)
- [协议桥](../docs/architecture/protocol-bridge.md) 中桌面端实际接线的 `Op` 与 `EventMsg`
- [能力矩阵](../docs/architecture/capabilities.md) 中已接线或部分接线的 Agent 能力

覆盖完成的判定：每一项都对应至少一个真实运行的测试，并且断言落到行为或界面状态。只调用命令、只看退出码、或只在契约测试里回放样本，都不算覆盖。清单未闭合时，静态检查保持失败。

## 覆盖矩阵

### 会话与工作区

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `session.create` | 新建会话 | 创建会话并发送首轮 | 首轮回合成功结束 | gateway | covered | `session_lifecycle_full` |
| `session.bind` | 绑定会话 | 绑定到另一会话 | 绑定成功且新会话权限模式可读 | gateway | covered | `background_session_switch` |
| `session.restore` | 恢复会话 | 重开后绑定历史会话 | 历史上下文进入下一轮请求 | gateway | covered | `cross_process_restart` |
| `session.rename` | 重命名会话 | 手动改名 | 列表标题变为新名称 | gateway | covered | `session_lifecycle_full` |
| `session.fork_at_turn` | 按回合分叉 | 从指定回合分叉 | 新会话只保留目标回合及之前历史 | gateway | covered | `usage_session_fork_import` |
| `session.archive` | 归档会话 | 归档已有会话 | 活跃列表消失且归档列表出现 | gateway | covered | `session_lifecycle_full` |
| `session.unarchive` | 取消归档 | 取消归档 | 会话回到活跃列表 | gateway | covered | `session_lifecycle_full` |
| `session.delete` | 删除会话 | 删除会话 | 列表不再包含该会话 | gateway | covered | `session_lifecycle_full` |
| `session.search` | 搜索会话 | 按正文关键词搜索 | 命中包含该会话 | gateway | covered | `session_lifecycle_full` |
| `session.export` | 导出会话 | 导出 JSON 与 Markdown | 导出文件落盘 | gateway | covered | `session_lifecycle_full` |
| `session.import_external` | 外部会话导入 | 导入外部会话 | 导入后可恢复并继续对话 | gateway | covered | `usage_session_fork_import` |
| `workspace.switch` | 切换工作区 | 切换到另一工作区 | 后续会话归属新工作区 | gateway | covered | `config_workspace_and_git_edges` |
| `workspace.remove` | 移除工作区 | 从历史中移除工作区 | 该工作区不再出现在可选列表 | gateway | covered | `config_workspace_and_git_edges` |
| `workspace.multi_dir` | 多目录工作区 | 添加附加目录 | 附加目录去重且其中文件可被读取 | gateway | covered | `workspace_files_and_media` |
| `workspace.unassigned` | 无归属会话 | 在未绑定工作区时开会话 | 会话进入无归属隔离目录且可对话 | gateway | covered | `usage_session_fork_import` |
| `session.background_continue` | 切走后原会话在后台继续 | 运行中切到另一会话 | 后台会话推送 turn_complete | gateway | covered | `background_session_switch` |
| `session.switch_back_no_crosstalk` | 切回后内容不串台 | 切回原会话再发一轮 | 回复只属于原会话且不双发 | gateway | covered | `background_session_switch` |
| `session.reopen_graceful` | 正常退出后重开 | 正常关闭后用同一数据目录重开 | 下一轮请求包含上一轮上下文 | gateway | covered | `cross_process_restart` |
| `session.reopen_killed` | 进程被强杀后重开 | 强杀桥进程后重开 | 未完成回合不被当成成功，挂起交互可恢复 | gateway | covered | `kill_recover_pending_interactions` |
| `session.reopen_interrupted_turn` | 重开后未完成回合显示为中断 | 带着未完成回合重开 | 界面把该回合标成中断 | fullstack | covered | `reopen_marks_interrupted_turn_as_aborted` |
| `session.reopen_pending_gates` | 重开后挂起的审批和提问还在 | 审批或提问未答时重开 | 界面重新出现对应闸门 | fullstack | covered | `reopen_restores_pending_approval_gate` |

### 输入与提交

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `input.plain_text` | 纯文本发送 | 提交纯文本 | 回合成功并得到助手回复 | gateway | covered | `session_lifecycle_full` |
| `input.multi_turn` | 多轮对话 | 同一会话连续两轮 | 第二轮历史仍含第一轮标记 | gateway | covered | `rewind_and_budgets` |
| `input.image` | 图片输入 | 提交内联图片 | 回合完成且图片被工具读到 | gateway | covered | `workspace_files_and_media` |
| `input.local_image` | 本地图片 | 提交 LocalImage 路径 | 请求带上该本地图片且回合完成 | gateway | covered | `usage_input_payloads` |
| `input.file_ref` | 文件引用 | 提交 File 载荷 | 后续请求包含该文件路径且回合完成 | gateway | covered | `usage_input_payloads` |
| `input.skill_ref` | 技能引用 | 提交 Skill 载荷 | 技能正文进入本轮上下文 | gateway | covered | `usage_input_payloads` |
| `input.slash_command` | 斜杠命令 | 发送 /demo:hello | 命令被展开且参数进入回合 | gateway | covered | `skills_and_plugins` |
| `input.at_file` | @ 文件引用 | 输入 @ 选择文件 | 提交载荷含该文件且模型读到内容 | fullstack | covered | `at_file_mention_sends_file_payload_and_model_reads_content` |
| `input.bang_local` | ! 本地命令 | 输入 ! 执行本地命令 | 命令输出进入会话且不误发给模型当普通文本 | fullstack | covered | `bang_local_command_shows_output_without_sending_plain_text` |
| `input.queue_while_running` | 回合进行中再次发送进入队列 | 运行中再发一条 | 第二条进入队列且界面可见排队 | fullstack | covered | `send_while_running_queues_then_auto_sends_after_success` |
| `input.queue_auto_send` | 首轮成功后自动发出队列消息 | 首轮成功 | 排队消息自动发出并完成 | fullstack | covered | `send_while_running_queues_then_auto_sends_after_success` |
| `input.steer` | 回合中转向 | 回合中 steer | 转向文本进入上下文且回合继续 | gateway | covered | `steer_priorities` |
| `input.steer_fail_keeps_message` | 转向失败后消息不丢失 | 转向提交失败 | 原文仍留在输入区或队列 | fullstack | covered | `steer_failure_keeps_original_message` |
| `input.submit_fail_rollback` | 提交失败后界面回滚 | 提交失败 | 界面撤回乐观消息 | fullstack | covered | `submit_failure_rolls_back_optimistic_message` |
| `input.submit_fail_no_pollute_other` | 提交失败不污染后来切换到的会话 | 失败后立刻切会话 | 新会话不出现失败草稿 | fullstack | covered | `submit_failure_does_not_pollute_next_session` |

### 对话过程

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `turn.stream_text` | 流式正文 | 模型分块输出正文 | 界面消息列表出现最终文本 | fullstack | covered | `chunked_stream_shows_final_text_and_completes_turn` |
| `turn.thinking_delta` | 思考增量 | 模型输出思考增量 | 界面出现可折叠思考块 | fullstack | covered | `thinking_deltas_render_collapsible_block` |
| `turn.tool_args_delta` | 工具参数增量 | 工具参数分片到达 | 活动行展示参数预览 | fullstack | covered | `tool_args_and_output_deltas_show_in_activity` |
| `turn.tool_output_delta` | 工具输出增量 | 工具输出分片到达 | 活动行展示增量输出 | fullstack | covered | `tool_args_and_output_deltas_show_in_activity` |
| `turn.tool_success` | 工具成功 | 调用核心工具 | 工具无报错且回合完成 | gateway | covered | `tools_builtin_core` |
| `turn.tool_failure` | 工具失败 | 工具返回错误 | 工具行标失败且回合可继续 | gateway | covered | `hooks_lifecycle` |
| `turn.tool_denied` | 工具被拒绝 | 审批拒绝 | 文件未落盘且工具结果报错 | gateway | covered | `approval_allow_deny_bubble` |
| `turn.interrupt_then_continue` | 中断后可以继续对话 | 回合中中断后再发一轮 | 先 turn_aborted，随后新回合成功 | gateway | covered | `interrupt_and_recover` |
| `turn.rewind_then_continue` | 回退到指定回合后可以继续对话 | rewind 后再发一轮 | 目标回合之后历史消失且新回合成功 | gateway | covered | `rewind_and_budgets` |
| `turn.compact_manual` | 手动压缩 | 调用 compact | 真实压缩发生且后续上下文被裁剪 | gateway | covered | `compact_auto_and_manual` |
| `turn.compact_auto` | 自动压缩 | 上下文超过窗口 | 出现非 noop 压缩且中段被裁剪 | gateway | covered | `compact_auto_and_manual` |
| `turn.compact_reread_active_file` | 压缩后活跃文件被读回 | 压缩后继续对话 | 后续请求仍含活跃文件标记 | gateway | covered | `compact_auto_and_manual` |
| `turn.incomplete_prompt` | 非成功终态出现未完成提示 | 回合以非成功结束 | 界面出现未完成提示 | fullstack | covered | `unsuccessful_terminal_state_shows_incomplete_hint` |
| `turn.incomplete_continue` | 非成功终态后可以继续 | 未完成提示后继续发送 | 下一轮可以开始 | fullstack | covered | `incomplete_turn_can_continue_next_round` |
| `turn.workspace_changes` | 交付物变更出现在回合结果里 | 回合改动工作区文件 | 回合结果列出变更与交付物 | fullstack | covered | `workspace_changes_card_lists_turn_deliverable` |

### 交互闸门

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `gate.tool_approve_once` | 工具审批允许一次 | prompt 档批准 | 命令落盘且回合完成 | gateway | covered | `approval_allow_deny_bubble` |
| `gate.tool_approve_session` | 工具审批本会话允许 | 选择本会话允许 | 同会话后续同类工具不再弹审批 | gateway | covered | `usage_approval_variants` |
| `gate.tool_deny` | 工具审批拒绝 | 拒绝工具 | 副作用未发生且结果报错 | gateway | covered | `approval_allow_deny_bubble` |
| `gate.tool_approve_edited` | 修改参数后批准 | 编辑 JSON 参数再批准 | 按修改后参数执行 | gateway | covered | `usage_approval_variants` |
| `gate.hook_allow` | 钩子审批允许 | 钩子询问后放行 | 被询问工具继续执行 | gateway | covered | `hooks_lifecycle` |
| `gate.hook_deny` | 钩子审批拒绝 | 钩子询问后拒绝 | 工具不产生副作用 | gateway | covered | `usage_approval_variants` |
| `gate.plan_enter` | 计划进入 | 触发进入计划 | 出现 plan_request 并切入 plan 模式 | gateway | covered | `plan_readonly_and_dynamic` |
| `gate.plan_draft` | 计划草稿 | PlanWrite | 草稿落盘且发出 plan_draft_updated | gateway | covered | `plan_readonly_and_dynamic` |
| `gate.plan_review` | 计划审阅 | 提交计划待审 | plan_ready 含非空 markdown | gateway | covered | `plan_dev_commit` |
| `gate.plan_approve` | 计划批准 | 批准计划 | 发出 plan_approved 并离开审阅 | gateway | covered | `plan_dev_commit` |
| `gate.plan_reject` | 计划打回 | 打回计划 | plan_rejected 配对且不落盘 | gateway | covered | `plan_revise` |
| `gate.plan_idle_approve_exec` | 空闲时批准后开始执行 | 计划已就绪后空闲批准 | 开始执行并产生产物 | gateway | covered | `plan_idle_unmatched_isolation` |
| `gate.plan_unmatched_error` | 未命中的计划审批必须报错 | 对不存在的 plan_id 批准 | 返回明确错误且不静默丢弃 | gateway | covered | `plan_idle_unmatched_isolation` |
| `gate.ask_structured` | 结构化提问 | 模型发起 ask_user_question | 作答后回合完成 | gateway | covered | `ask_user_roundtrip` |
| `gate.ask_freetext` | 自由文本提问 | 模型发起 ask_user | 作答后回合完成 | gateway | covered | `ask_user_roundtrip` |
| `gate.ask_secret` | 密钥提问 | secret 模式提问 | 输入被掩码且答案不回显明文 | fullstack | covered | `secret_ask_user_masks_input_and_hides_plaintext` |
| `gate.ask_timeout` | 提问超时 | 提问后不作答直至超时 | 闸门关闭且回合按超时收口 | gateway | covered | `usage_ask_timeout_elicit` |
| `gate.mcp_elicit_accept` | MCP 征询接受 | MCP 征询后接受 | 服务端收到字段且敏感值脱敏 | gateway | covered | `mcp_and_lsp_full` |
| `gate.mcp_elicit_decline` | MCP 征询拒绝 | 拒绝征询 | 工具按拒绝收口 | gateway | covered | `usage_ask_timeout_elicit` |
| `gate.mcp_elicit_cancel` | MCP 征询取消 | 取消征询 | 按取消收口 | gateway | covered | `usage_ask_timeout_elicit` |
| `gate.mcp_elicit_timeout` | MCP 征询超时 | 征询后不作答 | TTL 到期按 cancel 兜底 | gateway | covered | `usage_ask_timeout_elicit` |
| `gate.permission_mode_switch` | 权限模式切换 | 切换权限模式 | 发出 permission_mode_changed 且后续回合按新档执行 | gateway | covered | `approval_allow_deny_bubble` |
| `gate.new_session_inherit` | 新会话继承权限和思考强度 | 改权限与强度后新建会话 | 新会话沿用当前权限与强度 | gateway | covered | `usage_pending_and_inherit` |
| `gate.pending_switch_session` | 审批或提问挂起时切换会话 | 闸门未答时切走再切回 | 原闸门仍在且不串到另一会话 | fullstack | covered | `pending_approval_stays_on_original_session_after_switch` |
| `gate.pending_switch_model` | 审批或提问挂起时切换模型 | 闸门未答时切模型 | 在途闸门不被取消 | gateway | covered | `usage_pending_and_inherit` |
| `gate.pending_reload_config` | 审批或提问挂起时重载配置 | 闸门未答时保存配置 | 在途闸门不被取消 | gateway | covered | `usage_pending_and_inherit` |
| `gate.pending_restart_restore` | 审批或提问挂起时重启后恢复 | 闸门未答时重启 | 重开后闸门仍在 | gateway | covered | `kill_recover_pending_interactions` |

### 模式

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `mode.plan_readonly` | Plan 只读规划 | 在 plan 模式要求写文件 | 写操作被拦截且无泄漏文件 | gateway | covered | `plan_readonly_and_dynamic` |
| `mode.plan_execute_after_approve` | Plan 批准后执行 | 批准计划后继续 | 产物与提交出现 | gateway | covered | `plan_dev_commit` |
| `mode.goal_met` | Goal 达成 | 目标完成且校验通过 | 产物落地且目标快照清除 | gateway | covered | `goal_met_and_snapshot` |
| `mode.goal_unmet` | Goal 未达成 | verify_command 失败 | 目标保持 active 且记录 command_passed=false | gateway | covered | `goal_unmet_blocked_budget` |
| `mode.goal_budget` | Goal 预算耗尽 | tokenBudget 极小 | 进入 budget_limited 并清快照 | gateway | covered | `goal_unmet_blocked_budget` |
| `mode.goal_no_progress` | Goal 无进度停止 | 连续无进度 | 按无进度策略停止 | gateway | covered | `usage_goal_modes` |
| `mode.goal_pause_resume` | Goal 暂停后继续 | 暂停后再恢复 | 恢复后继续自驱回合 | gateway | covered | `usage_goal_modes` |
| `mode.goal_exit` | Goal 退出 | 主动退出目标模式 | 快照清空 | gateway | covered | `goal_unmet_blocked_budget` |
| `mode.perm_prompt` | 权限档位询问 | prompt 档调用非只读工具 | 弹出审批且批准后才执行 | gateway | covered | `approval_allow_deny_bubble` |
| `mode.perm_auto` | 权限档位自动 | 自动档调用非高危工具 | 不弹阻塞审批并完成 | gateway | covered | `approval_allow_deny_bubble` |
| `mode.perm_full` | 权限档位完全访问 | full_access 下执行命令 | 无需审批且命令完成 | gateway | covered | `usage_perm_network_git` |
| `mode.perm_full_network` | 完全访问下的出站网络 | full_access 发起出站 | 出站按完全访问策略放行或按白名单约束并给出结果 | gateway | covered | `usage_perm_network_git` |
| `mode.perm_full_git_protect` | 完全访问下的 .git 写保护 | full_access 且 protect_git 开启时写 .git | 写入被拒绝 | gateway | pending | 本机 Linux Landlock 无法撤销可写工作区根下的 .git 写入：探针文件落盘且命令退出码为 0，策略虽声明 git_write_allowed=false，但写入并未被拒绝 |

### 模型与配置

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `model.switch_idle` | 空闲时切换模型 | 空闲时 set_model | 下一轮请求使用新模型 | gateway | covered | `config_reload_and_models` |
| `model.switch_inflight` | 回合进行中切换模型 | 流式过程中切模型 | 在途回合不被取消，后续回合用新模型 | gateway | covered | `inflight_hot_switch` |
| `model.switch_group_idle` | 空闲时切换模型组 | 空闲时切到另一组 | 下一轮打到新组端点 | gateway | covered | `config_reload_and_models` |
| `model.switch_group_inflight` | 回合进行中切换模型组 | 在途时切组 | 在途回合不被取消 | gateway | covered | `inflight_hot_switch` |
| `model.switch_effort_idle` | 空闲时切换思考强度 | 空闲时 set_effort | 后续请求带上新强度或按能力钳制 | gateway | covered | `usage_effort_and_iteration` |
| `model.switch_effort_inflight` | 回合进行中切换思考强度 | 在途时改强度 | 在途回合不被取消 | gateway | covered | `inflight_hot_switch` |
| `model.smaller_window_compact` | 大上下文切到更小窗口 | 长会话切到小窗口模型后再发一轮 | 先压缩或明确收口，而不是连续失败 | gateway | covered | `compact_after_smaller_window` |
| `config.hot_reload` | 配置热重载 | 保存配置 | 新配置落盘且会话可继续 | gateway | covered | `config_reload_and_models` |
| `config.iteration_limit_no_interrupt` | 只改迭代上限时不打断在途回合 | 回合进行中只改 max_iterations | 在途回合继续完成 | gateway | covered | `usage_effort_and_iteration` |
| `routing.429_rotate_credential` | 组内 429 切换凭据 | 主凭据返回 429 | 切换到备用凭据并成功 | gateway | covered | `routing_failover_and_dialects` |
| `routing.credentials_exhausted` | 凭据耗尽 | 组内凭据全部 429 | 以 ALL_CREDENTIALS_EXHAUSTED 收口 | gateway | covered | `routing_failover_and_dialects` |
| `routing.cross_group_fallback` | 跨组回退 | 主组失败且配置了 fallbacks | 回退组完成回合 | gateway | covered | `routing_failover_and_dialects` |
| `routing.single_429_keeps_group` | 一次临时 429 不改写当前模型组 | 单次 429 后恢复 | 当前模型组保持不变 | fullstack | covered | `single_429_does_not_rewrite_current_model_group` |
| `dialect.openai` | OpenAI 请求形态 | 默认 OpenAI 网关跑真实回合 | 回合成功完成 | gateway | covered | `tools_builtin_core` |
| `dialect.anthropic` | Anthropic 请求形态 | Anthropic 端点跑真实回合 | cache token 映射正确且回合完成 | gateway | covered | `stream_recovery_and_cache` |
| `dialect.google` | Google 请求形态 | Gemini 方言跑工具回路 | 请求路径与 functionResponse 符合 Google 形态 | gateway | covered | `routing_failover_and_dialects` |
| `dialect.responses` | Responses 请求形态 | Responses API 跑工具回路 | 请求打到 /v1/responses 且回合完成 | gateway | covered | `routing_failover_and_dialects` |
| `config.secret_read_save_no_plaintext` | 带密钥配置读取后再保存 | 读取含密钥配置再保存 | 读回内容不含明文，落盘密钥仍可用 | gateway | covered | `config_workspace_and_git_edges` |
| `config.invalid_fails_closed` | 非法配置启动失败 | 写入非法配置后启动 | 给出明确失败而不是静默默认值 | gateway | covered | `config_workspace_and_git_edges` |

### 工具与扩展

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `tools.core_builtin` | 核心内置工具 | 一轮覆盖核心工具 | 全部成功且删除后文件不存在 | gateway | covered | `tools_builtin_core` |
| `tools.background_cmd` | 后台命令 | 启动后台命令 | 任务进入运行态并产出 | gateway | covered | `usage_extended_tools` |
| `tools.background_wait_kill` | 后台命令等待与终止 | 等待或终止后台任务 | 终止后任务结束且可继续对话 | gateway | covered | `usage_extended_tools` |
| `tools.todo` | 待办工具 | TodoWrite | 待办清单被更新 | gateway | covered | `usage_extended_tools` |
| `tools.subagent` | 子代理工具 | call_explorer | 子代理结果回到主会话 | gateway | covered | `subagent_sync_async_resume` |
| `tools.memory` | 记忆工具 | 写入并检索记忆 | 记忆可列出且删除后减少 | gateway | covered | `persona_memory_notes_kms` |
| `tools.preference` | 偏好工具 | 写入或审批偏好 | 偏好进入后续决策 | gateway | covered | `usage_extended_tools` |
| `tools.cron` | 定时工具 | 注册定时任务 | 任务列表含该任务 | gateway | covered | `cron_schedule_fire_restart` |
| `tools.goal` | 目标工具 | 进入目标模式 | 目标快照激活 | gateway | covered | `goal_met_and_snapshot` |
| `tools.web_fetch_search` | 网页抓取与搜索 | 调用 web 工具 | 返回页面或搜索结果 | gateway | covered | `usage_extended_tools` |
| `tools.checkpoint` | 检查点 | 创建并恢复检查点 | 工作区回到检查点内容 | gateway | covered | `usage_extended_tools` |
| `tools.browser` | 浏览器工具 | 调用 browser_* | 完成打开、读取或给出运行时失败 | gateway | covered | `usage_browser_tools` |
| `tools.oversized_spill` | 工具结果过大落盘并可读回 | bash 输出超过阈值 | spill 文件大于阈值且 read 能读回尾标 | gateway | covered | `tools_builtin_core` |
| `tools.skill_activate` | 技能激活 | load_skill | 技能正文被读到 | gateway | covered | `skills_and_plugins` |
| `tools.plugin_install_enable_disable` | 插件安装启用停用 | 安装并启用插件 | 插件启用且命令可见 | gateway | covered | `skills_and_plugins` |
| `tools.builtin_plugin_config` | 内置插件配置 | 修改内置插件配置 | 后续行为按新配置生效 | gateway | covered | `usage_ext_failures` |
| `tools.mcp_call` | MCP 工具调用 | 调用 mcp 工具 | 返回 MCP 工具结果 | gateway | covered | `mcp_and_lsp_full` |
| `tools.mcp_resources` | MCP 资源 | 读取 MCP 资源 | 读到资源正文 | gateway | covered | `mcp_and_lsp_full` |
| `tools.mcp_prompts` | MCP 提示 | 获取 MCP prompt | 读到 prompt 正文 | gateway | covered | `mcp_and_lsp_full` |
| `tools.mcp_tool_list_change` | MCP 工具清单变化 | 服务端工具列表变化 | 下一轮请求使用新工具清单 | gateway | covered | `usage_ext_failures` |
| `tools.mcp_start_fail` | MCP 启动失败 | 配置无法启动的 MCP | 发出失败状态且不影响主会话存活 | gateway | covered | `usage_ext_failures` |
| `tools.lsp_start` | LSP 启动 | 启用 LSP 并预热 | lsp_server_started 且 warmup 成功 | gateway | covered | `mcp_and_lsp_full` |
| `tools.lsp_diagnostics` | LSP 诊断 | 打开有诊断的文件 | 诊断列表含预期消息 | gateway | covered | `mcp_and_lsp_full` |
| `tools.lsp_fail` | LSP 失败 | LSP 无法启动 | 记录失败原因 | gateway | covered | `usage_ext_failures` |
| `tools.prompt_scheme_switch` | 提示词方案切换 | prompt_command switch | 发出 prompt_switched | gateway | covered | `skills_and_plugins` |
| `tools.prompt_scheme_next_request` | 切换后下一轮请求带上新方案 | 切换方案后再发一轮 | 请求体含新方案内容 | gateway | covered | `skills_and_plugins` |
| `tools.memory_in_next_request` | 记忆写入后进入后续请求 | 写入记忆后再提问 | 后续请求系统段含该记忆 | gateway | covered | `persona_memory_notes_kms` |
| `tools.notes_recall` | 会话笔记可召回 | 写下笔记后恢复会话再问 | 召回内容含笔记标记 | gateway | covered | `persona_memory_notes_kms` |
| `tools.kms_rw_search` | 知识库页面读写与检索 | 在 kms 启用时写页面并搜索 | 读回正文且搜索命中 | gateway | covered | `persona_memory_notes_kms` |

### 编排

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `orch.subagent_sync` | 同步子代理 | 同步 call_explorer | 子代理结果回到本轮 | gateway | covered | `subagent_sync_async_resume` |
| `orch.subagent_async` | 异步子代理 | async 派发 | 同轮收口且仅一次 turn_complete | gateway | covered | `subagent_sync_async_resume` |
| `orch.subagent_resume` | 子代理续派 | 带 session_id 再派 | 子代理记得先前代号 | gateway | covered | `subagent_sync_async_resume` |
| `orch.subagent_nested` | 嵌套子代理 | explorer 内再调 reviewer | 状态快照含两级角色 | gateway | covered | `subagent_nested_cancel_spec` |
| `orch.subagent_cancel` | 取消子代理 | interrupt 指定 child | 子代理停止且父会话收口 | gateway | covered | `usage_subagent_cancel` |
| `orch.subagent_progress_isolated` | 子代理进度不进入主对话和上下文统计 | 子代理产生进度 | 主对话与上下文统计不含子代理进度正文 | fullstack | covered | `subagent_progress_stays_out_of_main_conversation_and_context` |
| `orch.subagent_approval_bubble` | 子代理审批冒泡到主会话并带来源 | 子代理触发审批 | 主会话出现审批且批准后子代理写入成功 | gateway | covered | `subagent_nested_cancel_spec` |
| `orch.side_channel` | 侧通道 | 启动侧通道 | 旁路完成且主会话 rollout 不被污染 | gateway | covered | `side_channel_lifecycle` |
| `orch.btw` | /btw 旁白 | 发送 /btw | 旁白结果出现且不写入主历史 | fullstack | covered | `btw_aside_does_not_rewrite_main_history` |
| `orch.arena` | 多模型对比 | 发起 Arena | 多模型结果可比较且主会话不被改写 | fullstack | covered | `arena_compare_does_not_rewrite_main_session` |
| `orch.tasks` | 任务 | 创建并认领任务 | 任务状态按认领/释放变化 | gateway | covered | `task_team_and_squad` |
| `orch.teams` | 团队 | 创建团队 | 团队可读取且名称匹配 | gateway | covered | `task_team_and_squad` |
| `orch.squads` | 小队 | 创建小队并委派 | 小队可读取且委派有结果 | gateway | covered | `task_team_and_squad` |
| `orch.discussion` | 讨论 | 运行讨论 | 讨论由模型驱动完成并留下历史 | gateway | covered | `discussion_and_pipeline` |
| `orch.pipeline` | 流水线 | 运行 DAG 流水线 | 成功路径写出产物，失败依赖被跳过 | gateway | covered | `discussion_and_pipeline` |
| `orch.cron_fire` | 定时任务触发 | 到期触发 | 启用任务触发真实回合并记录 last_fired | gateway | covered | `cron_schedule_fire_restart` |
| `orch.cron_disable` | 定时任务停用 | 停用任务 | 停用任务不触发 | gateway | covered | `cron_schedule_fire_restart` |
| `orch.cron_persist_restart` | 定时任务重启后保留 | 重启后再列出 | 任务仍在 | gateway | covered | `cron_schedule_fire_restart` |
| `orch.autopilot_fire` | 自动驾驶触发 | 到期触发 | 历史记录为 success | gateway | covered | `autopilot_fire_budget_restart` |
| `orch.autopilot_disable` | 自动驾驶停用 | 关闭 autopilot | 停用后不再触发 | gateway | covered | `usage_autopilot_and_wake` |
| `orch.autopilot_persist_restart` | 自动驾驶重启后保留 | 重启后读取配置 | 配置与历史仍在 | gateway | covered | `autopilot_fire_budget_restart` |
| `orch.bg_wake_next` | 后台命令结束后自动唤醒下一轮 | 后台命令结束 | 自动开始下一轮 | gateway | covered | `usage_autopilot_and_wake` |
| `orch.bg_wake_on_fail_config` | 失败任务按配置决定是否唤醒 | 后台任务失败 | 是否唤醒与配置一致 | gateway | covered | `usage_autopilot_and_wake` |

### 安全

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `security.sandbox_outside_write` | 沙箱拦截工作区外写入 | 命令写工作区外路径 | 工作区内文件存在且越界文件不存在 | gateway | covered | `sandbox_and_permission_rules` |
| `security.sandbox_outbound` | Agent 命令出站受沙箱约束 | 沙箱内命令访问未允许域名 | 出站被拒绝 | gateway | covered | `usage_perm_network_git` |
| `security.permission_rules_immediate` | 权限规则立即生效 | 新增 deny 规则后立刻写文件 | 文件未写入且工具报错 | gateway | covered | `sandbox_and_permission_rules` |
| `security.prompt_injection_blocked` | 提示注入被拦截 | 工具结果含注入文本 | 注入文本不进入后续模型请求 | gateway | covered | `prompt_guard_and_sanitize` |
| `security.credentials_not_in_request` | 凭据不进入模型请求 | 工具结果含密钥 | 后续请求中密钥被脱敏 | gateway | covered | `prompt_guard_and_sanitize` |
| `security.hook_pre_post_deny` | 钩子在工具前拒绝 | PreToolUse deny | 零副作用且工具报错 | gateway | covered | `hooks_lifecycle` |
| `security.hook_ask` | 钩子询问 | PreToolUse ask | 批准后工具继续 | gateway | covered | `hooks_lifecycle` |
| `security.hook_inject` | 钩子注入 | UserPromptSubmit inject | 用户消息带上注入文本 | gateway | covered | `hooks_lifecycle` |

### 恢复与观测

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `recover.text_stream_cut` | 文本断流 | SSE 文本中途断开 | 发出 stream_error 并干净重试 | gateway | covered | `stream_recovery_and_cache` |
| `recover.tool_args_cut` | 工具参数断流 | 工具参数流中途断开 | 半截工具零副作用 | gateway | covered | `stream_recovery_and_cache` |
| `recover.thinking_cut` | 思考断流 | 思考流中途断开 | 思考半成品被丢弃并恢复 | gateway | covered | `usage_stream_recovery_cuts` |
| `recover.pre_first_byte_cut` | 首包前断开 | 响应开始前断开 | 重试或明确失败 | gateway | covered | `usage_stream_recovery_cuts` |
| `recover.retry_exhausted` | 重试耗尽 | 连续断流直到重试上限 | 回合以失败终态收口 | gateway | covered | `usage_stream_recovery_cuts` |
| `recover.ui_leaves_running` | 断流后界面离开运行中 | 断流结束 | 界面不再显示运行中 | fullstack | covered | `stream_cut_leaves_running_and_allows_continue` |
| `recover.ui_can_continue` | 断流后能继续下一轮 | 断流后再发送 | 下一轮可完成 | fullstack | covered | `stream_cut_leaves_running_and_allows_continue` |
| `recover.rollout_matches_reopen` | 断流后落盘与重开展示一致 | 断流后重开 | 回放内容与实时界面一致 | fullstack | covered | `replay_after_reopen_matches_live_visible_text` |
| `recover.event_gap_resync` | 事件缺口后从磁盘重同步 | 制造事件缺口 | 会话从磁盘补齐 | fullstack | covered | `event_gap_resyncs_from_disk_and_keeps_unflushed_text` |
| `recover.event_gap_keeps_unflushed` | 重同步不丢掉尚未落盘的流式内容 | 缺口发生时仍有未落盘增量 | 未落盘流式内容仍可见 | fullstack | covered | `event_gap_resyncs_from_disk_and_keeps_unflushed_text` |
| `observe.traces_after_rotation` | Traces 分片轮转后仍能看到早期调用 | 触发 model-io 轮转 | 早期调用仍可列出 | gateway | covered | `traces_model_io_rotation` |
| `observe.traces_no_ghost` | Traces 不出现幽灵会话 | 轮转或删除会话后列 traces | 列表不含不存在的会话 | gateway | covered | `traces_model_io_rotation` |
| `observe.usage_ui` | 用量能在对应界面读到 | 完成有用量的回合后打开用量页 | 界面展示该会话用量 | fullstack | covered | `usage_page_shows_session_token_usage` |
| `observe.activity_ui` | 活动日志能在对应界面读到 | 完成回合后打开活动页 | 界面展示该回合活动 | fullstack | covered | `activity_page_shows_turn_tool_activity` |
| `observe.context_composition_ui` | 上下文构成能在对应界面读到 | 完成回合后打开检查器 | 界面展示上下文构成 | fullstack | covered | `inspector_shows_context_composition_after_turn` |

### 远程与浏览器

| 编号 | 使用路径 | 触发方式 | 必须看到的结果 | 层 | 状态 | 测试 |
|---|---|---|---|---|---|---|
| `remote.no_listen_uninstalled` | 未安装远程扩展时不监听端口 | 干净安装后启动 | 无远程端口处于监听 | gateway | covered | `remote_ssh_and_status_server` |
| `remote.ssh_connect` | 安装后的 SSH 建连 | 安装扩展后连接 stub SSH | 远端会话建立且首轮有回复 | gateway | covered | `remote_ssh_and_status_server` |
| `remote.ssh_dir` | 远程目录 | 列出远端目录 | 列表含远端文件名 | gateway | covered | `remote_ssh_and_status_server` |
| `remote.ssh_files` | 远程文件 | 读取远端文件 | 读到远端文件正文 | gateway | covered | `remote_ssh_and_status_server` |
| `remote.ssh_git` | 远程 Git | 查询远端 git 状态 | 识别为仓库 | gateway | covered | `remote_ssh_and_status_server` |
| `remote.ssh_reconnect` | 断线后恢复 | 模拟断线后 resume | 恢复后回合再次成功 | gateway | covered | `remote_ssh_and_status_server` |
| `remote.workspace_first_turn` | 远端工作区新建会话并完成首轮 | 在远端工作区发首轮 | 首轮得到远端回复 | gateway | covered | `remote_ssh_and_status_server` |
| `browser.success` | 浏览器工具成功路径 | 运行时可用时打开、读取和操作 | 页面内容被读到且操作生效 | gateway | covered | `usage_browser_tools` |
| `browser.runtime_unavailable` | 浏览器运行时不可用 | 运行时缺失时调用浏览器工具 | 给出明确失败 | gateway | covered | `usage_browser_tools` |

## 协议闭合

桌面端接线的 `Op` 必须至少被一条使用路径真正发出，并看到对应结果。桌面运行时会发出的 `EventMsg` 必须至少被一条真实回合观察到。只在 `contract_tests.rs` 里回放样本不算使用覆盖。

### Op

| Op | 状态 | 说明 |
|---|---|---|
| `user_input` | covered | input.plain_text |
| `compact` | covered | turn.compact_manual |
| `interrupt` | covered | turn.interrupt_then_continue |
| `rewind` | covered | turn.rewind_then_continue |
| `shutdown` | covered | gate.tool_deny |
| `tool_approval` | covered | gate.tool_approve_once |
| `hook_approval` | covered | gate.hook_allow |
| `enter_plan_mode` | covered | mode.plan_readonly |
| `exit_plan_mode` | covered | gate.plan_idle_approve_exec |
| `plan_approval` | covered | gate.plan_approve |
| `set_effort` | covered | model.switch_effort_idle |
| `ask_user_question_response` | covered | gate.ask_structured |
| `ask_user_input_response` | covered | gate.ask_freetext |
| `mcp_elicitation_response` | covered | gate.mcp_elicit_accept |
| `set_permission_mode` | covered | mode.plan_readonly |
| `cycle_permission_mode` | covered | gate.permission_mode_switch |
| `enter_goal_mode` | covered | mode.goal_met |
| `exit_goal_mode` | covered | mode.goal_exit |
| `prompt_command` | covered | tools.prompt_scheme_switch |
| `rescan_extensions` | covered | tools.skill_activate |
| `query_guard_stats` | covered | security.credentials_not_in_request |
| `register_tools` | excluded | SDK 与 zhuye serve 专用的远程工具注册协议，桌面内嵌线程有意不接 |
| `tool_execution_response` | excluded | SDK 与 zhuye serve 专用的远程工具回执，桌面内嵌线程有意不接 |
| `steer` | covered | input.steer |
| `query_subagents` | covered | orch.subagent_nested |
| `start_side_channel` | covered | orch.side_channel |
| `cancel_side_channel` | covered | orch.side_channel |
| `query_side_channels` | covered | orch.side_channel |
| `kill_background_task` | covered | tools.background_wait_kill |
| `query_plugins` | covered | tools.builtin_plugin_config |
| `rename_session` | excluded | 桌面经 sessions 服务改名，不向内嵌线程投递该 Op |
| `query_pending_interactions` | excluded | 远程托管池只读查询；桌面 bind 用水合 pending_gates |
| `fork_at_turn` | excluded | 桌面经 sessions.fork 服务分叉，不向内嵌线程投递该 Op |
| `unregister_tools` | excluded | 远程工具注销协议，桌面本地线程不注册远程工具 |
| `tool_execution_output_delta` | excluded | 远程工具输出增量回执，桌面本地线程不走该协议 |
| `register_hooks` | excluded | 远程钩子注册协议，桌面经插件钩子引擎接线 |
| `unregister_hooks` | excluded | 远程钩子注销协议，桌面经插件钩子引擎接线 |
| `hook_invocation_response` | excluded | 远程钩子调用回执，桌面本地钩子走 hook_approval |
| `custom` | excluded | 开放定制扩展 Op，桌面内嵌线程通常不提交 |
| `set_plugin_enabled` | excluded | 桌面控制面直连 PluginRuntime，submission_loop 忽略该 Op |
| `update_plugin_config` | excluded | 桌面控制面直连 PluginRuntime，submission_loop 忽略该 Op |
| `reload_plugins` | excluded | 桌面控制面直连 PluginRuntime，submission_loop 忽略该 Op |
| `register_prompt_section` | excluded | 桌面控制面直连 PluginRuntime，submission_loop 忽略该 Op |
| `unregister_prompt_section` | excluded | 桌面控制面直连 PluginRuntime，submission_loop 忽略该 Op |
| `register_commands` | excluded | 桌面控制面直连 PluginRuntime，submission_loop 忽略该 Op |
| `unregister_commands` | excluded | 桌面控制面直连 PluginRuntime，submission_loop 忽略该 Op |

### EventMsg

| EventMsg | 状态 | 说明 |
|---|---|---|
| `session_configured` | covered | session.create |
| `turn_started` | covered | session.create |
| `turn_complete` | covered | session.create |
| `turn_aborted` | covered | turn.interrupt_then_continue |
| `turn_rewound` | covered | turn.rewind_then_continue |
| `submission_closed` | excluded | 桌面内嵌线程一般不发该事件，仅为穷尽匹配保留 |
| `shutdown_complete` | covered | gate.tool_deny |
| `agent_message` | covered | session.switch_back_no_crosstalk |
| `agent_message_delta` | covered | session.switch_back_no_crosstalk |
| `agent_message_reset` | covered | recover.text_stream_cut |
| `thinking_delta` | covered | recover.thinking_cut |
| `token_count` | covered | dialect.anthropic |
| `tool_call_begin` | covered | turn.interrupt_then_continue |
| `tool_call_args_delta` | covered | dialect.responses |
| `tool_call_end` | covered | recover.tool_args_cut |
| `tool_call_output_delta` | covered | turn.tool_output_delta |
| `tool_execution_request` | excluded | serve 远程工具执行请求，桌面本地线程不注册远程工具 |
| `subagent_progress` | covered | orch.subagent_nested |
| `subagent_status` | covered | orch.subagent_nested |
| `side_channel_started` | covered | orch.side_channel |
| `side_channel_finished` | covered | orch.side_channel |
| `side_channel_status` | covered | orch.side_channel |
| `approval_request` | covered | gate.tool_approve_once |
| `ask_user_question` | covered | gate.ask_structured |
| `ask_user_input` | covered | gate.ask_freetext |
| `permission_bubble` | covered | mode.perm_auto |
| `context_compacted` | covered | turn.compact_auto |
| `error` | covered | remote.ssh_reconnect |
| `stream_error` | covered | recover.text_stream_cut |
| `config_reloaded` | covered | config.hot_reload |
| `routing` | covered | routing.429_rotate_credential |
| `collab_started` | covered | orch.discussion |
| `collab_message` | covered | orch.discussion |
| `collab_finished` | covered | orch.discussion |
| `mcp_server_started` | covered | tools.mcp_call |
| `mcp_server_failed` | covered | tools.mcp_start_fail |
| `mcp_tool_invoked` | covered | tools.mcp_call |
| `mcp_elicitation` | covered | gate.mcp_elicit_accept |
| `lsp_server_started` | covered | tools.lsp_start |
| `lsp_server_failed` | covered | tools.lsp_fail |
| `plan_request` | covered | gate.plan_enter |
| `plan_ready` | covered | gate.plan_review |
| `plan_approved` | covered | gate.plan_approve |
| `plan_rejected` | covered | gate.plan_reject |
| `plan_draft_updated` | covered | gate.plan_draft |
| `plan_step` | covered | gate.plan_draft |
| `permission_mode_changed` | covered | gate.plan_enter |
| `plugin_loaded` | covered | skills_and_plugins |
| `quota_exhausted` | covered | routing.credentials_exhausted |
| `prompt_list` | covered | tools.prompt_scheme_switch |
| `prompt_switched` | covered | tools.prompt_scheme_switch |
| `extensions_rescanned` | covered | tools.skill_activate |
| `guard_stats` | covered | security.credentials_not_in_request |
| `context_composition` | covered | observe.context_composition_ui |
| `interaction_resolved` | covered | gate.ask_structured |
| `cache_warming` | covered | dialect.openai |
| `stream_recovery_started` | covered | recover.thinking_cut |
| `stream_recovery_anchor_selected` | covered | recover.thinking_cut |
| `stream_recovery_tail_discarded` | covered | recover.thinking_cut |
| `stream_recovery_retry_started` | covered | recover.thinking_cut |
| `tool_execution_uncertain` | covered | session.reopen_killed |
| `task_budget_snapshot` | covered | mode.goal_budget |
| `background_task_updated` | covered | tools.background_cmd |
| `workspace_changes` | covered | turn.workspace_changes |
| `plugins_configured` | covered | session.create |
| `plugin_state` | covered | tools.builtin_plugin_config |
| `hook_started` | covered | gate.hook_deny |
| `hook_finished` | covered | gate.hook_deny |
| `steer_queued` | covered | input.steer |
| `steer_drained` | covered | input.steer |
| `session_title_updated` | covered | session.rename |
| `pending_interactions` | covered | session.reopen_pending_gates |
| `session_forked` | covered | session.fork_at_turn |
| `tool_execution_cancel` | excluded | 远程或挂起的远端工具取消，桌面本地线程通常不发 |
| `hook_invocation_request` | excluded | 远程钩子请求，桌面本地钩子走审批卡 |
| `custom` | excluded | 开放定制扩展事件，桌面运行时通常不发 |

## 明确排除

| 编号 | 原因 |
|---|---|
| `exclude.package` | 安装包结构、签名、更新检查不计入全部 Agent 使用测试 |
| `exclude.platform_ui` | 中文输入法、窗口裁切、系统代理、屏幕阅读器不计入全部 Agent 使用测试 |
| `exclude.model_quality` | 真实模型的回答质量不计入全部 Agent 使用测试 |
| `exclude.tailscale_field` | 物理双机的 Tailscale 现场验收不计入全部 Agent 使用测试 |
| `exclude.remote_tool_protocol` | SDK 与 zhuye serve 专用的远程工具注册协议不计入全部 Agent 使用测试 |

相关文档：[AGENTS.md](AGENTS.md) · [COVERAGE.md](COVERAGE.md) · [RUNTIME_COVERAGE.md](RUNTIME_COVERAGE.md)
