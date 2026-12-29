// SPDX-License-Identifier: AGPL-3.0-or-later
//! The proxy panel, below its button in the toolbar: which proxy, pool or
//! chain is used, the lists of them, and which of them work.

use super::*;
use crate::proxies::{self, Hop};
use raccoon_net::route::{self, Health, State};
use std::collections::HashSet;

const GOOD: Color = Color::rgb(0x2e, 0x9e, 0x5b);
/// While the panel is open, the proxies are looked at this often. What was
/// seen less than `FRESH` ago is not looked at again when it opens.
const CHECK_EVERY: Duration = Duration::from_secs(60);
const FRESH: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, PartialEq)]
enum Act {
    /// The settings `proxy` and `proxy_custom`.
    Use(&'static str, String),
    NewChain,
    /// Show a chain's hops and let proxies be added to it, or stop that.
    EditChain(usize),
    DropChain(usize),
    HopUp(usize, usize),
    DropHop(usize, usize),
    /// Add to the chain that is open.
    Append(Hop),
    Fold(String),
    DropPool(String),
    /// Out of a pool, or out of the list of single ones.
    Drop(Option<String>, String),
    Field(usize),
    Kind(usize),
    Add,
    Check,
}

#[derive(Default)]
pub(super) struct ProxyPanel {
    open: bool,
    scroll: f32,
    over: f32,
    rect: Option<Rect>,
    hits: Vec<(Rect, Act)>,
    /// New addresses, and the pool they go to.
    fields: [TextField; 2],
    /// Of addresses that do not say it, in `route::KINDS`.
    kind: usize,
    chain: Option<usize>,
    unfolded: HashSet<String>,
    /// The pool that is deleted by one more click.
    sure: Option<String>,
    checked: Option<Instant>,
    /// Through which hops each proxy was last checked.
    through: HashMap<String, String>,
    /// What became of the last addresses, and whether that is bad.
    said: Option<(String, bool)>,
}

struct Line {
    /// Chosen or not, for what can be.
    on: Option<bool>,
    dot: Option<Color>,
    label: String,
    note: String,
    indent: f32,
    act: Option<Act>,
    buttons: Vec<(&'static str, Act)>,
}

enum Row {
    Heading(&'static str, Option<(&'static str, Act)>),
    Text(String, Color),
    Line(Line),
    Field(usize, &'static str),
    Kinds,
}

/// "Tor", or host and port.
fn short(p: &str) -> String {
    if let Some(x) = route::PROXIES.iter().find(|x| x.2 == p) {
        return x.1.to_owned();
    }
    match Url::parse(p) {
        // (the port 80 of an http address is left out)
        Ok(u) => format!("{}:{}", u.host_str().unwrap_or(""), u.port_or_known_default().unwrap_or(1080)),
        Err(_) => p.to_owned(),
    }
}

fn hop_name(h: &Hop) -> String {
    match h {
        Hop::Proxy(p) => short(p),
        Hop::Pool(n) => n.clone(),
    }
}

fn way_name(way: &[Hop]) -> String {
    way.iter().map(hop_name).collect::<Vec<_>>().join(" → ")
}

fn look(h: Option<&Health>) -> (Color, String) {
    match h {
        Some(Health { state: Some(State::Online(t)), .. }) => (GOOD, format!("{} ms", t.as_millis())),
        Some(Health { state: Some(State::Offline(why)), .. }) => (theme::DANGER(), format!("offline: {why}")),
        Some(Health { checking: true, .. }) => (theme::DISABLED(), "checking…".into()),
        _ => (theme::DISABLED(), String::new()),
    }
}

/// A pool works if one of its proxies does.
fn look_all(list: &[String]) -> (Color, String) {
    let all: Vec<Option<Health>> = list.iter().map(|p| route::health(p)).collect();
    let state = |h: &Option<Health>| h.as_ref().and_then(|h| h.state.clone());
    let times: Vec<Duration> = all.iter().filter_map(|h| if let Some(State::Online(t)) = state(h) { Some(t) } else { None }).collect();
    if let Some(best) = times.iter().min() {
        return (GOOD, format!("{} of {} online, fastest {} ms", times.len(), list.len(), best.as_millis()));
    }
    let known = all.iter().filter(|h| state(h).is_some()).count();
    match list.len() {
        0 => (theme::DANGER(), "empty".into()),
        n if known == n => (theme::DANGER(), format!("0 of {n} online")),
        1 => (theme::DISABLED(), "1 proxy".into()),
        n => (theme::DISABLED(), format!("{n} proxies")),
    }
}

impl Browser {
    /// The hops in use.
    fn way(&self) -> Vec<Hop> {
        match self.settings.proxy.as_str() {
            "" => Vec::new(),
            "custom" => proxies::read_way(&self.settings.custom_proxy),
            key => route::PROXIES.iter().filter(|x| x.0 == key).map(|x| Hop::Proxy(x.2.into())).collect(),
        }
    }

