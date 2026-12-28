// SPDX-License-Identifier: AGPL-3.0-or-later
//! CSS Grid layout: explicit and implicit tracks, line/area/auto
//! placement (sparse and dense, row and column flow), intrinsic and
//! flexible track sizing, and item alignment.

use super::*;
use crate::grid::{area_rects, Breadth, GridTemplate, Line, Track};

/// Tracks of the grid around this one, for each axis that is a subgrid.
#[derive(Debug, Clone, Default)]
pub(super) struct Subgrid {
    cols: Option<SubAxis>,
    rows: Option<SubAxis>,
}

#[derive(Debug, Clone)]
struct SubAxis {
    /// The names of the lines, one more than there are tracks.
    names: Vec<Vec<String>>,
    /// The sizes less the edges of this box, once they are known.
    sizes: Option<Vec<f32>>,
    gap: f32,
}

impl SubAxis {
    fn len(&self) -> usize {
        self.names.len() - 1
    }

    /// The gap to use: its own if it has one.
    fn gap(&self, own: f32) -> f32 {
        if own > 0.0 { own } else { self.gap }
    }

    /// Tracks of the sizes `outer`, inside a box with edges `a` and `b`.
    fn resize(&mut self, outer: &[f32], own_gap: f32, a: f32, b: f32) {
        let mut v = outer.to_vec();
        // Its gaps are centred on those of the outer grid.
        let d = (self.gap - self.gap(own_gap)) / 2.0;
        let n = v.len();
        for (i, s) in v.iter_mut().enumerate() {
            *s += if i > 0 { d } else { -a } + if i + 1 < n { d } else { -b };
            *s = s.max(0.0);
        }
        self.sizes = Some(v);
    }
}

/// Where every in-flow item goes, in track indices (end-exclusive).
struct Placement {
    cols: Vec<Track>,
    rows: Vec<Track>,
    /// auto-fit repetitions that hold no item (sized and gapped as 0).
    col_collapsed: Vec<bool>,
    row_collapsed: Vec<bool>,
    /// The names of the explicit lines.
    col_names: Vec<Vec<String>>,
    row_names: Vec<Vec<String>>,
    /// (child index, row start, row end, column start, column end).
    items: Vec<(usize, usize, usize, usize, usize)>,
}

/// One item's contribution to the tracks of an axis.
struct Contribution {
    start: usize,
    end: usize,
    min: f32,
    max: f32,
}

fn track_px(l: Len, base: Option<f32>) -> Option<f32> {
    match base {
        Some(b) => Some(l.resolve(b)),
        None if l.has_pct() => None,
        None => Some(l.px),
    }
}

/// How many times `repeat(auto-fill | auto-fit, ...)` repeats in `avail`.
fn repeat_count(tl: &crate::grid::TrackList, avail: Option<f32>, gap: f32) -> usize {
    let Some(r) = &tl.auto_repeat else { return 0 };
    let Some(avail) = avail else { return 1 };
    let fixed = |t: &Track| -> Option<f32> {
        let max = match t.max {
            Breadth::Len(l) => Some(l.resolve(avail)),
            _ => None,
        };
        let min = match t.min {
            Breadth::Len(l) => Some(l.resolve(avail)),
            _ => None,
        };
        match (min, max) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (a, b) => b.or(a),
        }
    };
    let others: f32 = tl.tracks.iter().map(|t| fixed(t).unwrap_or(0.0)).sum();
    let n_other = tl.tracks.len() as f32;
    let mut rep = 0.0;
    for t in &r.tracks {
        match fixed(t) {
            Some(v) => rep += v,
            None => return 1,
        }
    }
    let per = rep + gap * r.tracks.len() as f32;
    if per <= 0.0 {
        return 1;
    }
    let room = avail - others - gap * (n_other - 1.0);
    ((room / per).floor().max(1.0) as usize).min(1000 / r.tracks.len().max(1))
}

/// Explicit tracks and line names of one axis, auto repetitions expanded.
/// Areas add their `<name>-start` / `<name>-end` lines and may widen it.
fn explicit_axis(
    tl: Option<&crate::grid::TrackList>,
    avail: Option<f32>,
    gap: f32,
    areas: &[(String, usize, usize)],
    sub: Option<&SubAxis>,
) -> (Vec<Track>, Vec<Vec<String>>, Option<(usize, usize)>) {
    if let (Some(tl), Some(sub)) = (tl.filter(|t| t.subgrid), sub) {
        let tracks = match &sub.sizes {
            Some(s) => s.iter().map(|s| Track::single(Breadth::Len(Len::px(*s)))).collect(),
            None => vec![Track::AUTO; sub.len()],
        };
        let mut names = sub.names.clone();
        for (all, own) in names.iter_mut().zip(&tl.names) {
            all.extend(own.iter().cloned());
        }
        let lines = names.len();
        for (name, a, b) in areas.iter().filter(|a| a.2 < lines) {
            names[*a].push(format!("{name}-start"));
            names[*b].push(format!("{name}-end"));
        }
        return (tracks, names, None);
    }
    let (mut tracks, mut names, rep) = match tl.filter(|t| !t.subgrid) {
        Some(tl) => {
            let n = repeat_count(tl, avail, gap);
            let (t, nm) = tl.expand(n);
            let rep = tl.auto_repeat.as_ref().filter(|r| r.fit).map(|r| (r.at, r.at + r.tracks.len() * n));
            (t, nm, rep)
        }
        None => (Vec::new(), vec![Vec::new()], None),
    };
    let need = areas.iter().map(|a| a.2).max().unwrap_or(0);
    while tracks.len() < need {
        tracks.push(Track::AUTO);
        names.push(Vec::new());
    }
    for (name, a, b) in areas {
        names[*a].push(format!("{name}-start"));
        names[*b].push(format!("{name}-end"));
    }
    (tracks, names, rep)
}

