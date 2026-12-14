//! Composer 首页交互、状态栏清理、提示词分组菜单、非 Git 隐藏、Worktree 延迟提交与中文 i18n 无头集成测试。

use std::process::Command;

use gpui_kit::component::input::Position;
use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_protocol::{ApprovalPolicy, PromptSelection};

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale, t};
use crate::stores::policy::read_approval_policy;
use crate::stores::{AgentStoreHandle, PreferencesStore};
use crate::ui::harness::palette_catalog::palette_catalog;
use crate::ui::input::prompt_picker_state::{current_prompt_selection, prompt_pill_label};
use crate::ui::tests::boot_ui_harness;

fn draw_and_settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn drive_async(vcx: &mut VisualTestContext, rt: &HostRuntime, rounds: usize) {
    for _ in 0..rounds {
        draw_and_settle(vcx);
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(12)).await;
        });
        vcx.run_until_parked();
    }
}

fn click_id(vcx: &mut VisualTestContext, selector: &'static str) {
    let bounds = vcx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing `{selector}`"));
    vcx.simulate_click(bounds.center(), Modifiers::default());
    draw_and_settle(vcx);
}

#[gpui_kit::test]
async fn home_emblem_2_5x_status_bar_clean_and_all_home_i18n_localized(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    draw_and_settle(&mut vcx);

    vcx.read(|cx| {
        let hero = shell.read(cx).chat.read(cx).hero.clone();
        let size = hero.read(cx).emblem.read(cx).size_px();
        assert!(
            (size - 230.0).abs() < 0.5,
            "首页徽记应放大至原 92px 的 2.5 倍（230px），实际={size}"
        );

        for key in [
            "home.starter.explain.label",
            "home.starter.tests.label",
            "home.starter.review.label",
            "home.starter.refactor.label",
            "toast.rewound",
            "toast.promptRefreshed",
            "nav.mcp",
        ] {
            let val = t(key, Locale::ZhCn);
            assert_ne!(val, key, "i18n key {key} 不得回落显示原始键名");
        }
        for item in palette_catalog() {
            assert_ne!(
                t(item.label_key, Locale::ZhCn),
                item.label_key,
                "命令面板缺失翻译键: {}",
                item.label_key
            );
            assert_ne!(
                t(item.category, Locale::ZhCn),
                item.category,
                "命令面板缺失分类键: {}",
                item.category
            );
        }
    });

    // 首页不再直接平铺 4 个快捷模板（已迁入 + 菜单）也不再展示最近会话卡片
    assert!(
        vcx.debug_bounds("hero-starter-0").is_none(),
        "首页英雄区不应直接渲染起始模板芯片"
    );
    assert!(
        vcx.debug_bounds("zhuye-home-hero").is_some(),
        "首页应渲染简洁英雄区"
    );
    assert!(
        vcx.debug_bounds("hero-rec-0").is_none(),
        "开屏主页不应展示最近历史会话卡片"
    );
    // 左下角状态条不再显示权限模式与模型指示
    assert!(
        vcx.debug_bounds("statusbar-perm-cycle").is_none(),
        "左下角状态条不得渲染权限模式胶囊"
    );
    // 输入卡顶栏不再存在「+ 添加工作区」按钮
    assert!(
        vcx.debug_bounds("top-add-ws").is_none(),
        "会话输入卡内不得出现「+ 添加工作区」按钮"
    );
    // 输入框输入区域应横向及纵向填满当前工作区下与底栏按钮之间的剩余区域
    let card_b = vcx
        .debug_bounds("comp-card-root")
        .expect("应渲染底部输入卡片");
    let input_b = vcx
        .debug_bounds("comp-input-wrap")
        .expect("应渲染实际文本输入区域");
    let bottom_b = vcx
        .debug_bounds("comp-bottom-bar")
        .expect("应渲染底部按钮操作栏");
    assert!(
        input_b.size.width >= card_b.size.width - px(2.0),
        "实际输入区域应横向填满底部卡片: input={input_b:?} card={card_b:?}"
    );
    assert!(
        (input_b.top() - card_b.top()).abs() <= px(2.0)
            && (bottom_b.top() - input_b.bottom()).abs() <= px(2.0),
        "实际输入区域应紧贴顶部工作区栏下沿与底部按钮栏上沿: card={card_b:?} input={input_b:?} bottom={bottom_b:?}"
    );
    assert!(
        input_b.size.height >= px(84.0),
        "多行输入区域初始高度应大于等于 84px 以填满剩余区域: {input_b:?}"
    );
}