    pub(super) fn toggle_proxies(&mut self) {
        let p = &mut self.proxies;
        p.open = !p.open;
        p.scroll = 0.0;
        (p.sure, p.said) = (None, None);
        for f in &mut p.fields {
            f.focused = false;
        }
        if self.proxies.open {
            self.close_shield();
            // One that was written into settings.conf gets its place here.
            let way = proxies::read_way(&self.settings.custom_proxy);
            self.change_proxies(|p| match &way[..] {
                [] | [Hop::Pool(_)] => {}
                [Hop::Proxy(x)] => {
                    let known = p.single.iter().chain(p.pools.iter().flat_map(|p| &p.proxies)).any(|y| x == y) || route::PROXIES.iter().any(|y| y.2 == x);
                    if !known && route::parse(x, None).is_ok() {
                        p.single.push(x.clone());
                    }
                }
                _ if p.chains.contains(&way) => {}
                _ => p.chains.push(way),
            });
            self.check_proxies(false);
        }
        self.request_redraw();
    }

    fn close_proxies(&mut self) {
        if std::mem::take(&mut self.proxies.open) {
            for f in &mut self.proxies.fields {
                f.focused = false;
            }
            self.hide_soft_keyboard();
            self.request_redraw();
        }
    }

    fn change_proxies(&mut self, f: impl FnOnce(&mut proxies::Proxies)) {
        if let Err(e) = proxies::change(f) {
            self.toast("The proxies were not saved", &e);
        }
    }

    /// Look which proxies work; unless `all`, only those not seen lately, or
    /// not by the way they are reached now.
    fn check_proxies(&mut self, all: bool) {
        self.proxies.checked = Some(Instant::now());
        let mut list = proxies::get().to_check();
        for (_, _, p) in route::PROXIES {
            if !list.iter().any(|x| x.0 == *p) {
                list.push((p.to_string(), String::new()));
            }
        }
        let through = std::mem::replace(&mut self.proxies.through, list.iter().cloned().collect());
        list.retain(|(p, by)| all || through.get(p) != Some(by) || route::health(p).and_then(|h| h.since).is_none_or(|t| t.elapsed() > FRESH));
        let small = settings::total_memory_mb().is_some_and(|m| m <= settings::SMALL_MACHINE_MB);
        let tell = std::sync::Mutex::new(self.proxy.clone());
        route::check(list, if small { 4 } else { 16 }, move || drop(tell.lock().unwrap_or_else(|e| e.into_inner()).send_event(UserEvent::Proxies)));
    }

    /// When the open panel looks again.
    pub(super) fn proxies_tick(&mut self) -> Option<Instant> {
        if !self.proxies.open {
            return None;
        }
        if self.proxies.checked.is_none_or(|t| t.elapsed() >= CHECK_EVERY) {
            self.check_proxies(true);
        }
        self.proxies.checked.map(|t| t + CHECK_EVERY)
    }

