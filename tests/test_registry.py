"""test_registry.py —— ZhuYe Desktop(纯 Rust 宿主机 + GPUI 原生前端)任务注册表。

任务 ID 与 PLAN.md 第 4 章对应;映射到仓库既有六层入口
(static / frontend / backend / artifact / e2e / live,见 tests/run_all.sh)。
四种证据层次(PLAN §4 开头)由这些层分别承担:

- frontend 层:纯 Rust GPUI 视图 / Store / 控制器无头测试（`#[gpui_kit::test]`）
- backend 层:纯 Rust 宿主机 `zhuye-desktop-host`（含 `domain/` 与 `services/`）服务与集成测试
- e2e 层:真实 GPUI 原生窗口冒烟 + 无头全链路 `e2e-gateway`
- artifact 层:最终安装包(结构、资源、清洁性)

coverage 语义同 ZhuYe Agent。
"""

TASKS: dict[str, dict] = {
    # ---- 公共基座 ----
    "shared.harness": {
        "builtin": "shared.harness",
        "note": "测试基座自检:Python 版本 / 工具链可用性 / 报告目录可写",
    },

    # ---- 静态、单元与组件(PLAN §4.1,D-U01~D-U16) ----
    "desktop.static": {
        # D-U01:L1 静态审查层(命令面 / 文档 / 版本 / 卫生)
        "command": ["tests/run_all.sh", "static"],
        "note": "D-U01:L1 源码与仓库状态审查",
        "timeout_s": 1800,
    },
    "desktop.unit.backend": {
        # D-U02~D-U05:IPC 清单一致 / 类型漂移 / Command 校验 / Runtime 生命周期
        # 由 L3 真后端能力覆盖层承担(mock runtime 驱动真实命令体)
        "command": ["tests/run_all.sh", "backend"],
        "note": "D-U02~D-U05:L3 真后端能力覆盖(mock runtime + 真命令体)",
        "timeout_s": 3600,
    },
    "desktop.component.frontend": {
        # D-U06~D-U16:GPUI 前端组件 / 状态归约 / 路由切换 / 帧预算(cargo check + cargo test)
        "command": ["tests/run_all.sh", "frontend"],
        "note": "D-U06~D-U16:L2 纯 Rust GPUI 前端行为层",
        "timeout_s": 3600,
    },

    # ---- IPC、后端及 Runtime 集成(PLAN §4.2,D-I01~D-I18) ----
    "desktop.contract.ipc": {
        # D-I01:纯 Rust 宿主机生产服务 + backend 集成 —— L3 承担
        "command": ["tests/run_all.sh", "backend"],
        "note": "D-I01~D-I06(核心):L3 纯 Rust 宿主机服务;全能力矩阵(D-I07~D-I18)随主分支执行",
        "timeout_s": 3600,
    },
    "desktop.contract.replay": {
        # 协议回放与属性测试:核心仓 events.json 契约样本在 GPUI reducer 回放 + proptest 不变量
        "command": ["cargo", "test", "-p", "gpui", "--features", "test-support", "contract_tests"],
        "note": "协议契约回放(events.json / ops.json 全变体覆盖)+ GPUI 状态机归约幂等属性",
        "timeout_s": 1800,
    },
    "desktop.integration.backend": {
        # 与 contract.ipc 同入口;保留独立任务便于 PLAN ID 定向
        "command": ["tests/run_all.sh", "backend"],
        "note": "D-I07~D-I18:后端集成(设置持久化 / 会话生命周期 / 终端 / MCP 等)",
        "timeout_s": 3600,
    },

    # ---- 真实窗口端到端(PLAN §4.3,D-E01~D-E17) ----
    "desktop.e2e.native": {
        # L5:GPUI 原生真窗口冒烟;依赖缺失时整层可跳过
        "command": ["tests/run_all.sh", "e2e"],
        "note": "D-E01~D-E17:L5 纯 Rust GPUI 真窗口冒烟;依赖缺失按基础设施错误阻断",
        "timeout_s": 5400,
        "env": {"E2E_REQUIRED": "1"},
        "os": ["linux", "darwin", "windows"],
        "required_on": ["linux", "darwin", "windows"],
    },

    # ---- 原生系统、兼容、视觉与可访问性(PLAN §4.4,D-P01~D-P15) ----
    "desktop.platform": {
        # D-P08/D-P09 等平台矩阵归入 e2e 层执行;独立专项待补
        "command": ["tests/run_all.sh", "e2e"],
        "note": "D-P01~D-P15:Linux/macOS/Windows 原生 GPUI 窗口随 L5 执行;DPI/多屏/输入法专项待补",
        "timeout_s": 5400,
    },
    "desktop.visual": {
        # D-P10/D-P11:路由切换与渲染性能帧预算归 L2 GPUI 前端行为层执行
        "command": ["tests/run_all.sh", "frontend"],
        "note": "D-P10/D-P11:GPUI 多路由无头渲染与帧预算(#[gpui_kit::test])",
        "timeout_s": 3600,
    },
    "desktop.accessibility": {
        # D-P12/D-P13:键盘导航与交互流 —— 在 L2 GPUI 无头测试层执行
        "command": ["tests/run_all.sh", "frontend"],
        "note": "D-P12/D-P13:GPUI 键盘焦点与模态框矩阵;系统屏幕阅读器(D-P14)待补",
        "timeout_s": 3600,
    },

    # ---- 安全、故障、性能和最终安装包(PLAN §4.5,D-Q01~D-Q20) ----
    "desktop.security": {
        # D-Q01~D-Q07:IPC 权限 / CSP / Asset 边界 / 密钥泄露 / 测试接口剔除
        # 分散在 L1(静态审查)、L3(IPC 契约)与 L4(产物审查);统一入口 backend+artifact
        "command": ["tests/run_all.sh", "backend"],
        "note": "D-Q01~D-Q06:L3 承担;D-Q07 测试接口剔除见 desktop.release(L4)",
        "timeout_s": 3600,
    },
    "desktop.fault": {
        # D-Q08/D-Q09:坏配置 / 坏历史 / 只读存储 / provider 与 autopilot 失败
        # 已分散在 L2 错误恢复与 L3 真命令体测试;backend 全量保证它们执行。
        "command": ["tests/run_all.sh", "backend"],
        "note": "D-Q08/D-Q09:存储损坏 / 只读 / Runtime 与 provider 故障矩阵",
        "timeout_s": 3600,
    },
    "desktop.performance": {
        "command": ["python3", "tests/performance.py"],
        "note": "D-Q10~D-Q12:冷启动 + 前端预算 + 500 会话/5k 回放大数据预算",
        "timeout_s": 3600,
    },
    "desktop.release": {
        # D-Q13/D-Q20:L4 发布产物审查(.app/.dmg/.deb/.msi 结构与内容)
        "command": ["tests/run_all.sh", "artifact"],
        "note": "D-Q07/D-Q13/D-Q20:L4 产物结构 / 签名封印 / 安装升级 / 启动冒烟",
        "uses_artifact": True,
        "timeout_s": 3600,
    },

    # ---- 离线网关无头全链路(desktop_ipc_bridge + ScriptedGateway) ----
    "desktop.e2e.gateway": {
        "command": ["tests/run_all.sh", "e2e-gateway"],
        "note": "桌面端无头全链路离线门禁（DesktopScriptedGateway 零 token，不依赖真实 GUI 窗口；覆盖结论见使用清单）",
        "timeout_s": 1800,
        "env": {"GATE_STRICT": "1"},
    },

    # ---- live 层(真实模型,默认 SKIP,需 ZHUYE_LIVE=1) ----
    "desktop.live": {
        "coverage": "conditional",
        "command": ["tests/run_all.sh", "live"],
        "note": "L6 实模型演练层(真实 provider + 真实 SSE;需 ZHUYE_LIVE=1)",
        "enabled": False,
    },

    # ---- 跨引擎与桌面端的可审计覆盖、同版比对与升级差分 ----
    # 以下任务仅由本地显式调用，未接入 CI 触发；覆盖校验与网关自测需 Python 3.11+。
    "agent.coverage": {
        "command": ["python3", "tests/verification/check_agent_coverage.py"],
        "note": "行为清单登记校验（不执行场景，不授予验证通过）",
        "timeout_s": 300,
    },
    "agent.gateway.selftest": {
        "command": ["python3", "-B", "-m", "unittest", "discover", "-s", "tests/live", "-p", "test_desktop*.py"],
        "note": "桌面网关与结果判定器自测（含误判反例）",
        "timeout_s": 600,
    },
    "agent.gpui": {
        "command": ["cargo", "test", "-p", "gpui", "--offline", "--locked", "--lib", "--features", "test-support", "ui::fullstack"],
        "note": "带生产事件泵的 GPUI 全栈测试（J01/J03/J05/J06/J09）",
        "timeout_s": 3600,
    },
    "agent.risk": {
        "command": ["tests/run_all.sh", "e2e-gateway"],
        "note": "变更触发的风险短例（宿主桥、网关与状态层变更时选择）",
        "timeout_s": 1800,
        "env": {"GATE_STRICT": "1"},
    },
    "agent.upstream.functional": {
        "command": ["python3", "-B", "tests/verification/agent_upstream.py", "functional"],
        "note": "锁定版上游功能层（真实 serve + 可控模型，副本隔离执行）",
        "timeout_s": 3600,
    },
    "agent.upstream.gateway": {
        "command": ["python3", "-B", "tests/verification/agent_upstream.py", "gateway"],
        "note": "锁定版上游 CLI 网关 85 例 + 协议 pytest + 离线 eval 自检",
        "timeout_s": 3600,
    },
    "agent.parity": {
        "command": ["python3", "-B", "tests/verification/agent_parity.py"],
        "note": "同版跨端比对（serve 与桌面桥驱动同一脚本任务，两端独立判定）",
        "timeout_s": 3600,
    },
    "agent.upgrade": {
        "command": ["python3", "-B", "tests/verification/agent_upstream.py", "upgrade"],
        "note": "gitlink 升级差分（需 AGENT_BASE_SHA 指定旧父提交；缺基线即阻断）",
        "timeout_s": 5400,
    },
    "agent.stress": {
        "command": ["python3", "-B", "tests/verification/agent_stress.py"],
        "note": "长稳与资源趋势（nightly 选集；未就绪时按 pending 报告）",
        "coverage": "pending",
    },
}

