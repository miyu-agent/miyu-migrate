//! 旧版的压缩在新版里的位置（施工 MG-24）。
//!
//! 旧版压缩一次：可见的轮里最老的一段连同上一份摘要行写成隐藏（`hidden`），另插一行摘要（`is_summary`，正文在
//! `assistant_content`，`seq` 接在最后），留下来的几轮不动，所以它们的 `seq` 比摘要行小。发请求时只带最新的一份可见摘要，后面接
//! 全部没有隐藏的轮。挤出去的轮（`evicted_context.db`）既不在摘要里、也不在请求里。
//!
//! 新版的检查点 `context.compacted {upto, summary}` 替代到第 `upto` 条，后面的照常排在它后面。所以只写最新的那一份可见摘要，替代到
//! 第一条还在请求里的轮之前；检查点本身放在旧版压缩的那个地方。之前的轮照旧在日志里，看得到、搜得到，只是不再发出去。

use super::old::Turn;

/// 最新的一份可见摘要写在哪。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Checkpoint {
    /// 摘要行是第几轮（从 0 数）。
    pub row: usize,
    /// 写在第几轮前面。
    pub before: usize,
    /// 第一条还在请求里的轮是第几轮：替代到它前面为止。一条都没有的是 `None`，替代到检查点前面为止。
    pub kept: Option<usize>,
}

/// 照先后排好的轮里找最新的一份可见摘要。没有的（没压缩过、摘要是空的）是 `None`：不写检查点，上下文满了由新版自己压缩。
pub fn find(turns: &[Turn]) -> Option<Checkpoint> {
    let (row, _) = turns
        .iter()
        .enumerate()
        .filter(|(_, turn)| {
            turn.summary && !turn.hidden && !turn.assistant_content.trim().is_empty()
        })
        .max_by_key(|(_, turn)| turn.seq)?;
    let kept = turns.iter().position(in_context);
    Some(Checkpoint {
        row,
        // 平常摘要行排在留下来的几轮后面；排在它们前面的，等到替代得到的那一条写了再写。
        before: kept.map_or(row, |kept| kept.max(row)),
        kept,
    })
}

/// 旧版发请求时带不带这一轮。
fn in_context(turn: &Turn) -> bool {
    !turn.summary && !turn.hidden && !turn.evicted
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 一轮：`s` 摘要行、`h` 隐藏的、`e` 被挤出的、`x` 作废的摘要行（隐藏的）、`-` 空的摘要行，别的是还在请求里的。
    fn turns(shape: &str) -> Vec<Turn> {
        shape
            .chars()
            .enumerate()
            .map(|(n, kind)| Turn {
                seq: n as i64 + 1,
                summary: matches!(kind, 's' | 'x' | '-'),
                hidden: matches!(kind, 'h' | 'x'),
                evicted: kind == 'e',
                assistant_content: match kind {
                    '-' => " ".to_string(),
                    _ => "字".to_string(),
                },
                ..Turn::default()
            })
            .collect()
    }

    fn at(shape: &str) -> Option<(usize, usize, Option<usize>)> {
        find(&turns(shape)).map(|found| (found.row, found.before, found.kept))
    }

    #[test]
    fn the_latest_visible_summary_replaces_what_the_old_version_folded() {
        assert_eq!(at("hhkksk"), Some((4, 4, Some(2))), "留下来的在摘要行前面");
        assert_eq!(at("ehxhksk"), Some((5, 5, Some(4))), "作废的摘要不算");
        assert_eq!(at("hskk"), Some((1, 2, Some(2))), "一条都没留下来的");
        assert_eq!(at("hhs"), Some((2, 2, None)), "压缩以后没再说过");
        assert_eq!(at("ks"), Some((1, 1, Some(0))));
    }

    #[test]
    fn sessions_without_a_usable_summary_get_no_checkpoint() {
        assert_eq!(at("kk"), None);
        assert_eq!(at("ek"), None);
        assert_eq!(at("hxk"), None);
        assert_eq!(at("h-k"), None);
    }
}