    /// Mouse and keys for the panel; true: consumed.
    pub(super) fn proxies_event(&mut self, event: &WindowEvent) -> bool {
        if !self.proxies.open {
            return false;
        }
        let (x, y) = self.mouse;
        let inside = self.proxies.rect.is_some_and(|r| r.contains(x, y));
        let field = self.proxies.fields.iter().position(|f| f.focused);
        match event {
            WindowEvent::MouseInput { state, button, .. } => {
                if *state == ElementState::Pressed {
                    for f in &mut self.proxies.fields {
                        f.focused = false;
                    }
                    if !inside && !self.proxies_rect().contains(x, y) {
                        self.close_proxies();
                    }
                    if inside {
                        self.address.focused = false;
                        if let Some(Act::Field(i)) = self.proxies_act() {
                            self.focus_proxy_field(i);
                        }
                    }
                } else if inside && *button == MouseButton::Left {
                    if let Some(a) = self.proxies_act() {
                        self.do_proxies(a);
                    }
                }
                self.request_redraw();
                inside
            }
            WindowEvent::MouseWheel { delta, .. } if inside => {
                let dy = match delta {
                    MouseScrollDelta::LineDelta(_, y) => -y * 48.0 * self.scale,
                    MouseScrollDelta::PixelDelta(p) => -(p.y as f32),
                };
                self.proxies.scroll = (self.proxies.scroll + dy).clamp(0.0, self.proxies.over);
                self.request_redraw();
                true
            }
            WindowEvent::CursorMoved { .. } if inside => {
                self.request_redraw();
                true
            }
            WindowEvent::Ime(winit::event::Ime::Commit(s)) if field.is_some() => {
                self.proxies.fields[field.unwrap()].insert(s);
                self.request_redraw();
                true
            }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } if event.state == ElementState::Pressed => {
                if event.logical_key == Key::Named(NamedKey::Escape) {
                    self.close_proxies();
                    return true;
                }
                let Some(i) = field else { return false };
                let ctrl = self.modifiers.control_key() || self.modifiers.super_key();
                match &event.logical_key {
                    Key::Character(c) if ctrl => match c.to_lowercase().as_str() {
                        "a" => self.proxies.fields[i].all_selected = true,
                        // A list has a proxy on each line.
                        "v" => {
                            if let Some(t) = self.paste() {
                                self.proxies.fields[i].insert(t.replace(['\r', '\n', '\t'], " ").trim());
                            }
                        }
                        "c" | "x" => {
                            let t = self.proxies.fields[i].text.clone();
                            self.copy(&t);
                            if c.eq_ignore_ascii_case("x") {
                                self.proxies.fields[i].set("");
                            }
                        }
                        _ => return false,
                    },
                    Key::Named(NamedKey::Tab) if ctrl => return false,
                    Key::Named(NamedKey::Tab) => self.focus_proxy_field(1 - i),
                    Key::Named(NamedKey::Enter) => self.do_proxies(Act::Add),
                    Key::Named(NamedKey::Backspace) => self.proxies.fields[i].backspace(),
                    Key::Named(NamedKey::Delete) => self.proxies.fields[i].delete(),
                    Key::Named(k @ (NamedKey::ArrowLeft | NamedKey::ArrowRight | NamedKey::Home | NamedKey::End)) => self.proxies.fields[i].go(*k),
                    _ => {
                        if let Some(t) = event.text.as_ref().filter(|t| !ctrl && !t.chars().all(char::is_control)) {
                            self.proxies.fields[i].insert(t);
                        }
                    }
                }
                self.request_redraw();
                true
            }
            _ => false,
        }
    }

    fn proxies_act(&self) -> Option<Act> {
        self.proxies.hits.iter().find(|(r, _)| r.contains(self.mouse.0, self.mouse.1)).map(|h| h.1.clone())
    }

    fn focus_proxy_field(&mut self, i: usize) {
        for (k, f) in self.proxies.fields.iter_mut().enumerate() {
            f.focused = k == i;
        }
        self.show_soft_keyboard();
    }

    fn use_proxy(&mut self, key: &str, way: String) {
        self.settings.proxy = key.to_owned();
        if key == "custom" {
            self.settings.custom_proxy = way;
        }
        self.settings.apply_global();
        if let Err(e) = self.settings.save() {
            self.toast("The settings were not saved", &e);
        }
    }

    /// Change the hops of chain `i`; if it is in use, so is what it becomes.
    fn change_chain(&mut self, i: usize, f: impl FnOnce(&mut Vec<Hop>)) {
        let Some(old) = proxies::get().chains.get(i).cloned() else { return };
        let mut new = old.clone();
        f(&mut new);
        let used = !old.is_empty() && self.way() == old;
        if used && new.is_empty() {
            return self.in_use();
        }
        let way = proxies::write_way(&new);
        self.change_proxies(|p| p.chains[i] = new);
        if used {
            self.use_proxy("custom", way);
        }
        self.check_proxies(false);
    }

    /// Nothing that is used is deleted: what should happen then?
    fn in_use(&mut self) {
        self.toast("This is in use", "Choose another proxy, or none, before you delete it.");
    }

