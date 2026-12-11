//! The commit graph's layout: which lane each commit sits in and which lines cross its row.
//! A pure function, so it can be tested on fixed histories.

/// One row of the graph. Lines are (lane, colour).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LaneRow {
    pub lane: u32,
    pub colour: u32,
    /// Lines from the top edge into this commit: lanes that were waiting for it.
    pub ins: Vec<(u32, u32)>,
    /// Lines that run straight through: lanes waiting for some other commit.
    pub pass: Vec<(u32, u32)>,
    /// Lines from this commit to the bottom edge: one per parent.
    pub outs: Vec<(u32, u32)>,
}

/// Lay out commits given as (id, parents), children before their parents (git's `--topo-order` or
/// `--date-order`). A lane keeps its column until the commit it waits for arrives; freed columns
/// are reused by the next new lane. A commit's first parent continues its lane and colour; other
/// parents open new lanes with new colours, unless a lane already waits for that parent.
pub fn lanes(commits: &[(String, Vec<String>)]) -> Vec<LaneRow> {
    // Each lane: the commit it waits for and its colour.
    let mut active: Vec<Option<(&str, u32)>> = vec![];
    let mut next_colour = 0u32;
    let mut rows = Vec::with_capacity(commits.len());
    let free = |active: &mut Vec<Option<(&str, u32)>>| -> usize {
        match active.iter().position(Option::is_none) {
            Some(i) => i,
            None => {
                active.push(None);
                active.len() - 1
            }
        }
    };
    for (id, parents) in commits {
        let waiting: Vec<usize> = active
            .iter()
            .enumerate()
            .filter(|(_, l)| matches!(l, Some((want, _)) if *want == id.as_str()))
            .map(|(i, _)| i)
            .collect();
        let pass: Vec<(u32, u32)> = active
            .iter()
            .enumerate()
            .filter(|(i, _)| !waiting.contains(i))
            .filter_map(|(i, l)| l.map(|(_, c)| (i as u32, c)))
            .collect();
        let ins: Vec<(u32, u32)> =
            waiting.iter().filter_map(|&i| active[i].map(|(_, c)| (i as u32, c))).collect();
        let (lane, colour) = match waiting.first() {
            Some(&i) => (i, active[i].map(|(_, c)| c).unwrap_or(0)),
            None => {
                let i = free(&mut active);
                next_colour += 1;
                (i, next_colour - 1)
            }
        };
        for &i in &waiting {
            active[i] = None;
        }
        // Hold this commit's own column while its parents are placed.
        let mut own_taken = false;
        let mut outs: Vec<(u32, u32)> = vec![];
        let mut seen: Vec<&str> = vec![];
        for parent in parents {
            if seen.contains(&parent.as_str()) {
                continue;
            }
            seen.push(parent);
            let already =
                active.iter().position(|l| matches!(l, Some((want, _)) if *want == parent.as_str()));
            if let Some(j) = already {
                outs.push((j as u32, active[j].map(|(_, c)| c).unwrap_or(0)));
            } else if !own_taken {
                active.resize(active.len().max(lane + 1), None);
                active[lane] = Some((parent, colour));
                own_taken = true;
                outs.push((lane as u32, colour));
            } else {
                let k = free(&mut active);
                active[k] = Some((parent, next_colour));
                outs.push((k as u32, next_colour));
                next_colour += 1;
            }
        }
        while matches!(active.last(), Some(None)) {
            active.pop();
        }
        rows.push(LaneRow { lane: lane as u32, colour, ins, pass, outs });
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn history(rows: &[(&str, &[&str])]) -> Vec<(String, Vec<String>)> {
        rows.iter().map(|(id, ps)| (id.to_string(), ps.iter().map(|p| p.to_string()).collect())).collect()
    }
    fn lane_of(rows: &[LaneRow]) -> Vec<u32> {
        rows.iter().map(|r| r.lane).collect()
    }
    /// Every line that leaves a row at the bottom arrives in the next row at the top, in the same
    /// lane and colour: the drawing has no loose ends.
    fn joined(rows: &[LaneRow]) {
        for pair in rows.windows(2) {
            let mut leaving: Vec<(u32, u32)> = pair[0].pass.iter().chain(&pair[0].outs).copied().collect();
            let mut arriving: Vec<(u32, u32)> = pair[1].pass.iter().chain(&pair[1].ins).copied().collect();
            leaving.sort_unstable();
            leaving.dedup();
            arriving.sort_unstable();
            assert_eq!(leaving, arriving, "between {:?} and {:?}", pair[0], pair[1]);
        }
    }

    #[test]
    fn a_linear_history_is_one_lane() {
        let rows = lanes(&history(&[("c", &["b"]), ("b", &["a"]), ("a", &[])]));
        assert_eq!(lane_of(&rows), [0, 0, 0]);
        assert_eq!(rows[0], LaneRow { lane: 0, colour: 0, ins: vec![], pass: vec![], outs: vec![(0, 0)] });
        assert_eq!(
            rows[1],
            LaneRow { lane: 0, colour: 0, ins: vec![(0, 0)], pass: vec![], outs: vec![(0, 0)] }
        );
        assert_eq!(rows[2], LaneRow { lane: 0, colour: 0, ins: vec![(0, 0)], pass: vec![], outs: vec![] });
        joined(&rows);
    }

    #[test]
    fn a_branch_and_its_merge_use_two_lanes() {
        // m merges b1 into the main line a1 - a2.
        let rows = lanes(&history(&[("m", &["a2", "b1"]), ("a2", &["a1"]), ("b1", &["a1"]), ("a1", &[])]));
        assert_eq!(lane_of(&rows), [0, 0, 1, 0]);
        assert_eq!(rows[0].outs, [(0, 0), (1, 1)]);
        assert_eq!(rows[1].pass, [(1, 1)]);
        // The branch's first commit joins the main lane instead of opening a third.
        assert_eq!((rows[2].colour, rows[2].outs.as_slice()), (1, [(0, 0)].as_slice()));
        assert_eq!(rows[2].pass, [(0, 0)]);
        assert_eq!(rows[3].ins, [(0, 0)]);
        joined(&rows);
    }

    #[test]
    fn an_octopus_merge_opens_a_lane_per_extra_parent() {
        let rows = lanes(&history(&[
            ("m", &["a", "b", "c"]),
            ("a", &["r"]),
            ("b", &["r"]),
            ("c", &["r"]),
            ("r", &[]),
        ]));
        assert_eq!(rows[0].outs, [(0, 0), (1, 1), (2, 2)]);
        assert_eq!(lane_of(&rows), [0, 0, 1, 2, 0]);
        assert_eq!(rows[4].ins, [(0, 0)]);
        assert!(rows[4].pass.is_empty());
        joined(&rows);
    }

    #[test]
    fn parallel_branches_each_get_a_lane_and_freed_lanes_are_reused() {
        // Five branches of two commits each on one base, then an older line that starts after
        // they all ended.
        let mut h = vec![];
        for n in 0..5 {
            h.push((format!("t{n}"), vec![format!("u{n}")]));
        }
        for n in 0..5 {
            h.push((format!("u{n}"), vec!["base".to_string()]));
        }
        h.push(("base".to_string(), vec!["old".to_string()]));
        h.push(("side".to_string(), vec!["old".to_string()]));
        h.push(("old".to_string(), vec![]));
        let rows = lanes(&h);
        assert_eq!(lane_of(&rows), [0, 1, 2, 3, 4, 0, 1, 2, 3, 4, 0, 1, 0]);
        // Each branch has its own colour, and all five run side by side.
        assert_eq!(rows.iter().take(5).map(|r| r.colour).collect::<Vec<_>>(), [0, 1, 2, 3, 4]);
        assert_eq!(rows[5].pass.len(), 4);
        // The later branches curve into the first one's lane at the base and free their own.
        assert_eq!(rows[9].outs, [(0, 0)]);
        assert_eq!(rows[10].ins, [(0, 0)]);
        // "side" is new and takes the first free column, not a sixth one.
        assert_eq!((rows[11].lane, rows[11].colour), (1, 5));
        joined(&rows);
    }

    #[test]
    fn a_criss_cross_merge_stays_within_three_lanes() {
        // m1 and m2 both merge a1 and b1, in opposite order; top merges m1 and m2.
        let rows = lanes(&history(&[
            ("top", &["m1", "m2"]),
            ("m1", &["a1", "b1"]),
            ("m2", &["b1", "a1"]),
            ("a1", &["root"]),
            ("b1", &["root"]),
            ("root", &[]),
        ]));
        assert_eq!(lane_of(&rows), [0, 0, 1, 0, 2, 0]);
        // m2 joins the two lanes m1 opened instead of opening more.
        assert_eq!(rows[2].outs, [(2, 2), (0, 0)]);
        assert!(rows.iter().all(|r| r.pass.iter().chain(&r.ins).chain(&r.outs).all(|(l, _)| *l < 3)));
        joined(&rows);
    }

    #[test]
    fn a_repeated_parent_is_drawn_once() {
        let rows = lanes(&history(&[("m", &["a", "a"]), ("a", &[])]));
        assert_eq!(rows[0].outs, [(0, 0)]);
    }
}