# 四个上游相关任务须由显式基线驱动，归入 upgrade 选集供 runner 定向调用，不新增发布层。

SUITES: dict[str, list[str]] = {
    # PR:静态、前端组件、真命令体、核心 IPC、协议回放、Linux 真窗口(按平台)
    "pr": [
        "desktop.static", "desktop.component.frontend",
        "desktop.unit.backend", "desktop.contract.ipc", "desktop.contract.replay",
        "agent.coverage", "agent.gateway.selftest",
    ],
    # 冒烟:D-E01/E02/E04/E05/E06/E07/E010 + D-Q07/D-Q13/D-Q14
    "smoke": ["desktop.component.frontend", "desktop.unit.backend", "desktop.e2e.native", "agent.risk"],
    # 主分支:三系统核心真窗口与产物 smoke + 离线无头网关全链路
    "main": [
        "desktop.static", "desktop.component.frontend", "desktop.unit.backend",
        "desktop.contract.ipc", "desktop.contract.replay", "desktop.integration.backend",
        "desktop.accessibility", "desktop.performance", "desktop.e2e.native",
        "desktop.e2e.gateway", "agent.gpui",
    ],
    # 夜间:WebView/系统集成、视觉、故障、性能、长稳
    "nightly": [
        "desktop.platform", "desktop.visual", "desktop.security",
        "desktop.fault", "desktop.e2e.gateway", "desktop.live",
        "agent.gpui", "agent.risk",
        "agent.upstream.functional", "agent.upstream.gateway",
        "agent.parity", "agent.stress",
    ],
    # 发布候选:最终安装包、签名、无测试接口
    "release": ["desktop.static", "desktop.release", "desktop.e2e.native"],
    # 升级选集:需显式基线的引擎比对任务,供 gitlink 变更时定向调用
    "upgrade": [
        "agent.upstream.functional", "agent.upstream.gateway",
        "agent.parity", "agent.upgrade",
    ],
}

