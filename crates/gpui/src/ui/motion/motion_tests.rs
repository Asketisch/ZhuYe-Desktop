//! 桌面端动效原语纯函数单元测试。

use super::number_ticker::{format_ticker_int, format_ticker_ms, format_ticker_tokens};
use super::{
    ease_out_quart, ease_spring_pop, format_elapsed_secs, stagger_delay_ms, twinkle_cell_alpha,
};

#[test]
fn easing_curves_clamp_and_hit_endpoints() {
    assert!((ease_out_quart(-0.5) - 0.0).abs() < 1e-6);
    assert!((ease_out_quart(0.0) - 0.0).abs() < 1e-6);
    assert!((ease_out_quart(1.0) - 1.0).abs() < 1e-6);
    assert!((ease_out_quart(2.0) - 1.0).abs() < 1e-6);
    assert!(ease_out_quart(0.5) > 0.8);

    assert!((ease_spring_pop(0.0) - 0.0).abs() < 1e-5);
    assert!((ease_spring_pop(1.0) - 1.0).abs() < 1e-5);
    // 轻回弹曲线在中段会略微超过 1.0
    assert!(ease_spring_pop(0.75) > 1.0);
}

#[test]
fn stagger_and_elapsed_formatting() {
    assert_eq!(stagger_delay_ms(0, 35, 280), 0);
    assert_eq!(stagger_delay_ms(3, 35, 280), 105);
    assert_eq!(stagger_delay_ms(99, 35, 280), 280);

    assert_eq!(format_elapsed_secs(420), "0.4s");
    assert_eq!(format_elapsed_secs(9_500), "9.5s");
    assert_eq!(format_elapsed_secs(12_800), "12s");
}

#[test]
fn ticker_formatting_and_twinkle_bounds() {
    assert_eq!(format_ticker_int(0), "0");
    assert_eq!(format_ticker_int(999), "999");
    assert_eq!(format_ticker_int(1234567), "1,234,567");
    assert_eq!(format_ticker_tokens(450), "450");
    assert_eq!(format_ticker_tokens(12_450), "12.4K");
    assert_eq!(format_ticker_tokens(2_345_000), "2.35M");
    assert_eq!(format_ticker_ms(85), "85ms");
    assert_eq!(format_ticker_ms(1_420), "1.42s");

    for r in 0..3 {
        for c in 0..3 {
            let a = twinkle_cell_alpha(r, c, 0.37);
            assert!((0.22..=1.0).contains(&a));
        }
    }
}
