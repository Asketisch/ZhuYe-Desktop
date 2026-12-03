//! 右侧栏「模型榜单」标签页无头 GPUI UI 集成测试。

use std::collections::BTreeMap;

use gpui_kit::{Modifiers, TestAppContext, VisualTestContext, px};
use zhuye_desktop_host::services::leaderboards::{
    DataOrigin, LeaderboardEconomics, LeaderboardModel, LeaderboardSnapshot, ManifestSource,
};

use crate::i18n::{I18nState, Locale};
use crate::stores::{DockTabKind, ShellUiHandle};
use crate::ui::nav::ShellActions;
use crate::ui::tests::boot_ui_harness;

fn settle(vcx: &mut VisualTestContext) {
    vcx.run_until_parked();
    vcx.update(|window, cx| {
        window.draw(cx).clear(cx);
    });
    vcx.run_until_parked();
}

fn sample_snapshot(total_ranked: usize) -> LeaderboardSnapshot {
    let mut models = Vec::new();
    for rank in 1..=total_ranked {
        let provider = match rank % 3 {
            1 => "Google",
            2 => "Anthropic",
            _ => "OpenAI",
        };
        let cid = format!("demo-model-{rank:02}");
        let mut pillar_scores = BTreeMap::new();
        pillar_scores.insert(
            "human_preference".to_string(),
            Some(95.0 - rank as f64 * 0.3),
        );
        pillar_scores.insert(
            "objective_agentic".to_string(),
            Some(92.0 - rank as f64 * 0.25),
        );
        let mut scores = BTreeMap::new();
        scores.insert("arena_text".to_string(), Some(1520.0 - rank as f64 * 2.0));
        scores.insert("livebench".to_string(), Some(88.0 - rank as f64 * 0.4));
        let mut ranks = BTreeMap::new();
        ranks.insert("arena_text".to_string(), Some(rank as u32));
        ranks.insert("livebench".to_string(), Some(rank as u32));

        // 构造前几名在高低成本上形成清晰的 Pareto 前沿。
        let (inp, out) = match rank {
            1 => (3.0, 15.0),
            2 => (16.0, 80.0),
            3 => (0.5, 2.0),
            _ => (2.0 + rank as f64 * 0.1, 8.0 + rank as f64 * 0.2),
        };
        models.push(LeaderboardModel {
            canonical_id: cid.clone(),
            display_name: format!("Demo Model {rank:02}"),
            provider: provider.to_string(),
            composite_rank: Some(rank as u32),
            composite_score: Some(98.0 - rank as f64 * 0.5),
            pillars_covered: 3,
            pillar_scores,
            appearances: 5,
            scores,
            ranks,
            economics: LeaderboardEconomics {
                input_usd_1m: if rank == 50 { None } else { Some(inp) },
                output_usd_1m: if rank == 50 { None } else { Some(out) },
                input_price_source: Some("rank_agent".to_string()),
                output_price_source: Some("rank_agent".to_string()),
                tokens_per_sec: Some(96.5),
                best_sub_usd_1m: Some(0.02),
                best_sub_plan: Some("Demo Pro".to_string()),
                ..Default::default()
            },
        });
    }

    LeaderboardSnapshot {
        generated_at: Some("2026-12-03T10:03:58+00:00".to_string()),
        fetched_at_unix: 1_764_756_238,
        ranked_total: total_ranked,
        model_total: 490,
        top_models: models,
        stale_sources: vec![ManifestSource {
            id: "livebench".to_string(),
            name: "LiveBench 2.0".to_string(),
            name_zh: "LiveBench 2.0".to_string(),
            status: "stale".to_string(),
            ..Default::default()
        }],
        origin: DataOrigin::RemoteProxy,
        using_stale_cache: false,
        last_error: None,
    }
}