#[gpui_kit::test]
async fn prompt_picker_lists_vendors_models_default_auto_and_updates_selection(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);

    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    draw_and_settle(&mut vcx);

    let pickers = vcx.read(|cx| {
        shell
            .read(cx)
            .chat
            .read(cx)
            .composer
            .read(cx)
            .pickers
            .clone()
    });
    vcx.update(|_, cx| {
        pickers.update(cx, |p, cx| p.refresh_all(cx));
    });
    draw_and_settle(&mut vcx);

    vcx.read(|cx| {
        let p = pickers.read(cx);
        assert!(
            p.prompt_catalog.groups.iter().any(|g| g.id == "qwen"),
            "未开会话前也应加载出不同厂商-不同模型目录"
        );
        assert_eq!(prompt_pill_label(p, cx), "提示词 · 默认");
    });

    let prompt_btn = vcx
        .debug_bounds("pick-prompt")
        .expect("未开会话前底栏应渲染提示词按钮");
    vcx.simulate_click(prompt_btn.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    for id in ["pr-default", "pr-auto", "pr-group-qwen", "pr-leaf-glm"] {
        assert!(vcx.debug_bounds(id).is_some(), "提示词菜单应展示 `{id}`");
    }

    // 点击多模型厂商分组：二级列表应在右侧独立面板展开，而非向下折叠在同列
    let level1_b = vcx
        .debug_bounds("prompt-level1-pane")
        .expect("应渲染左侧一级提示词列表面板");
    let group_box = vcx
        .debug_bounds("pr-group-qwen")
        .expect("multi-variant group");
    vcx.simulate_click(group_box.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    let level2_b = vcx
        .debug_bounds("prompt-level2-pane")
        .expect("展开多模型厂商后应在右侧展示二级面板");
    assert!(
        level2_b.left() >= level1_b.right() - px(1.0),
        "提示词二级展开面板应位于一级面板右侧: l1={level1_b:?} l2={level2_b:?}"
    );
    assert!(
        vcx.debug_bounds("pr-var-qwen3.8-max").is_some(),
        "右侧二级面板应列出该厂商下的模型变体"
    );
    let var_box = vcx.debug_bounds("pr-var-qwen3.8-max").expect("variant row");
    vcx.simulate_click(var_box.center(), Modifiers::default());
    draw_and_settle(&mut vcx);

    vcx.read(|cx| {
        assert_eq!(
            current_prompt_selection(pickers.read(cx), cx),
            PromptSelection::Manual {
                profile: "qwen3.8-max".to_string(),
            }
        );
        assert_eq!(
            prompt_pill_label(pickers.read(cx), cx),
            "提示词 · Qwen3.8-Max"
        );
    });
}

#[gpui_kit::test]
async fn composer_plus_menu_starters_plan_goal_and_three_permission_modes(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    draw_and_settle(&mut vcx);

    // 1. `+` 菜单：低频快捷模板置顶，计划/目标与高频附件操作靠底接近 `+` 按钮
    click_id(&mut vcx, "comp-plus");
    for id in [
        "plus-act-starter-explain",
        "plus-act-starter-tests",
        "plus-act-starter-review",
        "plus-act-starter-refactor",
        "plus-act-plan",
        "plus-act-goal",
        "plus-act-file",
        "plus-act-slash",
    ] {
        assert!(vcx.debug_bounds(id).is_some(), "`+` 菜单应包含 `{id}`");
    }
    let st_top = vcx.debug_bounds("plus-act-starter-explain").unwrap().top();
    let st_last = vcx.debug_bounds("plus-act-starter-refactor").unwrap().top();
    let plan_top = vcx.debug_bounds("plus-act-plan").unwrap().top();
    let file_top = vcx.debug_bounds("plus-act-file").unwrap().top();
    assert!(st_top < st_last && st_last < plan_top && plan_top < file_top);
    click_id(&mut vcx, "plus-act-starter-explain");
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    let explain_prompt = t("home.starter.explain.prompt", Locale::ZhCn);
    vcx.read(|cx| {
        assert_eq!(composer.read(cx).textarea.read(cx).value(), explain_prompt);
    });
    // 已有正文时应前置到最前面，切 `/plan` ↔ `/goal` 时保留后续正文
    click_id(&mut vcx, "comp-plus");
    click_id(&mut vcx, "plus-act-plan");
    vcx.read(|cx| {
        assert_eq!(
            composer.read(cx).textarea.read(cx).value(),
            format!("/plan {explain_prompt}")
        );
    });
    // 空会话填充 `/plan ` / `/goal ` 后光标必须落在最后（column 6）而非 `/plan` 前面
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.textarea
                .update(cx, |st, cx| st.set_value("", window, cx));
        });
    });
    for (act_id, expected) in [("plus-act-plan", "/plan "), ("plus-act-goal", "/goal ")] {
        click_id(&mut vcx, "comp-plus");
        click_id(&mut vcx, act_id);
        vcx.read(|cx| {
            let ta = composer.read(cx).textarea.read(cx);
            assert_eq!(ta.value(), expected);
            assert_eq!(ta.cursor_position(), Position::new(0, 6));
        });
    }

    // 2. 权限选择仅含「询问 / 自动 / 完全访问」并写入对应 ApprovalPolicy
    click_id(&mut vcx, "pick-perm");
    assert!(vcx.debug_bounds("perm-prompt").is_some());
    assert!(vcx.debug_bounds("perm-auto").is_some());
    assert!(vcx.debug_bounds("perm-full_access").is_some());
    assert!(
        vcx.debug_bounds("perm-plan").is_none(),
        "计划模式已迁至 `+` 菜单，不应留在权限列表中"
    );
    click_id(&mut vcx, "perm-full_access");
    assert!(vcx.debug_bounds("full-access-confirm-dialog").is_some());
    click_id(&mut vcx, "full-access-ack-checkbox");
    click_id(&mut vcx, "full-access-confirm-btn");
    vcx.read(|cx| {
        let prefs = cx.global::<PreferencesStore>();
        assert_eq!(
            read_approval_policy(prefs, None),
            ApprovalPolicy::FullAccess
        );
    });
}