    fn do_proxies(&mut self, a: Act) {
        let sure = self.proxies.sure.take();
        let lists = proxies::get();
        match a {
            Act::Use(key, way) => {
                self.use_proxy(key, way);
                self.check_proxies(false);
            }
            Act::NewChain => {
                // An empty one is as good as new.
                let i = lists.chains.iter().position(Vec::is_empty).unwrap_or(lists.chains.len());
                self.change_proxies(|p| {
                    if i == p.chains.len() {
                        p.chains.push(Vec::new());
                    }
                });
                self.proxies.chain = Some(i);
            }
            Act::EditChain(i) => self.proxies.chain = if self.proxies.chain == Some(i) { None } else { Some(i) },
            Act::DropChain(i) => {
                let Some(c) = lists.chains.get(i) else { return };
                if !c.is_empty() && self.way() == *c {
                    return self.in_use();
                }
                self.change_proxies(|p| drop(p.chains.remove(i)));
                self.proxies.chain = match self.proxies.chain {
                    Some(k) if k > i => Some(k - 1),
                    Some(k) if k == i => None,
                    k => k,
                };
            }
            Act::HopUp(i, k) => self.change_chain(i, |c| c.swap(k - 1, k)),
            Act::DropHop(i, k) => self.change_chain(i, |c| drop(c.remove(k))),
            Act::Append(h) => {
                let Some(i) = self.proxies.chain else { return };
                // The same one twice in a row leads to itself.
                if lists.chains.get(i).is_some_and(|c| c.last() == Some(&h)) {
                    return;
                }
                self.change_chain(i, |c| c.push(h));
            }
            Act::Fold(n) => {
                if !self.proxies.unfolded.remove(&n) {
                    // What is added next most likely belongs here.
                    self.proxies.fields[1].set(&n);
                    self.proxies.unfolded.insert(n);
                }
            }
            Act::DropPool(n) => {
                let h = Hop::Pool(n.clone());
                if self.way().contains(&h) || lists.chains.iter().any(|c| c.contains(&h)) {
                    self.toast("This pool is in use", "Choose another proxy and take the pool out of the chains before you delete it.");
                } else if sure.as_ref() == Some(&n) || lists.pool(&n).is_some_and(|p| p.proxies.is_empty()) {
                    self.change_proxies(|p| p.pools.retain(|p| p.name != n));
                } else {
                    self.proxies.sure = Some(n);
                }
            }
            Act::Drop(pool, x) => {
                if pool.is_none() && self.way() == [Hop::Proxy(x.clone())] {
                    return self.in_use();
                }
                self.change_proxies(|p| match pool {
                    Some(n) => p.pools.iter_mut().filter(|p| p.name == n).for_each(|p| p.proxies.retain(|y| *y != x)),
                    None => p.single.retain(|y| *y != x),
                });
                self.pools_changed();
            }
            Act::Field(_) => {}
            Act::Kind(k) => self.proxies.kind = k,
            Act::Add => self.add_proxies(),
            Act::Check => self.check_proxies(true),
        }
        self.request_redraw();
    }

    /// The way in use may lead through a pool that is another one now.
    fn pools_changed(&mut self) {
        if self.way().iter().any(|h| matches!(h, Hop::Pool(_))) {
            self.settings.apply_global();
        }
    }

    fn add_proxies(&mut self) {
        let kind = route::KINDS[self.proxies.kind].0;
        let text = self.proxies.fields[0].text.clone();
        let (mut good, mut bad, mut why) = (Vec::new(), Vec::new(), String::new());
        for w in text.split_whitespace().map(|w| w.trim_matches([',', ';'])).filter(|w| !w.is_empty()) {
            match route::parse(w, Some(kind)) {
                Ok(u) => good.push(u.to_string()),
                Err(e) => {
                    bad.push(w);
                    why = e;
                }
            }
        }
        let pool = proxies::pool_name(&self.proxies.fields[1].text);
        if good.is_empty() && bad.is_empty() && pool.is_empty() {
            self.proxies.said = Some(("Write or paste the address of a proxy first.".into(), true));
            return;
        }
        let mut new = 0;
        self.change_proxies(|p| {
            // (a name alone makes an empty pool)
            let list = if pool.is_empty() {
                &mut p.single
            } else if good.is_empty() && !bad.is_empty() {
                return;
            } else {
                let i = p.pool_at(&pool);
                &mut p.pools[i].proxies
            };
            let mut have: HashSet<String> = list.iter().cloned().collect();
            for g in good {
                if have.insert(g.clone()) {
                    list.push(g);
                    new += 1;
                }
            }
        });
        self.proxies.said = Some(match bad.len() {
            0 if new == 0 && !text.trim().is_empty() => ("Already in the list.".into(), false),
            0 => (if new == 0 { format!("The pool {pool} is there.") } else { format!("Added {new}.") }, false),
            1 => (if new > 0 { format!("Added {new}, but not this: {why}.") } else { format!("{why}.") }, true),
            n => (format!("Added {new}; {n} were not understood and are still in the field."), true),
        });
        let rest = bad.join(" ");
        self.proxies.fields[0].set(&rest);
        self.pools_changed();
        self.check_proxies(false);
    }

