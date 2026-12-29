// SPDX-License-Identifier: AGPL-3.0-or-later
//! The user's proxies, pools of them and chains, kept in `proxies.conf`
//! next to the settings. Which one is used is a setting: `proxy_custom` is
//! a way such as `socks5://host:port > pool Home`.

use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use raccoon_net::route;

#[derive(Debug, Clone, PartialEq)]
pub enum Hop {
    /// An address, as `route::parse` gives it.
    Proxy(String),
    Pool(String),
}

impl Hop {
    fn read(s: &str) -> Hop {
        let s = s.trim();
        match s.strip_prefix("pool ") {
            Some(n) => Hop::Pool(n.trim().to_owned()),
            None => Hop::Proxy(route::parse(s, None).map_or_else(|_| s.to_owned(), |u| u.to_string())),
        }
    }
}

impl fmt::Display for Hop {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Hop::Proxy(p) => f.write_str(p),
            Hop::Pool(n) => write!(f, "pool {n}"),
        }
    }
}

/// The hops of a way, as the settings have it.
pub fn read_way(s: &str) -> Vec<Hop> {
    s.split(" > ").filter(|h| !h.trim().is_empty()).map(Hop::read).collect()
}

pub fn write_way(way: &[Hop]) -> String {
    way.iter().map(Hop::to_string).collect::<Vec<_>>().join(" > ")
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pool {
    pub name: String,
    pub proxies: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Proxies {
    /// Those in no pool.
    pub single: Vec<String>,
    pub pools: Vec<Pool>,
    pub chains: Vec<Vec<Hop>>,
}

/// A name that can stand in the file and in a way.
pub fn pool_name(s: &str) -> String {
    let s: String = s.chars().map(|c| if c.is_control() || matches!(c, '[' | ']' | '>') { ' ' } else { c }).take(40).collect();
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Proxies {
    fn read(text: &str) -> Proxies {
        enum In {
            Single,
            Pool(usize),
            Chain,
        }
        let (mut p, mut at) = (Proxies::default(), In::Single);
        for line in text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if let Some(h) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')).filter(|h| *h == "proxies" || *h == "chain" || h.starts_with("pool ")) {
                at = match h.strip_prefix("pool ").map(pool_name) {
                    Some(n) => In::Pool(p.pool_at(&n)),
                    None if h == "chain" => {
                        p.chains.push(Vec::new());
                        In::Chain
                    }
                    None => In::Single,
                };
                continue;
            }
            let list = match at {
                In::Chain => {
                    p.chains.last_mut().unwrap().push(Hop::read(line));
                    continue;
                }
                In::Single => &mut p.single,
                In::Pool(i) => &mut p.pools[i].proxies,
            };
            // People may write into the file what their provider gives them.
            match route::parse(line, Some("socks5")) {
                Ok(u) if !list.iter().any(|x| x == u.as_str()) => list.push(u.to_string()),
                Ok(_) => {}
                Err(e) => eprintln!("raccoon: proxies.conf: {e}"),
            }
        }
        p
    }

    fn write(&self) -> String {
        let mut out = "# Proxies of Raccoon, also changed in its proxy panel\n[proxies]\n".to_owned();
        for p in &self.single {
            out += &format!("{p}\n");
        }
        for p in &self.pools {
            out += &format!("\n[pool {}]\n", p.name);
            for p in &p.proxies {
                out += &format!("{p}\n");
            }
        }
        for c in &self.chains {
            out += "\n[chain]\n";
            for h in c {
                out += &format!("{h}\n");
            }
        }
        out
    }

    pub fn pool(&self, name: &str) -> Option<&Pool> {
        self.pools.iter().find(|p| p.name == name)
    }

    /// The place of the pool with this name, which is made if it is new.
    pub fn pool_at(&mut self, name: &str) -> usize {
        self.pools.iter().position(|p| p.name == name).unwrap_or_else(|| {
            self.pools.push(Pool { name: name.to_owned(), proxies: Vec::new() });
            self.pools.len() - 1
        })
    }

    /// The addresses a hop stands for.
    pub fn members<'a>(&'a self, h: &'a Hop) -> &'a [String] {
        match h {
            Hop::Proxy(p) => std::slice::from_ref(p),
            Hop::Pool(n) => self.pool(n).map_or(&[], |p| &p.proxies),
        }
    }

    /// The way in the words of `route::set`.
    pub fn resolve(&self, way: &[Hop]) -> Result<String, String> {
        if way.is_empty() {
            return Err("no proxy is chosen".into());
        }
        let mut out = Vec::new();
        for h in way {
            let m = self.members(h);
            match h {
                Hop::Pool(n) if self.pool(n).is_none() => return Err(format!("there is no pool of proxies \"{n}\"")),
                Hop::Pool(n) if m.is_empty() => return Err(format!("the pool of proxies \"{n}\" is empty")),
                Hop::Proxy(p) => drop(route::parse(p, None)?),
                _ => {}
            }
            out.push(m.join("|"));
        }
        Ok(out.join(" "))
    }

    /// Every proxy, with the hops it is reached through when it is checked:
    /// one that stands only further back in chains is not to learn this
    /// computer's address.
    pub fn to_check(&self) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> = Vec::new();
        let near = |p: &String| self.chains.iter().filter_map(|c| c.first()).any(|h| self.members(h).contains(p));
        let all = self.single.iter().chain(self.pools.iter().flat_map(|p| &p.proxies)).chain(self.chains.iter().flatten().flat_map(|h| self.members(h)));
        let mut seen = std::collections::HashSet::new();
        for p in all.filter(|p| seen.insert(p.as_str())) {
            let before = self.chains.iter().filter(|_| !near(p)).find_map(|c| {
                let i = c.iter().position(|h| self.members(h).contains(p))?;
                self.resolve(&c[..i]).ok()
            });
            out.push((p.clone(), before.unwrap_or_default()));
        }
        out
    }
}