#[gpui_kit::test]
async fn worktree_checkbox_git_visibility_and_deferred_submit_in_temp_repo(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());

    let non_git = tempfile::tempdir().expect("temp non-git dir");
    let git_parent = tempfile::tempdir().expect("temp git parent");
    let git_repo = git_parent.path().join("demo-repo");
    std::fs::create_dir_all(&git_repo).expect("mkdir git repo");

    // 1) 非 Git 目录：只显示工作区名，不显示分支、+ 添加工作区与 Worktree 复选框
    let pickers = vcx.read(|cx| {
        shell
            .read(cx)
            .chat
            .read(cx)
            .composer
            .read(cx)
            .pickers
            .clone()
    });
    let composer = vcx.read(|cx| shell.read(cx).chat.read(cx).composer.clone());
    vcx.update(|_, cx| {
        cx.global::<HostRuntime>()
            .agent
            .set_workspace(non_git.path().to_path_buf());
        pickers.update(cx, |p, cx| p.refresh_all(cx));
    });
    drive_async(&mut vcx, &rt, 4);

    assert!(vcx.debug_bounds("top-ws-pill").is_some());
    assert!(vcx.debug_bounds("top-add-ws").is_none());
    assert!(
        vcx.debug_bounds("top-branch-pill").is_none(),
        "非 git 仓库不应显示分支胶囊"
    );
    assert!(
        vcx.debug_bounds("top-worktree-toggle").is_none(),
        "非 git 仓库不应显示 Worktree 复选框"
    );

    // 2) 初始化临时 Git 仓库并做一次初始提交
    let run_git = |args: &[&str]| {
        assert!(
            Command::new("git")
                .args(args)
                .current_dir(&git_repo)
                .status()
                .expect("git")
                .success(),
            "git {args:?} 失败"
        );
    };
    run_git(&["init", "-b", "main"]);
    run_git(&["config", "user.email", "test@zhuye.local"]);
    run_git(&["config", "user.name", "ZhuYe Test"]);
    std::fs::write(git_repo.join("README.md"), "hello\n").expect("write readme");
    run_git(&["add", "README.md"]);
    run_git(&["commit", "-m", "init"]);

    vcx.update(|_, cx| {
        cx.global::<HostRuntime>()
            .agent
            .set_workspace(git_repo.clone());
        pickers.update(cx, |p, cx| p.refresh_all(cx));
    });
    drive_async(&mut vcx, &rt, 6);

    assert!(
        vcx.debug_bounds("top-branch-pill").is_some(),
        "Git 仓库应显示当前分支"
    );
    let wt_toggle = vcx
        .debug_bounds("top-worktree-toggle")
        .expect("Git 仓库应显示 Worktree 复选框");

    // 默认关闭
    vcx.read(|cx| {
        assert!(
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .worktree_intent()
                .is_none(),
            "Worktree 复选框默认必须关闭"
        );
    });

    // 点击开启
    vcx.simulate_click(wt_toggle.center(), Modifiers::default());
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        assert!(
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .worktree_intent()
                .is_some(),
            "点击 Worktree 复选框后应开启 worktree_intent"
        );
    });

    // 勾选期间发斜杠命令拦截、保留意图且不建树
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.prefill("/compact".to_string(), None, window, cx);
            comp.submit(window, cx);
        });
    });
    draw_and_settle(&mut vcx);
    vcx.read(|cx| {
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert!(st.worktree_intent().is_some());
        assert!(st.turns().is_empty());
        assert!(!st.toasts().is_empty());
    });

    // 发普通任务：先同步进入创建等待态（turns 为空），完成后才切换工作区到新建 worktree 并落库回合
    let _isolated_prefs = PreferencesStore::load_from(None);
    vcx.update(|window, cx| {
        composer.update(cx, |comp, cx| {
            comp.prefill("run in isolated worktree".to_string(), None, window, cx);
            comp.submit(window, cx);
            assert!(comp.worktree_creating, "提交后应先进入 worktree 创建中状态");
        });
        assert!(
            cx.global::<AgentStoreHandle>()
                .0
                .read(cx)
                .state()
                .turns()
                .is_empty(),
            "worktree 创建完成前不得预先启动任务回合"
        );
    });

    for _ in 0..150 {
        drive_async(&mut vcx, &rt, 1);
        let ready = vcx.read(|cx| {
            let turns = cx.global::<AgentStoreHandle>().0.read(cx).state().turns();
            !composer.read(cx).worktree_creating && turns.len() == 1
        });
        if ready {
            break;
        }
    }

    vcx.read(|cx| {
        let comp = composer.read(cx);
        assert!(!comp.worktree_creating, "worktree 创建与提交流应已完成");
        assert!(
            comp.textarea.read(cx).value().trim().is_empty(),
            "任务正式提交后输入框草稿应清空"
        );
        let agent = &cx.global::<HostRuntime>().agent;
        let current_ws = agent
            .workspace()
            .canonicalize()
            .unwrap_or_else(|_| agent.workspace());
        let wt_root = git_parent
            .path()
            .canonicalize()
            .unwrap_or_else(|_| git_parent.path().to_path_buf())
            .join("demo-repo-worktrees");
        assert!(
            current_ws.starts_with(&wt_root),
            "完成后应把工作区切进新建 worktree 目录，实际={}",
            current_ws.display()
        );
        let st = cx.global::<AgentStoreHandle>().0.read(cx).state();
        assert!(st.worktree_intent().is_none(), "一次性 worktree 意图应清空");
        assert_eq!(st.turns().len(), 1, "worktree 就绪后应正式发起任务回合");
    });
}