    // --- drawing -------------------------------------------------------------

    /// Two rings, linked; with a dot that tells whether the way in use works.
    pub(super) fn draw_proxies_button(&mut self) {
        let (r, s) = (self.proxies_rect(), self.scale);
        let lit = self.hover == Hit::Proxies || self.proxies.open;
        let bg = if lit { theme::HOVER_ON_TOOLBAR() } else { theme::TOOLBAR() };
        if lit {
            self.scene.rect(r, theme::HOVER(), 16.0 * s);
        }
        let way = self.way();
        let ink = if way.is_empty() { theme::TEXT() } else { theme::ACCENT() };
        let (cx, cy) = (r.x + r.w / 2.0, r.y + r.h / 2.0);
        self.scene.rect(Rect::new(cx - 4.0 * s, cy - s, 8.0 * s, 2.0 * s), ink, 0.0);
        for x in [cx - 5.5 * s, cx + 5.5 * s] {
            self.scene.rect(Rect::new(x - 4.0 * s, cy - 4.0 * s, 8.0 * s, 8.0 * s), ink, 4.0 * s);
            self.scene.rect(Rect::new(x - 2.0 * s, cy - 2.0 * s, 4.0 * s, 4.0 * s), bg, 2.0 * s);
        }
        if !way.is_empty() {
            let (x, y) = (cx + 6.0 * s, cy - 10.0 * s);
            let c = self.way_look(&way).0;
            self.scene.rect(Rect::new(x - s, y - s, 8.0 * s, 8.0 * s), bg, 4.0 * s);
            self.scene.rect(Rect::new(x, y, 6.0 * s, 6.0 * s), c, 3.0 * s);
        }
    }

    /// As good as its worst hop.
    fn way_look(&self, way: &[Hop]) -> (Color, String) {
        let lists = proxies::get();
        let mut out = (GOOD, String::new());
        for h in way {
            let l = match h {
                Hop::Proxy(p) => look(route::health(p).as_ref()),
                Hop::Pool(_) => look_all(lists.members(h)),
            };
            if l.0 == theme::DANGER() {
                return (l.0, format!("{} is offline", hop_name(h)));
            }
            if l.0 != GOOD {
                out = (l.0, String::new());
            }
        }
        // Each hop was timed from here on, so the last has it all.
        match way {
            [Hop::Pool(_)] | [] => out,
            [.., Hop::Proxy(p)] if out.0 == GOOD => look(route::health(p).as_ref()),
            _ => out,
        }
    }