#[gpui_kit::test]
async fn right_dock_leaderboards_renders_chart_and_strict_top50_with_interactions(
    cx: &mut TestAppContext,
) {
    let shell = boot_ui_harness(cx);
    let win = cx.windows()[0];
    let mut vcx = VisualTestContext::from_window(win, cx);
    vcx.simulate_resize(gpui_kit::size(px(1400.0), px(880.0)));
    vcx.update(|_, cx| {
        cx.set_global(I18nState {
            locale: Locale::ZhCn,
        });
        ShellActions::open_dock_tab(DockTabKind::Inspector, cx);
    });
    settle(&mut vcx);

    // 1. 通过 Dock 顶栏快捷按钮一键切换到「模型榜单」标签页。
    let quick_btn = vcx
        .debug_bounds("dock-quick-leaderboards")
        .expect("右侧 Dock 顶栏应显示模型榜单快捷入口");
    vcx.simulate_click(quick_btn.center(), Modifiers::default());
    settle(&mut vcx);

    vcx.read(|cx| {
        let su = cx.global::<ShellUiHandle>().0.read(cx);
        assert!(su.dock_open);
        assert_eq!(su.active_tab_id, "tab-leaderboards");
    });

    // 2. 注入 54 个正式模型，界面严格截取前 50 名，折线图仅绘入前 50 名中有完整定价的 49 个模型。
    let lb = vcx.read(|cx| shell.read(cx).dock.read(cx).leaderboards.clone());
    vcx.update(|_, cx| {
        lb.update(cx, |v, cx| v.set_snapshot_for_test(sample_snapshot(54), cx));
    });
    settle(&mut vcx);

    assert!(vcx.debug_bounds("lb-cost-chart-card").is_some());
    assert!(vcx.debug_bounds("lb-cost-chart").is_some());
    assert!(vcx.debug_bounds("lb-top50-card").is_some());
    assert!(vcx.debug_bounds("lb-row-demo-model-01").is_some());
    assert!(vcx.debug_bounds("lb-row-demo-model-50").is_some());
    assert!(
        vcx.debug_bounds("lb-row-demo-model-51").is_none(),
        "综合榜只应显示前 50 名，第 51 名不得出现"
    );
    vcx.read(|cx| {
        let view = lb.read(cx);
        assert_eq!(view.filtered_count(), 50);
        assert_eq!(view.chart_points_count(), 49);
        assert_eq!(
            view.frontier_ids(),
            vec!["demo-model-03".to_string(), "demo-model-01".to_string()]
        );
    });

    // 3. 调整输入/输出比例（75% -> 100%）后，读数与成本模型正常重算。
    vcx.update(|window, cx| {
        lb.update(cx, |v, cx| v.set_input_share_pct(100.0, window, cx));
    });
    settle(&mut vcx);
    assert!(vcx.debug_bounds("lb-ratio-readout").is_some());

    // 4. 点击第 1 名展开支柱与子榜明细，再点击厂商筛选验证过滤。
    let row1 = vcx
        .debug_bounds("lb-row-demo-model-01")
        .expect("第 1 名模型行应可见");
    vcx.simulate_click(row1.center(), Modifiers::default());
    settle(&mut vcx);

    let anthropic_chip = vcx
        .debug_bounds("lb-prov-Anthropic")
        .expect("应渲染 Anthropic 厂商筛选胶囊");
    vcx.simulate_click(anthropic_chip.center(), Modifiers::default());
    settle(&mut vcx);

    assert!(vcx.debug_bounds("lb-row-demo-model-01").is_none());
    assert!(vcx.debug_bounds("lb-row-demo-model-02").is_some());
    vcx.read(|cx| {
        assert_eq!(lb.read(cx).filtered_count(), 17);
    });

    // 5. 切回「全部」并按成本排序，再验证点击最优前沿胶囊与搜索框过滤。
    let all_chip = vcx.debug_bounds("lb-prov-all").expect("全部筛选胶囊");
    vcx.simulate_click(all_chip.center(), Modifiers::default());
    let cost_sort = vcx.debug_bounds("lb-sort-cost").expect("成本排序按钮");
    vcx.simulate_click(cost_sort.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(vcx.debug_bounds("lb-row-demo-model-03").is_some());

    let frontier_chip = vcx
        .debug_bounds("lb-frontier-chip-demo-model-03")
        .expect("最优前沿模型胶囊应可见");
    vcx.simulate_click(frontier_chip.center(), Modifiers::default());
    settle(&mut vcx);
    assert!(
        vcx.debug_bounds("lb-row-detail-demo-model-03").is_some(),
        "点击最优前沿胶囊应同步展开下方榜单对应模型明细"
    );

    // 6. 验证搜索输入框过滤与无匹配空状态，以及命令面板直达模型榜单入口存在。
    let search_input = vcx.read(|cx| lb.read(cx).search_input.clone());
    vcx.update(|window, cx| {
        search_input.update(cx, |inp, cx| inp.set_value("demo-model-01", window, cx));
    });
    settle(&mut vcx);
    vcx.read(|cx| assert_eq!(lb.read(cx).filtered_count(), 1));
    assert!(vcx.debug_bounds("lb-row-demo-model-01").is_some());
    assert!(vcx.debug_bounds("lb-row-demo-model-03").is_none());

    assert!(
        crate::ui::harness::palette_catalog::palette_catalog()
            .iter()
            .any(|item| item.id == "dock.leaderboards")
    );
}