fn all() -> MutexGuard<'static, Arc<Proxies>> {
    static P: OnceLock<Mutex<Arc<Proxies>>> = OnceLock::new();
    P.get_or_init(|| {
        let text = crate::settings::config_dir().and_then(|d| std::fs::read_to_string(d.join("proxies.conf")).ok());
        Mutex::new(Arc::new(text.map_or_else(Default::default, |t| Proxies::read(&t))))
    })
    .lock()
    .unwrap_or_else(|e| e.into_inner())
}

pub fn get() -> Arc<Proxies> {
    all().clone()
}

/// Change the lists and save them.
pub fn change(f: impl FnOnce(&mut Proxies)) -> Result<(), String> {
    let mut a = all();
    let mut p = (**a).clone();
    f(&mut p);
    if p == **a {
        return Ok(());
    }
    *a = Arc::new(p);
    let dir = crate::settings::config_dir().ok_or("no config directory")?;
    crate::settings::write_private(&dir.join("proxies.conf"), &a.write())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lists() {
        let text = "1.2.3.4:5\n[pool My  home]\nhttp://u:p@a:81\nnonsense\nhttp://u:p@a:81\n[pool Far]\nsocks4://b:1\n[chain]\nsocks5://1.2.3.4:5\npool Far\n[proxies]\nsocks5://[::2]:7";
        let p = Proxies::read(text);
        assert_eq!(p.single, ["socks5://1.2.3.4:5", "socks5://[::2]:7"]);
        assert_eq!((p.pools[0].name.as_str(), p.pools[0].proxies.len()), ("My home", 1));
        assert_eq!(p.chains, [vec![Hop::Proxy("socks5://1.2.3.4:5".into()), Hop::Pool("Far".into())]]);
        assert_eq!(Proxies::read(&p.write()), p);
        let way = write_way(&p.chains[0]);
        assert_eq!(way, "socks5://1.2.3.4:5 > pool Far");
        assert_eq!(read_way(&way), p.chains[0]);
        assert_eq!(p.resolve(&p.chains[0]).unwrap(), "socks5://1.2.3.4:5 socks4://b:1");
        assert!(p.resolve(&[]).is_err() && p.resolve(&[Hop::Pool("x".into())]).is_err() && p.resolve(&read_way("nonsense")).is_err());
        // What is behind another proxy is checked from there.
        let c = p.to_check();
        assert_eq!(c.len(), 4);
        assert_eq!(c.iter().find(|c| c.0 == "socks4://b:1").unwrap().1, "socks5://1.2.3.4:5");
        assert!(c.iter().filter(|c| c.0 != "socks4://b:1").all(|c| c.1.is_empty()));
    }
}