    fn proxies_rows(&self) -> Vec<Row> {
        let p = &self.proxies;
        let lists = proxies::get();
        let way = self.way();
        let used = |w: &[Hop]| way == w;
        let kind = |x: &str| x.split_once("://").and_then(|(s, _)| route::KINDS.iter().find(|k| k.0 == s)).map_or("", |k| k.1);
        let one = |x: &String, pool: Option<&str>| {
            let (c, state) = look(route::health(x).as_ref());
            let h = Hop::Proxy(x.clone());
            let mut buttons = vec![("×", Act::Drop(pool.map(str::to_owned), x.clone()))];
            if p.chain.is_some() {
                buttons.push(("+", Act::Append(h.clone())));
            }
            let note = if state.is_empty() { kind(x).to_owned() } else { format!("{} · {state}", kind(x)) };
            let on = used(std::slice::from_ref(&h));
            Row::Line(Line { on: Some(on), dot: Some(c), label: short(x), note, indent: if pool.is_some() { 22.0 } else { 0.0 }, act: Some(Act::Use("custom", h.to_string())), buttons })
        };
        let mut rows = vec![Row::Line(Line { on: Some(way.is_empty()), dot: None, label: "No proxy".into(), note: String::new(), indent: 0.0, act: Some(Act::Use("", String::new())), buttons: vec![] })];
        for (key, name, x) in route::PROXIES {
            let h = Hop::Proxy(x.to_string());
            let (c, note) = match route::health(x).as_ref() {
                Some(Health { state: Some(State::Offline(_)), .. }) => (theme::DANGER(), "not running, or not connected".into()),
                h => look(h),
            };
            let buttons = if p.chain.is_some() { vec![("+", Act::Append(h.clone()))] } else { vec![] };
            rows.push(Row::Line(Line { on: Some(used(&[h])), dot: Some(c), label: name.to_string(), note, indent: 0.0, act: Some(Act::Use(key, String::new())), buttons }));
        }

        rows.push(Row::Heading("Chains", Some(("New chain", Act::NewChain))));
        if lists.chains.is_empty() {
            rows.push(Row::Text("A chain passes several proxies or pools, one after the other.".into(), theme::MUTED()));
        }
        for (i, c) in lists.chains.iter().enumerate() {
            let open = p.chain == Some(i);
            let (dot, note) = if c.is_empty() { (theme::DISABLED(), String::new()) } else { self.way_look(c) };
            let label = if c.is_empty() { "New chain".into() } else { way_name(c) };
            let act = if c.is_empty() { Act::EditChain(i) } else { Act::Use("custom", proxies::write_way(c)) };
            let buttons = vec![("×", Act::DropChain(i)), (if open { "Done" } else { "Edit" }, Act::EditChain(i))];
            rows.push(Row::Line(Line { on: Some(!c.is_empty() && used(c)), dot: Some(dot), label, note, indent: 0.0, act: Some(act), buttons }));
            if !open {
                continue;
            }
            for (k, h) in c.iter().enumerate() {
                let (dot, note) = match h {
                    Hop::Proxy(x) => look(route::health(x).as_ref()),
                    Hop::Pool(_) => look_all(lists.members(h)),
                };
                let mut buttons = vec![("×", Act::DropHop(i, k))];
                if k > 0 {
                    buttons.push(("↑", Act::HopUp(i, k)));
                }
                rows.push(Row::Line(Line { on: None, dot: Some(dot), label: format!("{}. {}", k + 1, hop_name(h)), note, indent: 22.0, act: None, buttons }));
            }
            rows.push(Row::Text("Press + at a proxy or a pool to add it to the end of this chain.".into(), theme::ACCENT()));
        }

        rows.push(Row::Heading("Pools", None));
        if lists.pools.is_empty() {
            rows.push(Row::Text("Of a pool one proxy is used for as long as it works, then the next.".into(), theme::MUTED()));
        }
        for q in &lists.pools {
            let h = Hop::Pool(q.name.clone());
            let (dot, note) = look_all(&q.proxies);
            let open = p.unfolded.contains(&q.name);
            let mut buttons = vec![(if p.sure.as_ref() == Some(&q.name) { "Delete?" } else { "×" }, Act::DropPool(q.name.clone())), (if open { "Hide" } else { "Show" }, Act::Fold(q.name.clone()))];
            if p.chain.is_some() {
                buttons.push(("+", Act::Append(h.clone())));
            }
            rows.push(Row::Line(Line { on: Some(used(std::slice::from_ref(&h))), dot: Some(dot), label: q.name.clone(), note, indent: 0.0, act: Some(Act::Use("custom", h.to_string())), buttons }));
            if open {
                rows.extend(q.proxies.iter().map(|x| one(x, Some(&q.name))));
            }
        }

        rows.push(Row::Heading("Proxies", None));
        rows.extend(lists.single.iter().map(|x| one(x, None)));
        rows.push(Row::Field(0, "host:port, user:password@host:port, or a list"));
        rows.push(Row::Field(1, "Pool to add them to (may be new, or empty)"));
        rows.push(Row::Kinds);
        if let Some((t, bad)) = &p.said {
            rows.push(Row::Text(t.clone(), if *bad { theme::DANGER() } else { theme::MUTED() }));
        }
        rows
    }

