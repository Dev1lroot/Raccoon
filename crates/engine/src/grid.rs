// SPDX-License-Identifier: AGPL-3.0-or-later
//! CSS Grid values: track lists, areas and item placement, and their
//! parsers. Layout lives in `layout/grid.rs`.

use crate::css::{Cv, Token};
use crate::values::Len;

/// One side of a track sizing function.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Breadth {
    Len(Len),
    /// `<n>fr` (only valid as a maximum; as a minimum it means auto).
    Fr(f32),
    Auto,
    MinContent,
    MaxContent,
}

/// A track sizing function: `minmax(min, max)`, or a single breadth (both
/// sides), or `fit-content(limit)` (min auto, max min(max-content, limit)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Track {
    pub min: Breadth,
    pub max: Breadth,
    pub fit: Option<Len>,
}

impl Track {
    pub const AUTO: Track = Track { min: Breadth::Auto, max: Breadth::Auto, fit: None };

    pub fn single(b: Breadth) -> Track {
        match b {
            // A bare flexible size is minmax(auto, <flex>).
            Breadth::Fr(_) => Track { min: Breadth::Auto, max: b, fit: None },
            _ => Track { min: b, max: b, fit: None },
        }
    }
}

/// `repeat(auto-fill | auto-fit, ...)` inside a track list.
#[derive(Debug, Clone, PartialEq)]
pub struct AutoRepeat {
    /// Index in `TrackList::tracks` where the repetitions go.
    pub at: usize,
    pub fit: bool,
    pub tracks: Vec<Track>,
    /// Line names inside the repeat: `tracks.len() + 1` entries.
    pub names: Vec<Vec<String>>,
}

/// A `grid-template-columns` / `-rows` value.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackList {
    pub tracks: Vec<Track>,
    /// Names of each line: `tracks.len() + 1` entries.
    pub names: Vec<Vec<String>>,
    pub auto_repeat: Option<AutoRepeat>,
    /// `subgrid`: the tracks are those of the grid around it, `names` are
    /// further names for their lines.
    pub subgrid: bool,
}

impl TrackList {
    /// Expand the auto repetition `count` times: (tracks, names per line).
    /// With an auto repetition, `names` holds `tracks.len() + 2` lines:
    /// `names[at]` is the line where it starts, `names[at + 1]` where it ends.
    pub fn expand(&self, count: usize) -> (Vec<Track>, Vec<Vec<String>>) {
        let Some(r) = &self.auto_repeat else { return (self.tracks.clone(), self.names.clone()) };
        let mut tracks = self.tracks[..r.at].to_vec();
        let mut names: Vec<Vec<String>> = self.names[..r.at].to_vec();
        let mut cur = self.names[r.at].clone();
        for _ in 0..count {
            cur.extend(r.names[0].iter().cloned());
            names.push(std::mem::take(&mut cur));
            for (k, t) in r.tracks.iter().enumerate() {
                tracks.push(*t);
                if k + 1 < r.tracks.len() {
                    names.push(r.names[k + 1].clone());
                }
            }
            cur = r.names.last().cloned().unwrap_or_default();
        }
        cur.extend(self.names[r.at + 1].iter().cloned());
        names.push(cur);
        tracks.extend_from_slice(&self.tracks[r.at..]);
        names.extend(self.names[r.at + 2..].iter().cloned());
        (tracks, names)
    }
}

/// One end of an item's placement (`grid-column-start` etc.).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Line {
    #[default]
    Auto,
    /// `<integer> [<name>]` (the nth line, or nth line with that name).
    Nth(i32, Option<String>),
    /// `span <n> [<name>]`.
    Span(u32, Option<String>),
    /// A bare `<custom-ident>`: an area or a named line.
    Name(String),
}

fn breadth(c: &Cv, len: &dyn Fn(&Cv) -> Option<Len>) -> Option<Breadth> {
    match c {
        Cv::T(Token::Dimension(v, u)) if u.eq_ignore_ascii_case("fr") => Some(Breadth::Fr(v.max(0.0))),
        _ => match c.ident().map(|s| s.to_ascii_lowercase()).as_deref() {
            Some("auto") => Some(Breadth::Auto),
            Some("min-content") => Some(Breadth::MinContent),
            Some("max-content") => Some(Breadth::MaxContent),
            Some(_) => None,
            None => len(c).map(Breadth::Len),
        },
    }
}

fn track(c: &Cv, len: &dyn Fn(&Cv) -> Option<Len>) -> Option<Track> {
    match c {
        Cv::Func(f, args) if f.eq_ignore_ascii_case("minmax") => {
            let parts = split_commas(args);
            let a = parts.first().and_then(|p| p.first()).and_then(|c| breadth(c, len))?;
            let b = parts.get(1).and_then(|p| p.first()).and_then(|c| breadth(c, len))?;
            // A flexible minimum is invalid; treat as auto.
            let a = if matches!(a, Breadth::Fr(_)) { Breadth::Auto } else { a };
            Some(Track { min: a, max: b, fit: None })
        }
        Cv::Func(f, args) if f.eq_ignore_ascii_case("fit-content") => {
            let l = args.iter().find(|a| !a.is_ws()).and_then(|a| len(a))?;
            Some(Track { min: Breadth::Auto, max: Breadth::MaxContent, fit: Some(l) })
        }
        _ => breadth(c, len).map(Track::single),
    }
}