CASE_INDEX: dict[str, str] = {
    **{f"B{i:02d}": "shared.harness" for i in range(1, 17)},
    # D-U 静态与组件
    "D-U01": "desktop.static",
    **{f"D-U{i:02d}": ("desktop.unit.backend" if i <= 5 else "desktop.component.frontend")
       for i in range(2, 17)},
    # D-I IPC 与后端集成
    **{f"D-I{i:02d}": ("desktop.contract.ipc" if i <= 6 else "desktop.integration.backend")
       for i in range(1, 19)},
    # D-E 真实窗口
    **{f"D-E{i:02d}": "desktop.e2e.native" for i in range(1, 18)},
    # D-P 平台 / 视觉 / 可访问性
    **{f"D-P{i:02d}": ("desktop.visual" if i in (10, 11)
                        else "desktop.accessibility" if i in (12, 13)
                        else "desktop.platform")
       for i in range(1, 16)},
    # D-Q 安全 / 故障 / 性能 / 发布
    **{f"D-Q{i:02d}": ("desktop.security" if i <= 6 else
                        "desktop.fault" if i <= 9 else
                        "desktop.performance" if i <= 12 else "desktop.release")
       for i in range(1, 21)},
    # 跨引擎与桌面端回归方案的 20 组用户旅程:每条指向直接验证它的任务。
    "J01": "desktop.e2e.gateway",
    "J02": "desktop.e2e.gateway",
    "J03": "desktop.e2e.gateway",
    "J04": "desktop.e2e.gateway",
    "J05": "desktop.e2e.gateway",
    "J06": "desktop.e2e.gateway",
    "J07": "desktop.e2e.gateway",
    "J08": "agent.upstream.gateway",
    "J09": "desktop.e2e.gateway",
    "J10": "desktop.e2e.gateway",
    "J11": "desktop.e2e.gateway",
    "J12": "desktop.e2e.gateway",
    "J13": "desktop.e2e.gateway",
    "J14": "desktop.e2e.gateway",
    "J15": "desktop.e2e.gateway",
    "J16": "desktop.e2e.gateway",
    "J17": "agent.gpui",
    "J18": "agent.stress",
    # 两条贯穿任务：跨阶段串联（计划→压缩→重启 / 挂起→热切→断流→中断）。
    "J19": "desktop.e2e.gateway",
    "J20": "desktop.e2e.gateway",
}