    pub(super) fn draw_proxies(&mut self) {
        self.proxies.hits.clear();
        self.proxies.rect = None;
        if !self.proxies.open || self.page_fullscreen {
            return;
        }
        let s = self.scale;
        let (pad, font, small) = (16.0 * s, 14.0 * s, 12.0 * s);
        let (face, bold) = (self.ui_face, self.ui_bold);
        let (lh, line) = (small * 1.55, 30.0 * s);
        let b = self.proxies_rect();
        let left = b.right() - self.s(440.0);
        let w = self.card_place(left, 440.0, 0.0).w;
        let iw = w - 2.0 * pad;
        let mut laid = Vec::new();
        for row in self.proxies_rows() {
            let (lines, h) = match &row {
                Row::Heading(..) => (Vec::new(), 40.0 * s),
                Row::Text(t, _) => {
                    let l = self.wrap(small, t, iw);
                    let h = l.len() as f32 * lh + 6.0 * s;
                    (l, h)
                }
                Row::Line(_) => (Vec::new(), line),
                Row::Field(..) => (Vec::new(), 38.0 * s),
                Row::Kinds => (Vec::new(), 40.0 * s),
            };
            laid.push((row, lines, h));
        }
        let head = 56.0 * s;
        let body = laid.iter().map(|l| l.2).sum::<f32>() + pad;
        let r = self.card_place(left, 440.0, head + body);
        self.proxies.over = (head + body - r.h).max(0.0);
        self.proxies.scroll = self.proxies.scroll.min(self.proxies.over);
        let full = Rect::new(0.0, 0.0, self.size.0 as f32, self.size.1 as f32);
        self.scene.push_clip_rect(full);
        self.card_shadow(r);
        let mut hits = Vec::new();

        // What is used now.
        let way = self.way();
        let bw = 92.0 * s;
        let title = if way.is_empty() { "No proxy".into() } else { format!("Through {}", way_name(&way)) };
        let title = self.ellipsize(bold, font, &title, iw - bw - 10.0 * s);
        self.scene.text(&mut self.fonts, bold, font, r.x + pad, (r.y + 11.0 * s + font).round(), theme::TEXT(), &title);
        let (sub, color) = match route::error() {
            Some(e) => (format!("Nothing is loaded: {e}."), theme::DANGER()),
            None if way.is_empty() => ("Sites are reached directly and see your address.".into(), theme::MUTED()),
            None => {
                let now: Vec<String> = route::current().iter().map(|p| short(p)).collect();
                (if now.is_empty() { "Nothing has been loaded through it yet.".into() } else { format!("Now: {}", now.join(" → ")) }, theme::MUTED())
            }
        };
        let sub = self.ellipsize(face, small, &sub, iw - bw - 10.0 * s);
        self.scene.text(&mut self.fonts, face, small, r.x + pad, (r.y + 31.0 * s + small).round(), color, &sub);
        let c = Rect::new(r.right() - pad - bw, r.y + 13.0 * s, bw, 28.0 * s);
        self.panel_button(c, "Check now", false);
        hits.push((c, Act::Check));

        let view = Rect::new(r.x, r.y + head, r.w, (r.h - head).max(0.0));
        self.scene.push_clip_rect(view);
        let mut y = view.y - self.proxies.scroll;
        let mut inner = Vec::new();
        for (row, lines, h) in laid {
            if y + h < view.y || y > view.bottom() {
                y += h;
                continue;
            }
            let (x, right) = (r.x + pad, r.right() - pad);
            match row {
                Row::Heading(t, button) => {
                    self.scene.rect(Rect::new(x, y + 6.0 * s, iw, s.max(1.0)), theme::BORDER(), 0.0);
                    self.scene.text(&mut self.fonts, bold, small, x, (y + 17.0 * s + small).round(), theme::TEXT(), t);
                    if let Some((label, act)) = button {
                        let w = self.text_width(face, small, label) + 18.0 * s;
                        let b = Rect::new(right - w, y + 12.0 * s, w, 23.0 * s);
                        self.panel_button(b, label, false);
                        inner.push((b, act));
                    }
                }
                Row::Text(_, c) => {
                    for (k, l) in lines.iter().enumerate() {
                        self.scene.text(&mut self.fonts, face, small, x, (y + 2.0 * s + k as f32 * lh + small).round(), c, l);
                    }
                }
                Row::Line(l) => self.draw_proxy_line(Rect::new(x, y, iw, h), l, &mut inner),
                Row::Field(i, hint) => {
                    let b = Rect::new(x, y + 4.0 * s, iw, 30.0 * s);
                    let look = self.proxies.fields[i].look();
                    self.draw_text_field(b, look, hint);
                    inner.push((b, Act::Field(i)));
                }
                Row::Kinds => {
                    let add = Rect::new(right - 80.0 * s, y + 5.0 * s, 80.0 * s, 28.0 * s);
                    let mut bx = x;
                    for (k, (_, name)) in route::KINDS.iter().enumerate() {
                        let b = Rect::new(bx, add.y, 68.0 * s, add.h);
                        self.panel_button(b, name, self.proxies.kind == k);
                        inner.push((b, Act::Kind(k)));
                        bx += b.w + 6.0 * s;
                    }
                    self.panel_button(add, "Add", true);
                    inner.push((add, Act::Add));
                }
            }
            y += h;
        }
        if self.proxies.over > 0.0 {
            let th = (view.h * view.h / (view.h + self.proxies.over)).max(20.0 * s);
            let ty = view.y + (view.h - th) * self.proxies.scroll / self.proxies.over;
            self.scene.rect(Rect::new(r.right() - 7.0 * s, ty, 4.0 * s, th), theme::SCROLL_THUMB(), 2.0 * s);
        }
        self.scene.pop_clip_rect();
        self.scene.pop_clip_rect();
        // Only what can be seen can be clicked.
        hits.extend(inner.into_iter().filter_map(|(b, a)| {
            let (t, e) = (b.y.max(view.y), b.bottom().min(view.bottom()));
            (e > t).then_some((Rect::new(b.x, t, b.w, e - t), a))
        }));
        self.proxies.hits = hits;
        self.proxies.rect = Some(r);
    }