/// Arguments split at top-level commas, whitespace dropped.
fn split_commas(args: &[Cv]) -> Vec<Vec<&Cv>> {
    let mut out = vec![Vec::new()];
    for a in args {
        match a {
            Cv::T(Token::Comma) => out.push(Vec::new()),
            _ if a.is_ws() => {}
            _ => out.last_mut().unwrap().push(a),
        }
    }
    out
}

fn names_of(block: &[Cv]) -> Vec<String> {
    block.iter().filter_map(|c| c.ident()).map(|s| s.to_owned()).collect()
}

/// Parse a track list (`grid-template-columns` / `-rows`). `None` for
/// `none` or anything we cannot use (masonry, invalid).
pub fn parse_track_list(v: &[Cv], len: &dyn Fn(&Cv) -> Option<Len>) -> Option<TrackList> {
    let toks: Vec<&Cv> = v.iter().filter(|c| !c.is_ws()).collect();
    if toks.is_empty() || toks.len() == 1 && toks[0].ident().map_or(false, |i| i.eq_ignore_ascii_case("none")) {
        return None;
    }
    if toks[0].ident().is_some_and(|i| i.eq_ignore_ascii_case("subgrid")) {
        // (Not repeat() of names.)
        let names = toks[1..].iter().map(|c| if let Cv::Block('[', inner) = c { names_of(inner) } else { Vec::new() }).collect();
        return Some(TrackList { names, subgrid: true, ..TrackList::default() });
    }
    let mut tl = TrackList { names: vec![Vec::new()], ..TrackList::default() };
    for c in toks {
        match c {
            Cv::Block('[', inner) => tl.names.last_mut().unwrap().extend(names_of(inner)),
            Cv::Func(f, args) if f.eq_ignore_ascii_case("repeat") => {
                let parts = split_commas(args);
                let count_tok = parts.first()?.first()?;
                // The repeated list is everything after the first comma.
                let first_comma = args.iter().position(|a| matches!(a, Cv::T(Token::Comma)))?;
                let inner = parse_track_list(&args[first_comma + 1..], len)?;
                if inner.auto_repeat.is_some() || inner.tracks.is_empty() {
                    return None;
                }
                match count_tok {
                    Cv::T(Token::Number(n)) => {
                        let n = (*n as usize).clamp(1, 1000);
                        for _ in 0..n {
                            // Names on the boundary merge with the line there.
                            tl.names.last_mut().unwrap().extend(inner.names[0].iter().cloned());
                            for (k, t) in inner.tracks.iter().enumerate() {
                                tl.tracks.push(*t);
                                tl.names.push(inner.names[k + 1].clone());
                            }
                        }
                    }
                    _ => {
                        let kind = count_tok.ident()?.to_ascii_lowercase();
                        if !matches!(kind.as_str(), "auto-fill" | "auto-fit") || tl.auto_repeat.is_some() {
                            return None;
                        }
                        tl.auto_repeat = Some(AutoRepeat { at: tl.tracks.len(), fit: kind == "auto-fit", tracks: inner.tracks, names: inner.names });
                        tl.names.push(Vec::new());
                    }
                }
            }
            _ => {
                tl.tracks.push(track(c, len)?);
                tl.names.push(Vec::new());
            }
        }
    }
    if tl.tracks.is_empty() && tl.auto_repeat.is_none() {
        return None;
    }
    Some(tl)
}

/// `grid-auto-columns` / `-rows`: a list of tracks (cycled).
pub fn parse_auto_tracks(v: &[Cv], len: &dyn Fn(&Cv) -> Option<Len>) -> Option<Vec<Track>> {
    let ts: Option<Vec<Track>> = v.iter().filter(|c| !c.is_ws()).map(|c| track(c, len)).collect();
    ts.filter(|t| !t.is_empty())
}

/// `grid-template-areas`: rows of cell names ("." for none). None if the
/// rows are ragged or an area is not a rectangle.
pub fn parse_areas(v: &[Cv]) -> Option<Vec<Vec<String>>> {
    let mut rows = Vec::new();
    for c in v {
        if let Cv::T(Token::Str(s)) = c {
            rows.push(area_row(s));
        }
    }
    if rows.is_empty() || rows.iter().any(|r| r.len() != rows[0].len() || r.is_empty()) {
        return None;
    }
    Some(rows)
}