/// A placement line, 0-based; None for auto (or a name that is nowhere).
fn resolve_line(l: &Line, names: &[Vec<String>], end_side: bool) -> Option<usize> {
    let count = names.len() as i64; // explicit lines
    let named = |n: &str| -> Vec<usize> { (0..names.len()).filter(|&i| names[i].iter().any(|x| x == n)).collect() };
    match l {
        Line::Nth(n, None) => {
            let i = if *n > 0 { *n as i64 - 1 } else { count + *n as i64 };
            Some(i.max(0) as usize)
        }
        Line::Nth(n, Some(name)) => {
            let m = named(name);
            if *n > 0 {
                let k = *n as usize - 1;
                Some(m.get(k).copied().unwrap_or_else(|| (count as usize - 1) + (k + 1 - m.len())))
            } else {
                let k = (-*n) as usize - 1;
                Some(if k < m.len() { m[m.len() - 1 - k] } else { 0 })
            }
        }
        Line::Name(name) => {
            let side = if end_side { format!("{name}-end") } else { format!("{name}-start") };
            named(&side).first().copied().or_else(|| named(name).first().copied())
        }
        Line::Auto | Line::Span(..) => None,
    }
}

/// (start, span) of an item on one axis; start None means auto.
fn resolve_axis(lines: &(Line, Line), names: &[Vec<String>]) -> (Option<usize>, usize) {
    let span_of = |l: &Line| if let Line::Span(n, _) = l { Some((*n).max(1) as usize) } else { None };
    let a = resolve_line(&lines.0, names, false);
    let b = resolve_line(&lines.1, names, true);
    match (a, b) {
        (Some(a), Some(b)) => {
            if b > a {
                (Some(a), b - a)
            } else if b < a {
                (Some(b), a - b)
            } else {
                (Some(a), 1)
            }
        }
        (Some(a), None) => (Some(a), span_of(&lines.1).unwrap_or(1)),
        (None, Some(b)) => {
            let span = span_of(&lines.0).unwrap_or(1);
            (Some(b.saturating_sub(span)), span.min(b.max(1)))
        }
        (None, None) => (None, span_of(&lines.0).or_else(|| span_of(&lines.1)).unwrap_or(1)),
    }
}

/// Auto-placement. Items are (major start, major span, minor start, minor
/// span), where the minor axis has a fixed `minor_n` tracks (columns in a
/// row flow) and the major axis grows. Fills in every start.
fn auto_place(items: &mut [(Option<usize>, usize, Option<usize>, usize)], minor_n: usize, dense: bool) {
    let mut occ: Vec<Vec<bool>> = Vec::new();
    let fits = |occ: &Vec<Vec<bool>>, ma: usize, ms: usize, mi: usize, mis: usize| -> bool {
        if mi + mis > minor_n {
            return false;
        }
        (ma..ma + ms).all(|r| r >= occ.len() || (mi..mi + mis).all(|c| !occ[r][c]))
    };
    let mark = |occ: &mut Vec<Vec<bool>>, ma: usize, ms: usize, mi: usize, mis: usize| {
        while occ.len() < ma + ms {
            occ.push(vec![false; minor_n]);
        }
        for r in ma..ma + ms {
            for c in mi..(mi + mis).min(minor_n) {
                occ[r][c] = true;
            }
        }
    };
    // 1. Fully definite items.
    for it in items.iter() {
        if let (Some(ma), Some(mi)) = (it.0, it.2) {
            mark(&mut occ, ma, it.1, mi, it.3);
        }
    }
    // 2. Items locked to a major track (a row in row flow).
    let mut row_cursor: std::collections::HashMap<usize, usize> = Default::default();
    for it in items.iter_mut() {
        if let (Some(ma), None) = (it.0, it.2) {
            let from = if dense { 0 } else { *row_cursor.get(&ma).unwrap_or(&0) };
            let mut mi = from;
            while mi + it.3 <= minor_n && !fits(&occ, ma, it.1, mi, it.3) {
                mi += 1;
            }
            if mi + it.3 > minor_n {
                mi = minor_n.saturating_sub(it.3);
            }
            it.2 = Some(mi);
            mark(&mut occ, ma, it.1, mi, it.3);
            row_cursor.insert(ma, mi + it.3);
        }
    }
    // 3. Everything else, in order.
    let (mut cr, mut cc) = (0usize, 0usize);
    for it in items.iter_mut() {
        if it.0.is_some() {
            continue;
        }
        if dense {
            cr = 0;
            cc = 0;
        }
        if let Some(mi) = it.2 {
            if !dense && mi < cc {
                cr += 1;
            }
            cc = mi;
            while !fits(&occ, cr, it.1, mi, it.3) {
                cr += 1;
            }
            it.0 = Some(cr);
            mark(&mut occ, cr, it.1, mi, it.3);
        } else {
            let span = it.3.min(minor_n);
            loop {
                if cc + span > minor_n {
                    cr += 1;
                    cc = 0;
                    continue;
                }
                if fits(&occ, cr, it.1, cc, span) {
                    break;
                }
                cc += 1;
            }
            it.0 = Some(cr);
            it.2 = Some(cc);
            it.3 = span;
            mark(&mut occ, cr, it.1, cc, span);
            cc += span;
        }
    }
}