    fn draw_proxy_line(&mut self, r: Rect, l: Line, hits: &mut Vec<(Rect, Act)>) {
        let s = self.scale;
        let (font, small, face) = (13.0 * s, 12.0 * s, self.ui_face);
        let over = r.contains(self.mouse.0, self.mouse.1);
        if over && l.act.is_some() {
            self.scene.rect(Rect::new(r.x - 8.0 * s, r.y, r.w + 16.0 * s, r.h), theme::HOVER(), 7.0 * s);
        }
        let mut end = r.right();
        for (label, act) in l.buttons {
            let w = if label.chars().count() == 1 { 24.0 * s } else { self.text_width(face, small, label) + 16.0 * s };
            let b = Rect::new(end - w, r.y + 3.0 * s, w, r.h - 6.0 * s);
            self.panel_button(b, label, false);
            hits.push((b, act));
            end = b.x - 4.0 * s;
        }
        let mut x = r.x + l.indent * s;
        let cy = r.y + r.h / 2.0;
        if let Some(on) = l.on {
            let d = 14.0 * s;
            self.scene.rect(Rect::new(x, cy - d / 2.0, d, d), if on { theme::ACCENT() } else { theme::DISABLED() }, d / 2.0);
            let i = if on { 5.0 * s } else { d - 3.0 * s };
            self.scene.rect(Rect::new(x + (d - i) / 2.0, cy - i / 2.0, i, i), if on { Color::WHITE } else { theme::TOOLBAR() }, i / 2.0);
            x += d + 8.0 * s;
        }
        if let Some(c) = l.dot {
            self.scene.rect(Rect::new(x, cy - 4.0 * s, 8.0 * s, 8.0 * s), c, 4.0 * s);
            x += 15.0 * s;
        }
        // The name first; what is left is for the note.
        let room = (end - x - 6.0 * s).max(0.0);
        let label = self.ellipsize(face, font, &l.label, room);
        let used = self.text_width(face, font, &label) + 12.0 * s;
        self.scene.text(&mut self.fonts, face, font, x, (cy + font * 0.36).round(), theme::TEXT(), &label);
        if room - used > 30.0 * s && !l.note.is_empty() {
            let note = self.ellipsize(face, small, &l.note, room - used);
            let nw = self.text_width(face, small, &note);
            self.scene.text(&mut self.fonts, face, small, end - 6.0 * s - nw, (cy + small * 0.36).round(), theme::MUTED(), &note);
        }
        if let Some(a) = l.act {
            // The buttons lie over it: the first hit counts.
            hits.push((r, a));
        }
    }

    fn panel_button(&mut self, r: Rect, label: &str, main: bool) {
        let s = self.scale;
        let over = r.contains(self.mouse.0, self.mouse.1);
        self.scene.rect(r, if main { theme::ACCENT() } else { theme::FIELD() }, 7.0 * s);
        if over {
            self.scene.rect(r, theme::HOVER(), 7.0 * s);
        }
        self.icon(r, label, if main { Color::WHITE } else { theme::TEXT() }, 12.5 * s);
    }
}