fn area_row(s: &str) -> Vec<String> {
    // Runs of dots are one null cell token.
    let mut out = Vec::new();
    for w in s.split_whitespace() {
        let mut cur = String::new();
        let mut dots = false;
        for ch in w.chars() {
            if ch == '.' {
                if !dots && !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
                dots = true;
            } else {
                if dots {
                    out.push(".".to_owned());
                    dots = false;
                }
                cur.push(ch);
            }
        }
        if dots {
            out.push(".".to_owned());
        } else if !cur.is_empty() {
            out.push(cur);
        }
    }
    out
}

/// The rectangle (row0, col0, row1, col1), 0-based and end-exclusive, of
/// each named area.
pub fn area_rects(rows: &[Vec<String>]) -> Vec<(String, usize, usize, usize, usize)> {
    let mut out: Vec<(String, usize, usize, usize, usize)> = Vec::new();
    for (r, row) in rows.iter().enumerate() {
        for (c, name) in row.iter().enumerate() {
            if name == "." {
                continue;
            }
            match out.iter_mut().find(|a| &a.0 == name) {
                Some(a) => {
                    a.1 = a.1.min(r);
                    a.2 = a.2.min(c);
                    a.3 = a.3.max(r + 1);
                    a.4 = a.4.max(c + 1);
                }
                None => out.push((name.clone(), r, c, r + 1, c + 1)),
            }
        }
    }
    out
}

/// One placement value (`grid-column-start` and friends).
pub fn parse_line(v: &[Cv]) -> Line {
    let toks: Vec<&Cv> = v.iter().filter(|c| !c.is_ws()).collect();
    let mut span = false;
    let mut n: Option<i32> = None;
    let mut name: Option<String> = None;
    for c in &toks {
        match c {
            Cv::T(Token::Number(x)) => n = Some(*x as i32),
            _ => match c.ident() {
                Some(i) if i.eq_ignore_ascii_case("span") => span = true,
                Some(i) if i.eq_ignore_ascii_case("auto") => return Line::Auto,
                Some(i) => name = Some(i.to_owned()),
                None => return Line::Auto,
            },
        }
    }
    if span {
        return Line::Span(n.unwrap_or(1).max(1) as u32, name);
    }
    match (n, name) {
        (Some(0), _) => Line::Auto,
        (Some(n), name) => Line::Nth(n, name),
        (None, Some(name)) => Line::Name(name),
        (None, None) => Line::Auto,
    }
}

/// Split a `a / b / c` value at its slashes.
pub fn split_slashes(v: &[Cv]) -> Vec<Vec<Cv>> {
    let mut out = vec![Vec::new()];
    for c in v {
        if matches!(c, Cv::T(Token::Delim('/'))) {
            out.push(Vec::new());
        } else {
            out.last_mut().unwrap().push(c.clone());
        }
    }
    out
}

/// The `grid-template` shorthand with areas: `"a a" 40px "b c" auto / 1fr 2fr`.
/// Returns (areas, rows track list tokens, columns tokens).
pub fn split_template_with_areas(v: &[Cv]) -> Option<(Vec<Cv>, Vec<Cv>, Vec<Cv>)> {
    if !v.iter().any(|c| matches!(c, Cv::T(Token::Str(_)))) {
        return None;
    }
    let parts = split_slashes(v);
    let (rows_part, cols) = match parts.len() {
        1 => (parts[0].clone(), Vec::new()),
        2 => (parts[0].clone(), parts[1].clone()),
        _ => return None,
    };
    let mut areas = Vec::new();
    let mut rows: Vec<Cv> = Vec::new();
    let mut pending_size = false;
    for c in rows_part.iter().filter(|c| !c.is_ws()) {
        match c {
            Cv::T(Token::Str(_)) => {
                if pending_size {
                    rows.push(Cv::T(Token::Ident("auto".into())));
                    rows.push(Cv::T(Token::Whitespace));
                }
                areas.push(c.clone());
                areas.push(Cv::T(Token::Whitespace));
                pending_size = true;
            }
            Cv::Block('[', _) => {
                rows.push(c.clone());
                rows.push(Cv::T(Token::Whitespace));
            }
            _ => {
                rows.push(c.clone());
                rows.push(Cv::T(Token::Whitespace));
                pending_size = false;
            }
        }
    }
    if pending_size {
        rows.push(Cv::T(Token::Ident("auto".into())));
    }
    Some((areas, rows, cols))
}

/// A grid container's template (kept behind one `Arc` in the style, so
/// non-grid elements pay a pointer for all of it).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridTemplate {
    pub columns: Option<TrackList>,
    pub rows: Option<TrackList>,
    pub areas: Option<Vec<Vec<String>>>,
    /// Implicit track sizes (cycled); empty means `auto`.
    pub auto_columns: Vec<Track>,
    pub auto_rows: Vec<Track>,
    /// grid-auto-flow: column (else row), and dense.
    pub flow_column: bool,
    pub dense: bool,
}

/// A grid item's placement: grid-row-start/-end, grid-column-start/-end.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct GridPlace {
    pub row: (Line, Line),
    pub col: (Line, Line),
}
