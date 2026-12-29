//! 侧栏 SSH 远程控制工作区展示、点击 `+` 新建会话保留目录及本地/远端同名目录隔离测试。

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::services;

use crate::app::HostRuntime;
use crate::i18n::{I18nState, Locale};
use crate::stores::AgentStoreHandle;
use crate::ui::nav::NavController;
use crate::ui::tests::boot_ui_harness;
use crate::ui::workspace_tokens::{
    active_workspace_name, is_active_workspace_remote, workspace_group_key,
};

fn settle(vcx: &mut VisualTestContext) {
    for _ in 0..2 {
        vcx.run_until_parked();
        vcx.update(|window, cx| window.draw(cx).clear(cx));
        vcx.run_until_parked();
    }
}

fn wait_sidebar_loaded(
    vcx: &mut VisualTestContext,
    sidebar_ent: &gpui_kit::Entity<super::SidebarView>,
) {
    for _ in 0..200 {
        if !vcx.read(|cx| sidebar_ent.read(cx).loading) {
            break;
        }
        vcx.read(|cx| {
            cx.global::<HostRuntime>().block_on(async {
                tokio::time::sleep(std::time::Duration::from_millis(2)).await;
            });
        });
        settle(vcx);
    }
}

fn pump_host(vcx: &mut VisualTestContext, millis: u64) {
    vcx.read(|cx| {
        cx.global::<HostRuntime>().block_on(async move {
            tokio::time::sleep(std::time::Duration::from_millis(millis)).await;
        });
    });
    settle(vcx);
}

struct RemoteSidebarCleanup {
    rt: HostRuntime,
    host_alias: String,
    remote_path: String,
    local_path: Option<String>,
}

impl Drop for RemoteSidebarCleanup {
    fn drop(&mut self) {
        services::connect::clear_foreground_remote(&self.rt.agent);
        let _ = services::workspaces::remove_workspace_entry(
            &self.rt.agent,
            self.remote_path.clone(),
            Some(self.host_alias.clone()),
        );
        if let Some(ref lp) = self.local_path {
            let _ = services::workspaces::remove_workspace(&self.rt.agent, lp.clone());
        }
        let _ = self.rt.block_on(services::connect::remove_remote_host(
            &self.rt.agent,
            &self.host_alias,
        ));
    }
}