/// Size the tracks of one axis (CSS Grid §12, simplified): fixed sizes,
/// intrinsic sizes from the items, free space up to the growth limits,
/// flexible tracks, then stretched `auto` tracks.
fn size_tracks(tracks: &[Track], collapsed: &[bool], items: &mut [Contribution], avail: Option<f32>, gap: f32, stretch_auto: bool) -> Vec<f32> {
    let n = tracks.len();
    const INF: f32 = f32::INFINITY;
    let fixed = |b: Breadth| -> Option<f32> {
        if let Breadth::Len(l) = b {
            track_px(l, avail)
        } else {
            None
        }
    };
    let flex = |i: usize| -> Option<f32> { if let Breadth::Fr(f) = tracks[i].max { Some(f) } else { None } };
    let mut base = vec![0.0f32; n];
    let mut limit = vec![INF; n];
    for i in 0..n {
        if collapsed[i] {
            limit[i] = 0.0;
            continue;
        }
        if let Some(v) = fixed(tracks[i].min) {
            base[i] = v;
        }
        if let Some(v) = fixed(tracks[i].max) {
            limit[i] = v;
        }
    }
    // A percentage track against an indefinite size behaves as auto.
    let min_intrinsic = |i: usize| !matches!(tracks[i].min, Breadth::Len(l) if track_px(l, avail).is_some());
    let max_intrinsic = |i: usize| matches!(tracks[i].max, Breadth::Auto | Breadth::MinContent | Breadth::MaxContent) || matches!(tracks[i].max, Breadth::Len(l) if track_px(l, avail).is_none());
    let mut flex_content = vec![0.0f32; n];
    items.sort_by_key(|c| c.end - c.start);
    // Intrinsic growth limits start unset (INF stands for that) and are
    // raised by item contributions.
    let mut lim_set = vec![false; n];
    for c in items.iter() {
        let span = c.end - c.start;
        if span == 0 || c.end > n {
            continue;
        }
        if span == 1 {
            let i = c.start;
            if collapsed[i] {
                continue;
            }
            match tracks[i].min {
                Breadth::MaxContent => base[i] = base[i].max(c.max),
                _ if min_intrinsic(i) => base[i] = base[i].max(c.min),
                _ => {}
            }
            if flex(i).is_some() {
                flex_content[i] = flex_content[i].max(c.max);
            } else if max_intrinsic(i) {
                let want = match (tracks[i].max, tracks[i].fit) {
                    (_, Some(f)) => c.max.min(track_px(f, avail).unwrap_or(f.px)).max(c.min),
                    (Breadth::MinContent, _) => c.min,
                    _ => c.max,
                };
                limit[i] = if lim_set[i] { limit[i].max(want) } else { want };
                lim_set[i] = true;
            }
            continue;
        }
        // Spanning items: spread what the spanned tracks lack.
        let r = c.start..c.end;
        let gaps = gap * (span as f32 - 1.0);
        let have: f32 = r.clone().map(|i| base[i]).sum::<f32>() + gaps;
        let grow: Vec<usize> = r.clone().filter(|&i| !collapsed[i] && min_intrinsic(i)).collect();
        if c.min > have && !grow.is_empty() {
            let each = (c.min - have) / grow.len() as f32;
            for &i in &grow {
                base[i] += each;
            }
        }
        if r.clone().any(|i| flex(i).is_some()) {
            let fl: Vec<usize> = r.clone().filter(|&i| flex(i).is_some()).collect();
            let each = c.max / fl.len() as f32;
            for &i in &fl {
                flex_content[i] = flex_content[i].max(each);
            }
            continue;
        }
        let grow: Vec<usize> = r.clone().filter(|&i| !collapsed[i] && max_intrinsic(i)).collect();
        let have: f32 = r.clone().map(|i| if lim_set[i] || !max_intrinsic(i) { limit[i].min(1e9).max(base[i]) } else { base[i] }).sum::<f32>() + gaps;
        if c.max > have && !grow.is_empty() {
            let each = (c.max - have) / grow.len() as f32;
            for &i in &grow {
                let cur = if lim_set[i] { limit[i] } else { base[i] };
                limit[i] = cur + each;
                lim_set[i] = true;
            }
        }
    }
    for i in 0..n {
        if flex(i).is_some() {
            limit[i] = base[i];
        } else if !limit[i].is_finite() {
            limit[i] = base[i];
        }
        limit[i] = limit[i].max(base[i]);
    }
    let live = (0..n).filter(|&i| !collapsed[i]).count();
    let gaps = gap * (live.max(1) - 1) as f32;
    let has_flex = (0..n).any(|i| flex(i).is_some() && !collapsed[i]);
    match avail {
        None => {
            // Max-content (or min-content) sizing: tracks reach their limits.
            for i in 0..n {
                base[i] = limit[i];
            }
            if has_flex {
                let mut frac: f32 = 0.0;
                for i in 0..n {
                    if let Some(f) = flex(i) {
                        let content = flex_content[i].max(base[i]);
                        frac = frac.max(if f >= 1.0 { content / f } else { content });
                    }
                }
                for i in 0..n {
                    if let Some(f) = flex(i) {
                        base[i] = base[i].max(frac * f);
                    }
                }
            }
        }
        Some(avail) => {
            // Grow non-flexible tracks towards their limits.
            let mut free = avail - base.iter().sum::<f32>() - gaps;
            for _ in 0..8 {
                if free <= 0.01 {
                    break;
                }
                let room: Vec<usize> = (0..n).filter(|&i| flex(i).is_none() && limit[i] > base[i] + 0.01).collect();
                if room.is_empty() {
                    break;
                }
                let each = free / room.len() as f32;
                for &i in &room {
                    let d = each.min(limit[i] - base[i]);
                    base[i] += d;
                    free -= d;
                }
            }
            if has_flex {
                let mut inflexible = vec![false; n];
                loop {
                    let used: f32 = (0..n).filter(|&i| flex(i).is_none() || inflexible[i]).map(|i| base[i]).sum();
                    let left = (avail - gaps - used).max(0.0);
                    let fr_sum: f32 = (0..n).filter(|&i| !inflexible[i] && !collapsed[i]).filter_map(flex).sum();
                    let hyp = left / fr_sum.max(1.0);
                    let mut changed = false;
                    for i in 0..n {
                        if let Some(f) = flex(i) {
                            if !inflexible[i] && base[i] > hyp * f + 0.01 {
                                inflexible[i] = true;
                                changed = true;
                            }
                        }
                    }
                    if !changed {
                        for i in 0..n {
                            if let Some(f) = flex(i) {
                                if !inflexible[i] && !collapsed[i] {
                                    base[i] = base[i].max(hyp * f);
                                }
                            }
                        }
                        break;
                    }
                }
            } else if stretch_auto {
                let free = avail - base.iter().sum::<f32>() - gaps;
                let autos: Vec<usize> = (0..n).filter(|&i| !collapsed[i] && tracks[i].max == Breadth::Auto && tracks[i].fit.is_none()).collect();
                if free > 0.5 && !autos.is_empty() {
                    let each = free / autos.len() as f32;
                    for i in autos {
                        base[i] += each;
                    }
                }
            }
        }
    }
    base
}

