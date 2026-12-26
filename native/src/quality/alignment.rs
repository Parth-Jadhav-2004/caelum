//! Keep the original cleanup decisions for repeated and reordered words.
//! Match the longest contiguous run, then align the text on either side.
use std::collections::HashMap;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct Block {
    pub old: usize,
    pub new: usize,
    pub len: usize,
}

pub(super) fn blocks(old: &[String], new: &[String], layout: bool) -> Option<Vec<Block>> {
    if old == new {
        return Some(vec![Block {
            old: 0,
            new: 0,
            len: old.len(),
        }]);
    }

    // An adversarial or highly repetitive provider reply can require quadratic
    // work. Exhausting this budget rejects cleanup and preserves the dictation.
    let mut budget = 8_000_000usize;
    let mut index: HashMap<&str, Vec<usize>> = HashMap::new();
    for (pos, token) in new.iter().enumerate() {
        index.entry(token).or_default().push(pos);
    }
    // Layout uses SequenceMatcher's default popularity heuristic. Similarity
    // explicitly disables it so common words still count in the 70% test.
    if layout && new.len() >= 200 {
        index.retain(|_, positions| positions.len() <= new.len() / 100 + 1);
    }

    let mut ends = vec![(0, 0usize); new.len() + 1];
    let mut pending = vec![(0..old.len(), 0..new.len())];
    let mut found = Vec::new();
    while let Some((a, b)) = pending.pop() {
        budget = budget.checked_sub(a.len() + b.len())?;
        let mut best = Block {
            old: a.start,
            new: b.start,
            len: 0,
        };
        ends[b.start..=b.end].fill((0, 0));
        for i in a.clone() {
            let Some(positions) = index.get(old[i].as_str()) else {
                continue;
            };
            let first = positions.partition_point(|&j| j < b.start);
            let last = positions.partition_point(|&j| j < b.end);
            budget = budget.checked_sub(last - first)?;
            // Walk backwards so adjacent equal words only see the previous
            // row. On ties prefer the earliest source, then earliest reply.
            for &j in positions[first..last].iter().rev() {
                let (row, previous) = ends[j];
                let len = if row == i { previous + 1 } else { 1 };
                ends[j + 1] = (i + 1, len);
                let start = (i + 1 - len, j + 1 - len);
                if len > best.len || (len == best.len && start < (best.old, best.new)) {
                    best = Block {
                        old: start.0,
                        new: start.1,
                        len,
                    };
                }
            }
        }

        // Frequent words can extend an anchor, including a common prefix
        // when none of the rarer words matched.
        while best.old > a.start && best.new > b.start && old[best.old - 1] == new[best.new - 1] {
            best.old -= 1;
            best.new -= 1;
            best.len += 1;
        }
        while best.old + best.len < a.end
            && best.new + best.len < b.end
            && old[best.old + best.len] == new[best.new + best.len]
        {
            best.len += 1;
        }
        if best.len == 0 {
            continue;
        }
        found.push(best);
        if a.start < best.old && b.start < best.new {
            pending.push((a.start..best.old, b.start..best.new));
        }
        let (left, right) = (best.old + best.len, best.new + best.len);
        if left < a.end && right < b.end {
            pending.push((left..a.end, right..b.end));
        }
    }
    found.sort_unstable_by_key(|block| block.old);
    // Each anchor already consumed every matching neighbor on both sides
    // before its remaining left and right ranges were searched.
    Some(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefer_earliest_anchor_in_each_ambiguous_subsequence() {
        let words = |s: &str| s.split_whitespace().map(str::to_owned).collect::<Vec<_>>();
        let old = words("a b c d");
        let new = words("c d a b a b");
        assert_eq!(
            blocks(&old, &new, false).unwrap(),
            [Block {
                old: 0,
                new: 2,
                len: 2
            }]
        );
    }

    #[test]
    fn popular_tokens_extend_anchors_without_leaving_adjacent_blocks() {
        let mut old = vec!["and".to_owned(); 205];
        old[100] = "anchor".into();
        let mut new = old.clone();
        new[201] = "or".into();
        let matches = blocks(&old, &new, true).unwrap();
        assert_eq!(
            matches,
            [Block {
                old: 0,
                new: 0,
                len: 201
            }]
        );
    }

    #[test]
    fn never_approve_a_reply_when_the_validation_budget_runs_out() {
        let mut reply = vec!["and".to_owned(); 3000];
        let original = reply.clone();
        reply[100] = "or".to_owned();
        assert!(blocks(&original, &reply, false).is_none());
        assert_eq!(blocks(&original, &original, false).unwrap()[0].len, 3000);
        assert_eq!(blocks(&original, &reply, true).unwrap()[0].len, 100);
    }
}
