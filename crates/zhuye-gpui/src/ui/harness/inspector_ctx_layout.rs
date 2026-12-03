//! 上下文窗口 400 格华夫矩阵分配算法（`cells_of`）。

use super::inspector_ctx_data::{CtxGridCell, CtxPart, CtxWindowData, WAFFLE_CELLS};

/// 采用最大余额法将已用部分分配到 400 格华夫矩阵中，并按格中点映射条目。
pub fn cells_of(data: &CtxWindowData) -> Vec<Option<CtxGridCell>> {
    let scale = data.window_tokens.max(data.used_tokens).max(1) as f64;
    let used_cells = ((data.used_tokens as f64 / scale) * WAFFLE_CELLS as f64)
        .round()
        .clamp(0.0, WAFFLE_CELLS as f64) as usize;

    let parts: Vec<&CtxPart> = data.parts.iter().filter(|p| p.tokens > 0).collect();
    let sum: f64 = parts
        .iter()
        .map(|p| f64::from(p.tokens))
        .sum::<f64>()
        .max(1.0);

    let want: Vec<f64> = parts
        .iter()
        .map(|p| (f64::from(p.tokens) / sum) * used_cells as f64)
        .collect();
    let mut got: Vec<usize> = want.iter().map(|w| (*w as usize).max(1)).collect();
    let total_got: usize = got.iter().sum();
    if total_got < used_cells && !want.is_empty() {
        let mut left = used_cells - total_got;
        let mut order: Vec<(f64, usize)> = want
            .iter()
            .enumerate()
            .map(|(i, w)| (w - w.floor(), i))
            .collect();
        order.sort_by(|a, b| b.0.total_cmp(&a.0));
        let mut j = 0;
        while left > 0 {
            got[order[j % order.len()].1] += 1;
            left -= 1;
            j += 1;
        }
    } else if total_got > used_cells {
        let mut excess = total_got - used_cells;
        for g in got.iter_mut().rev() {
            while excess > 0 && *g > 1 {
                *g -= 1;
                excess -= 1;
            }
        }
    }

    let mut cells = Vec::with_capacity(WAFFLE_CELLS);
    for (pi, part) in parts.iter().enumerate() {
        let mut items = part.items.clone();
        items.sort_by_key(|it| std::cmp::Reverse(it.tokens));
        let isum: f64 = items
            .iter()
            .map(|it| f64::from(it.tokens))
            .sum::<f64>()
            .max(1.0);
        let (mut at, mut acc) = (0usize, 0.0f64);
        for c in 0..got[pi] {
            let mid = ((c as f64 + 0.5) / got[pi] as f64) * isum;
            while at + 1 < items.len() && acc + f64::from(items[at].tokens) < mid {
                acc += f64::from(items[at].tokens);
                at += 1;
            }
            cells.push(Some(CtxGridCell {
                kind: part.kind,
                item_index: at,
            }));
        }
    }
    while cells.len() < WAFFLE_CELLS {
        cells.push(None);
    }
    cells.truncate(WAFFLE_CELLS);
    cells
}