/// Start position of every track (`len + 1` entries), collapsed tracks
/// taking no gap.
fn track_positions(sizes: &[f32], collapsed: &[bool], gap: f32, start: f32) -> Vec<f32> {
    let mut out = Vec::with_capacity(sizes.len() + 1);
    let mut x = start;
    let mut any = false;
    for i in 0..sizes.len() {
        if !collapsed[i] {
            if any {
                x += gap;
            }
            any = true;
        }
        out.push(x);
        x += sizes[i];
    }
    out.push(x);
    out
}

/// Size of the area from track `a` to `b` (exclusive), gaps included.
fn span_size(pos: &[f32], sizes: &[f32], a: usize, b: usize) -> f32 {
    if b <= a {
        return 0.0;
    }
    (pos[b - 1] + sizes[b - 1] - pos[a]).max(0.0)
}

impl LayoutBox {
    /// Place the in-flow children on the grid.
    fn grid_placement(&self, avail_w: Option<f32>, avail_h: Option<f32>, col_gap: f32, row_gap: f32) -> Placement {
        let s = &self.style;
        let empty = GridTemplate::default();
        let g: &GridTemplate = s.grid.as_deref().unwrap_or(&empty);
        let rects = g.areas.as_deref().map(area_rects).unwrap_or_default();
        let col_areas: Vec<(String, usize, usize)> = rects.iter().map(|a| (a.0.clone(), a.2, a.4)).collect();
        let row_areas: Vec<(String, usize, usize)> = rects.iter().map(|a| (a.0.clone(), a.1, a.3)).collect();
        let sub_cols = self.sub.as_ref().and_then(|s| s.cols.as_ref());
        let sub_rows = self.sub.as_ref().and_then(|s| s.rows.as_ref());
        let (mut cols, col_names, col_fit) = explicit_axis(g.columns.as_ref(), avail_w, col_gap, &col_areas, sub_cols);
        let (mut rows, row_names, row_fit) = explicit_axis(g.rows.as_ref(), avail_h, row_gap, &row_areas, sub_rows);

        let mut order: Vec<usize> = (0..self.children.len()).filter(|&i| !self.children[i].style.is_out_of_flow()).collect();
        order.sort_by_key(|&i| self.children[i].style.order);
        let none = crate::grid::GridPlace::default();
        let mut tmp: Vec<(Option<usize>, usize, Option<usize>, usize)> = order
            .iter()
            .map(|&i| {
                let p = self.children[i].style.grid_place.as_deref().unwrap_or(&none);
                let (r, rs) = resolve_axis(&p.row, &row_names);
                let (c, cs) = resolve_axis(&p.col, &col_names);
                if g.flow_column {
                    (c, cs, r, rs)
                } else {
                    (r, rs, c, cs)
                }
            })
            .collect();
        let explicit_minor = if g.flow_column { rows.len() } else { cols.len() };
        let minor_n = tmp
            .iter()
            .map(|t| t.2.map_or(t.3, |s| s + t.3))
            .chain(std::iter::once(explicit_minor))
            .max()
            .unwrap_or(1)
            .max(1);
        auto_place(&mut tmp, minor_n, g.dense);
        let mut items: Vec<(usize, usize, usize, usize, usize)> = order
            .iter()
            .zip(&tmp)
            .map(|(&i, t)| {
                let (ma, mi) = (t.0.unwrap_or(0), t.2.unwrap_or(0));
                if g.flow_column {
                    (i, mi, mi + t.3, ma, ma + t.1)
                } else {
                    (i, ma, ma + t.1, mi, mi + t.3)
                }
            })
            .collect();
        // A subgrid has no tracks but those it got.
        if let Some(n) = sub_rows.map(|s| s.len()) {
            for t in &mut items {
                (t.1, t.2) = (t.1.min(n - 1), t.2.min(n));
            }
        }
        if let Some(n) = sub_cols.map(|s| s.len()) {
            for t in &mut items {
                (t.3, t.4) = (t.3.min(n - 1), t.4.min(n));
            }
        }
        // Implicit tracks after the explicit grid.
        let n_cols = items.iter().map(|t| t.4).max().unwrap_or(0).max(cols.len());
        let n_rows = items.iter().map(|t| t.2).max().unwrap_or(0).max(rows.len());
        let implicit = |auto: &[Track], k: usize| if auto.is_empty() { Track::AUTO } else { auto[k % auto.len()] };
        let (ec, er) = (cols.len(), rows.len());
        for k in 0..n_cols - ec {
            cols.push(implicit(&g.auto_columns, k));
        }
        for k in 0..n_rows - er {
            rows.push(implicit(&g.auto_rows, k));
        }
        let collapse = |fit: Option<(usize, usize)>, n: usize, used: &dyn Fn(usize) -> bool| -> Vec<bool> {
            (0..n).map(|i| fit.map_or(false, |(a, b)| i >= a && i < b && !used(i))).collect()
        };
        let col_collapsed = collapse(col_fit, cols.len(), &|i| items.iter().any(|t| t.3 <= i && i < t.4));
        let row_collapsed = collapse(row_fit, rows.len(), &|i| items.iter().any(|t| t.1 <= i && i < t.2));
        Placement { cols, rows, col_collapsed, row_collapsed, col_names, row_names, items }
    }