#[gpui_kit::test]
async fn sidebar_remote_workspace_new_chat_preserves_directory_and_separates_local(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(860.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        NavController::go_home(cx);
    });
    let sidebar_ent = vcx.read(|cx| shell.read(cx).sidebar.clone());
    wait_sidebar_loaded(&mut vcx, &sidebar_ent);

    let rt = vcx.read(|cx| cx.global::<HostRuntime>().clone());
    let _env_permit = rt
        .block_on(crate::ui::tests::REMOTE_TEST_ENV_SEM.acquire())
        .expect("acquire remote test env semaphore");

    let host_alias = format!(
        "spark-sb-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );
    let remote_path = "/home/spark-ai/Code".to_string();
    let local_tmp = tempfile::tempdir().expect("local tmpdir");
    let local_code = local_tmp.path().join("Code");
    std::fs::create_dir_all(&local_code).expect("create local Code dir");
    let local_code_str = local_code.to_string_lossy().into_owned();

    let _cleanup = RemoteSidebarCleanup {
        rt: rt.clone(),
        host_alias: host_alias.clone(),
        remote_path: remote_path.clone(),
        local_path: Some(local_code_str.clone()),
    };

    zhuye_desktop_host::remote_ext::stage_dev_extension_for_test(&rt.agent);
    rt.block_on(services::connect::save_remote_host(
        &rt.agent,
        host_alias.clone(),
        "10.0.0.99".into(),
        Some(22),
        None,
    ))
    .expect("save remote host");
    rt.block_on(services::workspaces::set_remote_workspace(
        &rt.agent,
        host_alias.clone(),
        remote_path.clone(),
        Some(true),
    ))
    .expect("activate remote workspace");

    vcx.update(|_, cx| {
        NavController::refresh_sessions_and_workspaces(cx);
    });
    wait_sidebar_loaded(&mut vcx, &sidebar_ent);
    settle(&mut vcx);

    let remote_key = workspace_group_key(&remote_path, Some(&host_alias));
    let remote_row_sel: &'static str = Box::leak(format!("sb-ws-{remote_key}").into_boxed_str());
    let remote_new_sel: &'static str =
        Box::leak(format!("sb-ws-new-{remote_key}").into_boxed_str());
    assert!(
        vcx.debug_bounds(remote_row_sel).is_some(),
        "侧栏必须渲染 SSH 远程工作区行: {remote_row_sel}"
    );
    assert!(vcx.read(|cx| is_active_workspace_remote(cx)));
    assert_eq!(
        vcx.read(|cx| active_workspace_name(cx)),
        Some(format!("Code ({host_alias})"))
    );

    // 1. 点击远程工作区行右侧 `+` 新建会话：工作区不得消失，也不得提示 `workspace path does not exist`
    let plus_pt = vcx
        .debug_bounds(remote_new_sel)
        .expect("应存在远程工作区新建会话 `+` 按钮")
        .center();
    vcx.simulate_mouse_move(plus_pt, None, Modifiers::default());
    vcx.simulate_click(plus_pt, Modifiers::default());
    pump_host(&mut vcx, 30);
    wait_sidebar_loaded(&mut vcx, &sidebar_ent);

    assert!(
        vcx.debug_bounds(remote_row_sel).is_some(),
        "点击远程工作区 `+` 后目录不得从侧栏消失"
    );
    assert_eq!(
        rt.agent.foreground_remote_workspace(),
        Some((host_alias.clone(), remote_path.clone())),
        "点击远程 `+` 后必须保持该远程工作区处于激活待建连状态"
    );
    let toasts: Vec<String> = vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .toasts()
            .iter()
            .map(|t| t.message.clone())
            .collect()
    });
    assert!(
        toasts.is_empty(),
        "点击远程工作区 `+` 不应触发任何错误提示: {toasts:?}"
    );

    // 2. 在远程状态下触发全局「新建对话」，同样应保持在当前远程工作区而不清空回本机错误态
    vcx.update(|_, cx| NavController::start_new_chat(cx));
    pump_host(&mut vcx, 30);
    wait_sidebar_loaded(&mut vcx, &sidebar_ent);
    assert_eq!(
        rt.agent.foreground_remote_workspace(),
        Some((host_alias.clone(), remote_path.clone()))
    );
    assert!(vcx.debug_bounds(remote_row_sel).is_some());

    // 3. 切换到同名本机目录 `.../Code`：本地与远程两组必须各自独立展示，且清掉前台远程标记
    let local_row_sel: &'static str = Box::leak(format!("sb-ws-{local_code_str}").into_boxed_str());
    vcx.update(|_, cx| {
        NavController::open_workspace_new_chat(local_code_str.clone(), Some(true), cx);
    });
    // 修复原因/依据：open_workspace_new_chat 在后台 transition 完成后才触发第二次侧栏重载；
    // 单次 40ms pump 后若 loading 尚未置 true，wait_sidebar_loaded 会提前返回，并发压测下需轮询至目标行可见。
    for _ in 0..400 {
        pump_host(&mut vcx, 15);
        wait_sidebar_loaded(&mut vcx, &sidebar_ent);
        if vcx.debug_bounds(local_row_sel).is_some() {
            break;
        }
    }

    assert!(
        rt.agent.foreground_remote_workspace().is_none(),
        "切换到本地目录后必须清空前台远程状态"
    );
    assert!(!vcx.read(|cx| is_active_workspace_remote(cx)));
    assert!(
        vcx.debug_bounds(local_row_sel).is_some(),
        "本地同名工作区组应可见: {local_row_sel}"
    );
    assert!(
        vcx.debug_bounds(remote_row_sel).is_some(),
        "切回本地后 SSH 远程工作区应继续保留在侧栏历史组"
    );

    // 4. 在 Composer 工作区选择器中可看到并点选回 SSH 远程目录，不报本机路径错误
    let pill_pt = vcx
        .debug_bounds("top-ws-pill")
        .expect("应存在 Composer 顶部工作区选择器胶囊")
        .center();
    vcx.simulate_mouse_move(pill_pt, None, Modifiers::default());
    vcx.simulate_click(pill_pt, Modifiers::default());
    settle(&mut vcx);
    let picker_ws_sel: &'static str = Box::leak(format!("ws-{remote_key}").into_boxed_str());
    // 修复原因/依据：打开 WorkspacePicker 后 ComposerPickersState::refresh_all 经宿主
    // 异步刷新 st.workspaces，慢速宿主(实测 macOS CI)单次 settle 后行尚未就绪；
    // 与步骤 3 的侧栏轮询同因，轮询至目标行可见。
    let mut picker_row_pt = None;
    for _ in 0..400 {
        if let Some(b) = vcx.debug_bounds(picker_ws_sel) {
            picker_row_pt = Some(b.center());
            break;
        }
        pump_host(&mut vcx, 15);
        settle(&mut vcx);
    }
    let picker_row_pt = picker_row_pt
        .expect("WorkspacePicker 必须展示持久化的 SSH 远程工作区行");
    vcx.simulate_mouse_move(picker_row_pt, None, Modifiers::default());
    vcx.simulate_click(picker_row_pt, Modifiers::default());
    for _ in 0..400 {
        pump_host(&mut vcx, 15);
        settle(&mut vcx);
        if rt.agent.foreground_remote_workspace().is_some() {
            break;
        }
    }
    wait_sidebar_loaded(&mut vcx, &sidebar_ent);

    let toasts_after: Vec<String> = vcx.read(|cx| {
        cx.global::<AgentStoreHandle>()
            .0
            .read(cx)
            .state()
            .toasts()
            .iter()
            .map(|t| t.message.clone())
            .collect()
    });
    assert!(
        toasts_after.is_empty(),
        "WorkspacePicker 切换远程目录不应报错: {toasts_after:?}"
    );
    assert_eq!(
        rt.agent.foreground_remote_workspace(),
        Some((host_alias.clone(), remote_path.clone())),
        "通过 WorkspacePicker 切回远程工作区应恢复 SSH 激活状态"
    );
    assert!(vcx.read(|cx| is_active_workspace_remote(cx)));
}
