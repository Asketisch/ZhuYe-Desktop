//! Memory 页「偏好」页签的无头 UI 测试:pending 条目渲染审批按钮,点击
//! 接受后状态转 active(经宿主服务,与 preference 工具同一份文件)。

use gpui_kit::{Entity, Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_memory::Preference;

use crate::i18n::{I18nState, Locale};
use crate::ui::knowledge::MemoryPageView;
use crate::ui::nav::{NavController, NavRoute};
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn click(vcx: &mut VisualTestContext, id: &'static str) {
    let pt = vcx
        .debug_bounds(id)
        .unwrap_or_else(|| panic!("应存在 {id}"))
        .center();
    vcx.simulate_click(pt, Modifiers::default());
    settle(vcx);
}

/// 预置一条 pending 偏好(模拟 preference 工具的 observe 写入)。
fn seed_pending_preference(key: &str, value: &str) {
    let path = zhuye_config::paths::data_path_or_relative(&[]).join("preferences.json");
    zhuye_memory::update_preferences(&path, |store| {
        store.observe(Preference::new(key, value).with_evidence("测试观察"));
    })
    .expect("写入 pending 偏好");
}

/// 轮询到条件成立(异步加载 / 审批动作经宿主运行时,单次 settle 不保证完成)。
fn wait_until(
    vcx: &mut VisualTestContext,
    rt: &tokio::runtime::Runtime,
    view: &Entity<MemoryPageView>,
    mut cond: impl FnMut(&MemoryPageView) -> bool,
) {
    for _ in 0..40 {
        rt.block_on(async {
            tokio::time::sleep(std::time::Duration::from_millis(15)).await;
        });
        settle(vcx);
        if vcx.read(|cx| cond(view.read(cx))) {
            return;
        }
        // 视图尚未加载时补一次刷新。
        vcx.update(|_, cx| view.update(cx, |v, cx| v.refresh(cx)));
    }
    panic!("条件未在超时内成立");
}

#[gpui_kit::test]
async fn preferences_tab_renders_pending_and_accept_transitions_to_active(cx: &mut TestAppContext) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1280.0), px(820.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
    });
    seed_pending_preference("ui_test_verbosity", "brief");

    let rt = vcx.read(|cx| cx.global::<crate::app::HostRuntime>().tokio.clone());
    vcx.update(|_, cx| NavController::navigate(NavRoute::Memory, cx));
    settle(&mut vcx);

    let view = vcx.read(|cx| shell.read(cx).memory_page.clone().expect("memory 页已挂载"));
    wait_until(&mut vcx, &rt, &view, |v| {
        v.prefs.iter().any(|p| p.key == "ui_test_verbosity") && !v.busy
    });

    // 页签切到偏好页:pending 条目渲染值、状态、依据与审批按钮。
    let prefs_pill = vcx.debug_bounds("mem-f-prefs").expect("偏好页签存在");
    vcx.simulate_click(prefs_pill.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("pref-accept-0").is_some(),
        "pending 条目应有接受按钮"
    );
    assert!(vcx.debug_bounds("pref-reject-0").is_some());
    assert!(vcx.debug_bounds("pref-forget-0").is_some());

    // 接受 → 状态转 active(视图与文件同源),审批按钮消失。
    click(&mut vcx, "pref-accept-0");
    wait_until(&mut vcx, &rt, &view, |v| {
        !v.busy
            && v.prefs
                .iter()
                .find(|p| p.key == "ui_test_verbosity")
                .is_some_and(|p| p.status == "active")
    });
    assert!(
        vcx.debug_bounds("pref-accept-0").is_none(),
        "active 条目不再显示接受按钮"
    );

    // 忘记 → 条目删除,列表回落到占位文案。
    click(&mut vcx, "pref-forget-0");
    wait_until(&mut vcx, &rt, &view, |v| {
        !v.busy && v.prefs.iter().all(|p| p.key != "ui_test_verbosity")
    });
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("pref-accept-0").is_none() && vcx.debug_bounds("pref-forget-0").is_none(),
        "空列表回落到占位文案"
    );
}