    /// Placed absolutely, but in an area of the grid?
    pub(super) fn in_grid_area(&self) -> bool {
        let line = |l: &Line| !matches!(l, Line::Auto | Line::Span(..));
        self.style.position == Position::Absolute
            && self.style.grid_place.as_deref().is_some_and(|p| line(&p.row.0) || line(&p.row.1) || line(&p.col.0) || line(&p.col.1))
    }

    /// Tell a child which tracks it is in, if it is a subgrid.
    fn offer_tracks(&mut self, p: &Placement, i: usize, col_gap: f32, row_gap: f32) {
        let Some(&(_, r0, r1, c0, c1)) = p.items.iter().find(|t| t.0 == i) else { return };
        let ch = &mut self.children[i];
        ch.sub = None;
        let Some(g) = ch.style.grid.as_deref().filter(|_| ch.kind == BoxKind::Grid) else { return };
        let axis = |own: &Option<crate::grid::TrackList>, names: &[Vec<String>], a: usize, b: usize, gap: f32| {
            own.as_ref().filter(|t| t.subgrid && b > a)?;
            Some(SubAxis { names: (a..=b).map(|i| names.get(i).cloned().unwrap_or_default()).collect(), sizes: None, gap })
        };
        let s = Subgrid { cols: axis(&g.columns, &p.col_names, c0, c1, col_gap), rows: axis(&g.rows, &p.row_names, r0, r1, row_gap) };
        if s.cols.is_some() || s.rows.is_some() {
            ch.sub = Some(Box::new(s));
        }
    }

