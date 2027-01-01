# crates/gpui/src/ui/input/ —— Composer 输入区

> **何时读我**：修改输入框、斜杠命令、附件粘贴、模型 / 权限 / 工作区选择器、计划与目标提交通路前读我。

## 核心文件导航

- `ComposerView` 收窄内部字段可见性并以 `observe_in` 草稿同步；全栈用例经仅测试构建编译的 `set_steer_mode_for_test` 切入转向模式
- `futures` 通道 `!` 输出推流与 `cx.spawn_in` 彻底消除 `render()` 副作用（并在渲染入口消费一次性 `take_pending_composer_prefill`），紧贴 `composer_top_bar`（无工作区态展示未选择工作区并隐藏分支与 Worktree）与底部按钮栏铺满全部剩余输入区域
- `paste` 支持聚焦输入区 `Cmd/Ctrl+V` 与编辑菜单直接粘贴系统剪贴板截图/文件并将 TIFF・BMP・ICO・PNM・SVG 自动转码为 PNG 附件，`composer_bar` 将发送与锁定（及运行态排队/转向模式切换）收敛为带上方模式切换菜单的一体化分体按钮（直接展示锁图标与 `⏎`/`⌘⏎`/`Ctrl⏎` 当前状态，消除运行态重复「排队」按钮并支持窄栏省略号截断模型名与单行防变形布局，极窄时整行洁净对齐且锁定回车发送态支持 `Cmd+Enter` / `Ctrl+Enter` 直发并同步 `submit_on_enter`）
- `context_pill` 在模型选择胶囊左侧仅渲染与检查器同向（按已用百分比正向前进、未使用态渲染中性空环与隔离标识）的紧凑上下文容量光圈（悬浮显示详尽剩余/已用 tooltip，点击跳转检查器）
- `popovers` 计划审批/修订横条防裁切换行与输入框修订提交自动 `Revise + steer`；`!` 本地命令启动前进入宿主 Tokio 运行时，避免 GPUI 主线程缺少 reactor
- `slash_popup`（合并内置 `/` 命令、已挂载插件命令及 `~/.zhuye/commands` 与 `<ws>/.zhuye/commands` 用户自定义命令，并在浮层激活时由输入包裹器拦截 `Tab` 补全高亮项、`↑/↓` 切换、`Esc` 关闭）
- `plus_menu` 收入文件・图片・`@`・`/`・计划（前置 `/plan ` 且光标落于末尾）・目标（前置 `/goal ` 且光标落于末尾）与 4 项起始模板，并为暂存图片附件条渲染缩略图与字节体积
- 权限三档（询问・自动・`ApprovalPolicy::FullAccess` 完全访问 + `full_access_dialog` 切换完全访问二次风险确认弹窗与勾选护栏，权限胶囊仅示权限不显示计划）/ `pickers`・`picker_popups`・`workspace_picker`（工作区弹窗集成切换无工作区、打开其他文件夹与连接 SSH 远程工作区 `ws-__ssh_remote__`，模型选择含行索引及 `model` 的唯一 `ElementId`、激活态高亮与选中回刷并正确展示含 `/` 的模型 ID，冷启动与切模后同步首页持久化智能提示词与预览）/ `prompt_picker_state`・`prompt_picker_popup` 一级在左二级在右双栏级联提示词弹层（每栏独立显式 `Scrollable ID` 防双向钳位回弹抖动，切选后由 `PromptSwitched` 事件单一事实源发右下角弹窗防重复）/ `submit_plan`（`plan_submit` 纯函数决策核心与 `is_workspace_in_worktree` + 矩阵单测，收紧勾选 Worktree 时仅放行 `/plan` 与 `/goal` 任务/附件转发）・`slash`（`parse_slash_command` 纯解析器与 `apply_plan_mode_selection`）・`composer_submit`（委托 `plan_submit` 并投递副作用，无工作区态提交 `Some("")` 写入无归属会话；转向失败时把原文写回输入区）・`composer_draft`（按已加载/导航会话键隔离草稿切换、提交前清理源会话草稿，`__new__` 首页草稿仅留内存不落盘防跨重启残留）/ `worktree_submit` 延迟建树成功后持久化计划偏好再投递完整配置并经 `cx.spawn_in` 就地清理输入框与提交前草稿
- `composer_run_btn` 承载输入栏右下角运行控制按钮（运行中及 `awaiting_continuation` 轮间展示停止按钮，Goal 未结束暂停/异常中断/已挂载空闲且非等待后台命令时转为可播放继续 Goal 按钮）
- `composer_draft_tests`・`composer_run_btn_tests`・`composer_send_tests`・`composer_paste_tests`・`slash_prompt_tests` 回归

## 本层契约

- 颜色 / 圆角 / 字号 / 间距一律消费 `theme::tokens::ZhuyeTheme` 与 `ui/primitives` 原语，禁止硬编码 `rgb(...)` / `rgba(...)`；全部 `.rs` 文件 ≤ 800 行、注释一律中文（根契约见 [../../../../../AGENTS.md](../../../../../AGENTS.md)）。

## 子目录路由

| 子目录 | 职责 | 读哪篇 |
|---|---|---|
| `pickers/` | 选择器与弹层 | [pickers/AGENTS.md](pickers/AGENTS.md) |
| `submit/` | 提交通路与斜杠命令 | [submit/AGENTS.md](submit/AGENTS.md) |

## 深入阅读

- [../AGENTS.md](../AGENTS.md) — `ui/` 路由篇与跨域契约
- [../../../AGENTS.md](../../../AGENTS.md) — `crates/gpui` 层定位、`stores` / `theme` / `i18n` 契约