    /// What child `i`, in the columns from `c0`, needs of them: a subgrid
    /// asks for each of its items.
    fn column_needs(&mut self, ctx: &mut LayoutCtx, c0: usize, c1: usize, out: &mut Vec<Contribution>) {
        let Some(sub) = self.sub.as_ref().and_then(|s| s.cols.clone()) else {
            let (min, max) = self.intrinsic(ctx);
            out.push(Contribution { start: c0, end: c1, min, max });
            return;
        };
        self.compute_edges(0.0);
        let (l, r) = (self.margin.l + self.border.l + self.padding.l, self.margin.r + self.border.r + self.padding.r);
        let (gap, row_gap) = (sub.gap(self.style.column_gap.px), self.style.row_gap.px);
        let p = self.grid_placement(None, None, gap, row_gap);
        for &(i, _, _, a, b) in &p.items {
            self.offer_tracks(&p, i, gap, row_gap);
            let from = out.len();
            self.children[i].column_needs(ctx, c0 + a, c0 + b, out);
            for c in &mut out[from..] {
                let e = if c.start == c0 { l } else { 0.0 } + if c.end == c1 { r } else { 0.0 };
                c.min += e;
                c.max += e;
            }
        }
        // Its edges count even where nothing is.
        out.push(Contribution { start: c0, end: c0 + 1, min: l, max: l });
        out.push(Contribution { start: c1 - 1, end: c1, min: r, max: r });
    }

    /// The same for rows, after a layout.
    fn row_needs(&self, r0: usize, r1: usize, out: &mut Vec<Contribution>) {
        let Some(sub) = self.sub.as_ref().and_then(|s| s.rows.as_ref()) else {
            let h = self.margin_box().h;
            out.push(Contribution { start: r0, end: r1, min: h, max: h });
            return;
        };
        let (t, b) = (self.margin.t + self.border.t + self.padding.t, self.margin.b + self.border.b + self.padding.b);
        let p = self.grid_placement(Some(self.content.w), None, self.style.column_gap.resolve(self.content.w), sub.gap(self.style.row_gap.px));
        for &(i, a, z, _, _) in &p.items {
            let from = out.len();
            self.children[i].row_needs(r0 + a, r0 + z, out);
            for c in &mut out[from..] {
                let e = if c.start == r0 { t } else { 0.0 } + if c.end == r1 { b } else { 0.0 };
                c.min += e;
                c.max += e;
            }
        }
        out.push(Contribution { start: r0, end: r0 + 1, min: t, max: t });
        out.push(Contribution { start: r1 - 1, end: r1, min: b, max: b });
    }

    /// Min-content and max-content widths of the grid's content box.
    pub(super) fn grid_intrinsic(&mut self, ctx: &mut LayoutCtx) -> (f32, f32) {
        let s = self.style.clone();
        let gap = s.column_gap.px;
        let row_gap = s.row_gap.px;
        let p = self.grid_placement(None, None, gap, row_gap);
        let mut mins = Vec::new();
        let mut maxs = Vec::new();
        for &(i, _, _, c0, c1) in &p.items {
            self.offer_tracks(&p, i, gap, row_gap);
            self.children[i].column_needs(ctx, c0, c1, &mut maxs);
        }
        mins.extend(maxs.iter().map(|c| Contribution { max: c.min, ..*c }));
        let live = p.col_collapsed.iter().filter(|c| !**c).count();
        let gaps = gap * (live.max(1) - 1) as f32;
        let mn: f32 = size_tracks(&p.cols, &p.col_collapsed, &mut mins, None, gap, false).iter().sum::<f32>() + gaps;
        let mx: f32 = size_tracks(&p.cols, &p.col_collapsed, &mut maxs, None, gap, false).iter().sum::<f32>() + gaps;
        (mn, mx.max(mn))
    }

    pub(super) fn layout_grid(&mut self, ctx: &mut LayoutCtx, abs: AbsCb, definite_h: Option<f32>) -> f32 {
        let s = self.style.clone();
        let cw = self.content.w;
        let mut col_gap = s.column_gap.resolve(cw);
        let mut row_gap = definite_h.map_or(s.row_gap.px, |h| s.row_gap.resolve(h));
        if let Some(sub) = &self.sub {
            col_gap = sub.cols.as_ref().map_or(col_gap, |a| a.gap(col_gap));
            row_gap = sub.rows.as_ref().map_or(row_gap, |a| a.gap(row_gap));
        }
        let holds_abs = s.is_positioned();
        let x0 = self.content.x;
        let y0 = self.content.y;
        let mut children = std::mem::take(&mut self.children);
        for ch in children.iter_mut().filter(|c| c.style.is_out_of_flow() && !(holds_abs && c.in_grid_area())) {
            ch.layout_abs(ctx, x0, y0, abs);
        }
        self.children = children;
        let p = self.grid_placement(Some(cw), definite_h, col_gap, row_gap);

        // Columns from the items' min/max-content widths.
        let mut contrib: Vec<Contribution> = Vec::with_capacity(p.items.len());
        for &(i, _, _, c0, c1) in &p.items {
            self.offer_tracks(&p, i, col_gap, row_gap);
            self.children[i].column_needs(ctx, c0, c1, &mut contrib);
        }
        let col_sizes = size_tracks(&p.cols, &p.col_collapsed, &mut contrib, Some(cw), col_gap, s.justify_content_normal);
        let col_pos = track_positions(&col_sizes, &p.col_collapsed, col_gap, x0);

        // Lay every item out at its area's width to learn its height.
        let mut children = std::mem::take(&mut self.children);
        let mut stretch_w = vec![false; children.len()];
        for &(i, _, _, c0, c1) in &p.items {
            let area_w = span_size(&col_pos, &col_sizes, c0, c1);
            let ch = &mut children[i];
            let cs = ch.style.clone();
            let js = if cs.justify_self == Align::Auto { s.justify_items } else { cs.justify_self };
            let auto_margin = cs.margin[1].is_none() || cs.margin[3].is_none();
            let stretch = matches!(js, Align::Auto | Align::Stretch) && !auto_margin && !ch.is_replaced();
            // A subgrid fills its area.
            let stretch = stretch || ch.sub.as_ref().is_some_and(|s| s.cols.is_some());
            stretch_w[i] = stretch;
            ch.compute_edges(area_w);
            let (l, r) = (ch.margin.l + ch.border.l + ch.padding.l, ch.margin.r + ch.border.r + ch.padding.r);
            if let Some(a) = ch.sub.as_mut().and_then(|s| s.cols.as_mut()) {
                a.resize(&col_sizes[c0..c1], cs.column_gap.px, l, r);
            }
            let mode = if stretch || cs.width.is_some() { WidthMode::Fill } else { WidthMode::Shrink };
            ch.layout(ctx, Constraint { x: col_pos[c0], y: y0, cb_w: area_w, cb_h: None, width: mode, height: None }, None, abs);
        }

        // Rows from the item heights.
        let mut rcontrib: Vec<Contribution> = Vec::with_capacity(p.items.len());
        // Items aligned by their baselines: how far each is from its top, and
        // the lowest of each row.
        let mut bases = vec![0.0f32; children.len()];
        let mut lowest = vec![0.0f32; p.rows.len()];
        for &(i, r0, ..) in &p.items {
            let ch = &children[i];
            if (if ch.style.align_self == Align::Auto { s.align_items } else { ch.style.align_self }) == Align::Baseline {
                bases[i] = ch.first_baseline.unwrap_or(ch.border_box().bottom()) - ch.margin_box().y;
                lowest[r0] = lowest[r0].max(bases[i]);
            }
        }
        let shim = |i: usize, r0: usize| if bases[i] > 0.0 { lowest[r0] - bases[i] } else { 0.0 };
        for &(i, r0, r1, _, _) in &p.items {
            let from = rcontrib.len();
            children[i].row_needs(r0, r1, &mut rcontrib);
            for c in &mut rcontrib[from..] {
                c.min += shim(i, r0);
                c.max += shim(i, r0);
            }
        }
        let stretch_rows = matches!(s.align_content, Align::Auto | Align::Stretch);
        let row_sizes = size_tracks(&p.rows, &p.row_collapsed, &mut rcontrib, definite_h, row_gap, stretch_rows);
        let mut row_pos = track_positions(&row_sizes, &p.row_collapsed, row_gap, y0);
        let mut col_pos = col_pos;

        // justify-content / align-content distribute what is left over.
        let distribute = |pos: &mut Vec<f32>, sizes: &[f32], avail: f32, align: Align, normal: bool| {
            let used = pos.last().copied().unwrap_or(0.0) - pos[0];
            let free = avail - used;
            let n = sizes.len();
            if free <= 0.5 || n == 0 || normal {
                return;
            }
            let (lead, between) = match align {
                Align::Center => (free / 2.0, 0.0),
                Align::End => (free, 0.0),
                Align::SpaceBetween if n > 1 => (0.0, free / (n - 1) as f32),
                Align::SpaceAround => (free / n as f32 / 2.0, free / n as f32),
                Align::SpaceEvenly => (free / (n + 1) as f32, free / (n + 1) as f32),
                _ => (0.0, 0.0),
            };
            for (k, p) in pos.iter_mut().enumerate() {
                *p += lead + between * k.min(n.saturating_sub(1)) as f32;
            }
        };
        distribute(&mut col_pos, &col_sizes, cw, s.justify_content, s.justify_content_normal);
        if let Some(h) = definite_h {
            let normal = matches!(s.align_content, Align::Auto | Align::Stretch);
            distribute(&mut row_pos, &row_sizes, h, s.align_content, normal);
        }

        // Final positions, stretching and alignment.
        for &(i, r0, r1, c0, c1) in &p.items {
            let area_x = col_pos[c0];
            let area_w = span_size(&col_pos, &col_sizes, c0, c1);
            let area_y = row_pos[r0];
            let area_h = span_size(&row_pos, &row_sizes, r0, r1);
            let ch = &mut children[i];
            let cs = ch.style.clone();
            let al = if cs.align_self == Align::Auto { s.align_items } else { cs.align_self };
            let v_auto_margin = cs.margin[0].is_none() || cs.margin[2].is_none();
            let stretch_h = matches!(al, Align::Stretch | Align::Auto) && cs.height.is_none() && !v_auto_margin && !ch.is_replaced();
            let pct_h = cs.height.map_or(false, |l| l.has_pct()) || cs.min_height.has_pct() || cs.max_height.map_or(false, |l| l.has_pct());
            let bb = ch.border_box();
            let mb = ch.margin_box();
            let (t, b) = (ch.margin.t + ch.border.t + ch.padding.t, ch.margin.b + ch.border.b + ch.padding.b);
            let rows = ch.sub.as_mut().and_then(|s| s.rows.as_mut());
            let sub_rows = rows.map(|a| a.resize(&row_sizes[r0..r1], cs.row_gap.px, t, b)).is_some();
            if stretch_h || sub_rows {
                // Stretched, but still within min/max-height.
                let edges = ch.padding.v() + ch.border.v();
                let target = ch.clamp_height((area_h - ch.margin.v() - edges).max(0.0), Some(area_h)) + edges;
                if (target - bb.h).abs() > 0.01 || pct_h || sub_rows {
                    let mode = WidthMode::Exact(bb.w);
                    ch.layout(ctx, Constraint { x: mb.x, y: area_y, cb_w: area_w, cb_h: Some(area_h), width: mode, height: Some(target) }, None, abs);
                } else {
                    ch.translate(0.0, area_y - mb.y);
                }
            } else if pct_h {
                ch.layout(ctx, Constraint { x: mb.x, y: area_y, cb_w: area_w, cb_h: Some(area_h), width: WidthMode::Exact(bb.w), height: None }, None, abs);
            } else {
                ch.translate(0.0, area_y - mb.y);
            }
            let mb = ch.margin_box();
            // Vertical alignment (auto margins centre).
            let free_v = area_h - mb.h;
            let dy = if free_v <= 0.0 {
                0.0
            } else if v_auto_margin {
                match (cs.margin[0].is_none(), cs.margin[2].is_none()) {
                    (true, true) => free_v / 2.0,
                    (true, false) => free_v,
                    _ => 0.0,
                }
            } else {
                match al {
                    Align::Center => free_v / 2.0,
                    Align::End => free_v,
                    Align::Baseline => shim(i, r0),
                    _ => 0.0,
                }
            };
            // Horizontal alignment.
            let js = if cs.justify_self == Align::Auto { s.justify_items } else { cs.justify_self };
            let free_h = area_w - mb.w;
            let h_auto = (cs.margin[3].is_none(), cs.margin[1].is_none());
            let dx = if free_h <= 0.0 || stretch_w[i] && cs.width.is_none() {
                0.0
            } else if h_auto.0 || h_auto.1 {
                match h_auto {
                    (true, true) => free_h / 2.0,
                    (true, false) => free_h,
                    _ => 0.0,
                }
            } else {
                match js {
                    Align::Center => free_h / 2.0,
                    Align::End => free_h,
                    _ => 0.0,
                }
            };
            let dx = dx + area_x - mb.x;
            if dx.abs() > 0.001 || dy.abs() > 0.001 {
                ch.translate(dx, dy);
            }
            ch.apply_relative(area_w, Some(area_h));
        }
        let end = row_pos.last().copied().unwrap_or(y0);
        // Absolute children of a positioned grid are placed in their area; a
        // side that is auto is the edge of the padding.
        let h = definite_h.unwrap_or((end - y0).max(0.0));
        let pb = self.padding_box_with_h(h);
        for ch in children.iter_mut().filter(|c| holds_abs && c.in_grid_area()) {
            let place = ch.style.grid_place.clone().unwrap_or_default();
            let side = |lines: &(Line, Line), names: &[Vec<String>], pos: &[f32], sizes: &[f32], edge: (f32, f32)| -> (f32, f32) {
                let n = sizes.len();
                let mut a = resolve_line(&lines.0, names, false).filter(|a| *a <= n);
                let mut b = resolve_line(&lines.1, names, true).filter(|b| *b <= n);
                if let (Some(x), Some(y)) = (a, b) {
                    (a, b) = if x < y { (a, b) } else if y < x { (b, a) } else { (a, None) };
                }
                if let (Some(x), Line::Span(k, _)) = (a, &lines.1) {
                    b = Some((x + *k as usize).min(n));
                }
                let end_of = |i: usize| if i == 0 { pos[0] } else { pos[i - 1] + sizes[i - 1] };
                (a.map_or(edge.0, |i| pos[i]), b.map_or(edge.1, end_of))
            };
            let (x0, x1) = side(&place.col, &p.col_names, &col_pos, &col_sizes, (pb.x, pb.right()));
            let (y0, y1) = side(&place.row, &p.row_names, &row_pos, &row_sizes, (pb.y, pb.bottom()));
            ch.layout_abs(ctx, x0, y0, AbsCb { rect: Rect::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)), definite_h: true });
        }
        self.children = children;
        // A grid's baseline is its first item's.
        if let Some(&(i, ..)) = p.items.iter().min_by_key(|t| (t.1, t.3)) {
            let c = &self.children[i];
            self.first_baseline = c.first_baseline;
            self.last_baseline = c.last_baseline;
        }
        (end - y0).max(0.0)
    }
}
