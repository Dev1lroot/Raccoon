// SPDX-License-Identifier: AGPL-3.0-or-later
//! HTTP/2 (RFC 9113): all requests to a server share one connection. The
//! callers are the loader's threads, which wait; a thread per connection
//! reads. Servers that only know HTTP/1.1 are left to ureq.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Read, Write};
use std::net::{Shutdown, TcpStream};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use url::Url;

use crate::hpack::{Decoder, Encoder};
use crate::isolation::Head;
use crate::{route, tls};

/// What a server may send ahead of the reader, for each answer.
const WINDOW: usize = 1 << 20;
/// The same for all together; given back at once, as each has its own.
const ALL: usize = 8 << 20;
const FRAME: usize = 16_384;
/// Connections without requests are closed after this.
const IDLE: Duration = Duration::from_secs(60);
/// The most header bytes that may come in one piece.
const MAX_BLOCK: usize = 256 * 1024;

const DATA: u8 = 0;
const HEADERS: u8 = 1;
const RST: u8 = 3;
const SETTINGS: u8 = 4;
const PUSH: u8 = 5;
const PING: u8 = 6;
const GOAWAY: u8 = 7;
const WINDOW_UPDATE: u8 = 8;
const CONTINUATION: u8 = 9;

pub(crate) type Body = Box<dyn Read + Send + Sync>;

#[derive(Debug, Clone)]
struct Fail {
    why: String,
    /// The server did not get to it: it may be sent again.
    untouched: bool,
    /// The connection is at fault.
    broken: bool,
    /// The server wants HTTP/1.1 for this.
    old: bool,
}

fn fail(why: impl Into<String>) -> Fail {
    Fail { why: why.into(), untouched: false, broken: false, old: false }
}

#[derive(Default)]
struct Stream {
    head: Option<(u16, Vec<(String, String)>)>,
    data: VecDeque<Vec<u8>>,
    /// Bytes received that the server was not told are used up.
    owed: usize,
    ended: bool,
    failed: Option<Fail>,
    /// How much may be sent.
    window: i64,
}

struct State {
    streams: HashMap<u32, Stream>,
    /// Requests about to become streams.
    opening: usize,
    window: i64,
    initial: i64,
    max_frame: usize,
    max_streams: usize,
    /// No new requests: the server is going away, or the connection broke.
    closed: Option<Fail>,
    /// Bytes of all streams not yet given back.
    owed: usize,
    heard: Instant,
}

enum Io {
    Tls(Box<rustls::ClientConnection>),
    #[cfg_attr(not(test), allow(dead_code))]
    Plain,
}

struct Out {
    io: Io,
    tcp: TcpStream,
    enc: Encoder,
    next: u32,
}

impl Out {
    fn send(&mut self, b: &[u8]) -> io::Result<()> {
        match &mut self.io {
            Io::Plain => self.tcp.write_all(b),
            Io::Tls(c) => {
                for part in b.chunks(FRAME) {
                    c.writer().write_all(part)?;
                    while c.wants_write() {
                        c.write_tls(&mut self.tcp)?;
                    }
                }
                Ok(())
            }
        }
    }
}

/// Locks are taken in this order: `out`, `state`.
struct Conn {
    out: Mutex<Out>,
    state: Mutex<State>,
    news: Condvar,
    tcp: TcpStream,
    /// How long to wait for a server that says nothing.
    patience: Duration,
}

fn frame(out: &mut Vec<u8>, kind: u8, flags: u8, id: u32, payload: &[u8]) {
    out.extend_from_slice(&(payload.len() as u32).to_be_bytes()[1..]);
    out.extend_from_slice(&[kind, flags]);
    out.extend_from_slice(&id.to_be_bytes());
    out.extend_from_slice(payload);
}

fn u32_at(b: &[u8], i: usize) -> u32 {
    u32::from_be_bytes([b[i], b[i + 1], b[i + 2], b[i + 3]])
}

/// The contents of a frame without its padding.
fn unpadded(flags: u8, b: &[u8]) -> Result<&[u8], &'static str> {
    if flags & 8 == 0 {
        return Ok(b);
    }
    let (n, rest) = b.split_first().ok_or("an empty padded frame")?;
    rest.len().checked_sub(*n as usize).map(|n| &rest[..n]).ok_or("too much padding")
}

/// What the reading thread knows.
struct Incoming {
    dec: Decoder,
    /// Headers that go on in the next frame: stream, whether it ends.
    block: Option<(u32, bool, Vec<u8>)>,
}

impl Conn {
    fn start(io: Io, tcp: TcpStream, patience: Duration) -> io::Result<Arc<Conn>> {
        tcp.set_nodelay(true)?;
        tcp.set_write_timeout(Some(patience))?;
        tcp.set_read_timeout(Some(IDLE / 4))?;
        let state = State {
            streams: HashMap::new(),
            opening: 0,
            window: 65_535,
            initial: 65_535,
            max_frame: FRAME,
            max_streams: 100,
            closed: None,
            owed: 0,
            heard: Instant::now(),
        };
        let out = Out { io, tcp: tcp.try_clone()?, enc: Encoder::new(), next: 1 };
        let conn = Arc::new(Conn { out: Mutex::new(out), state: Mutex::new(state), news: Condvar::new(), tcp: tcp.try_clone()?, patience });
        let mut hello = b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n".to_vec();
        let mut s = Vec::new();
        for (k, v) in [(2u16, 0u32), (4, WINDOW as u32), (6, MAX_BLOCK as u32)] {
            s.extend_from_slice(&k.to_be_bytes());
            s.extend_from_slice(&v.to_be_bytes());
        }
        frame(&mut hello, SETTINGS, 0, 0, &s);
        frame(&mut hello, WINDOW_UPDATE, 0, 0, &((ALL - 65_535) as u32).to_be_bytes());
        conn.out().send(&hello)?;
        let c = conn.clone();
        std::thread::Builder::new().name("raccoon-h2".into()).stack_size(256 * 1024).spawn(move || c.read(tcp))?;
        Ok(conn)
    }

    fn out(&self) -> MutexGuard<'_, Out> {
        self.out.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn wait<'a>(&self, s: MutexGuard<'a, State>, d: Duration) -> MutexGuard<'a, State> {
        self.news.wait_timeout(s, d).unwrap_or_else(|e| e.into_inner()).0
    }

    /// It is of no more use to anyone.
    fn broke(&self, why: &str) {
        let f = Fail { broken: true, ..fail(why) };
        let mut s = self.state();
        for st in s.streams.values_mut().filter(|s| !s.ended && s.failed.is_none()) {
            st.failed = Some(f.clone());
        }
        s.closed = Some(f);
        drop(s);
        let _ = self.tcp.shutdown(Shutdown::Both);
        self.news.notify_all();
    }

    fn usable(&self) -> bool {
        self.state().closed.is_none()
    }

    // --- reading ---

    fn read(&self, mut tcp: TcpStream) {
        let mut raw = vec![0u8; FRAME];
        let mut buf: Vec<u8> = Vec::new();
        let mut inc = Incoming { dec: Decoder::new(), block: None };
        // The handshake may have brought the first frames along.
        let mut got: io::Result<usize> = Ok(0);
        let mut quiet = Instant::now();
        let why = loop {
            match got {
                Ok(n) => {
                    if let Err(e) = self.decrypt(&raw[..n], &mut buf) {
                        break e.to_string();
                    }
                    if let Err(e) = self.frames(&mut buf, &mut inc) {
                        let mut bye = Vec::new();
                        frame(&mut bye, GOAWAY, 0, 0, &[0, 0, 0, 0, 0, 0, 0, 1]);
                        let _ = self.out().send(&bye);
                        break format!("HTTP/2: {e}");
                    }
                }
                Err(ref e) if matches!(e.kind(), io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut | io::ErrorKind::Interrupted) => {}
                Err(e) => break e.to_string(),
            }
            {
                let mut s = self.state();
                if !s.streams.is_empty() || s.opening > 0 {
                    quiet = Instant::now();
                } else if s.closed.is_some() || quiet.elapsed() >= IDLE {
                    // Closed under the lock: nobody can start one now.
                    s.closed.get_or_insert(Fail { broken: true, untouched: true, ..fail("closed") });
                    break "closed".into();
                }
            }
            got = tcp.read(&mut raw);
            if matches!(got, Ok(0)) {
                break "the server closed the connection".into();
            }
        };
        self.broke(&why);
    }

    fn decrypt(&self, mut raw: &[u8], buf: &mut Vec<u8>) -> io::Result<()> {
        let mut out = self.out();
        let Out { io, tcp, .. } = &mut *out;
        let Io::Tls(c) = io else {
            buf.extend_from_slice(raw);
            return Ok(());
        };
        loop {
            if !raw.is_empty() {
                c.read_tls(&mut raw)?;
            }
            let more = c.process_new_packets().map_err(io::Error::other)?.plaintext_bytes_to_read();
            let at = buf.len();
            buf.resize(at + more, 0);
            c.reader().read_exact(&mut buf[at..])?;
            if raw.is_empty() {
                break;
            }
        }
        while c.wants_write() {
            c.write_tls(tcp)?;
        }
        Ok(())
    }

    fn frames(&self, buf: &mut Vec<u8>, inc: &mut Incoming) -> Result<(), &'static str> {
        let mut at = 0;
        let mut reply = Vec::new();
        let mut table = None;
        while buf.len() - at >= 9 {
            let h = &buf[at..at + 9];
            let len = u32::from_be_bytes([0, h[0], h[1], h[2]]) as usize;
            if len > FRAME {
                return Err("a frame is too long");
            }
            if buf.len() - at < 9 + len {
                break;
            }
            let (kind, flags, id) = (h[3], h[4], u32_at(h, 5) & 0x7fff_ffff);
            self.frame(kind, flags, id, &buf[at + 9..at + 9 + len], inc, &mut reply, &mut table)?;
            at += 9 + len;
        }
        if at > 0 {
            buf.drain(..at);
            if buf.is_empty() && buf.capacity() > 4 * FRAME {
                *buf = Vec::new();
            }
            self.state().heard = Instant::now();
            self.news.notify_all();
        }
        if !reply.is_empty() {
            let mut out = self.out();
            if let Some(n) = table {
                out.enc.resize(n);
            }
            out.send(&reply).map_err(|_| "cannot answer")?;
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn frame(&self, kind: u8, flags: u8, id: u32, b: &[u8], inc: &mut Incoming, reply: &mut Vec<u8>, table: &mut Option<usize>) -> Result<(), &'static str> {
        if inc.block.as_ref().is_some_and(|x| kind != CONTINUATION || x.0 != id) {
            return Err("headers were interrupted");
        }
        let mut s = self.state();
        let s = &mut *s;
        match kind {
            DATA => {
                let data = unpadded(flags, b)?;
                s.owed += b.len();
                if s.owed >= ALL / 4 {
                    frame(reply, WINDOW_UPDATE, 0, 0, &(s.owed as u32).to_be_bytes());
                    s.owed = 0;
                }
                // Not wanted any more, maybe.
                let Some(st) = s.streams.get_mut(&id) else { return if id == 0 { Err("data for nothing") } else { Ok(()) } };
                if st.ended || st.head.is_none() {
                    return Err("data out of order");
                }
                st.owed += b.len();
                if st.owed > WINDOW {
                    return Err("more data than allowed");
                }
                if !data.is_empty() {
                    st.data.push_back(data.to_vec());
                }
                st.ended = flags & 1 != 0;
            }
            HEADERS => {
                let mut b = unpadded(flags, b)?;
                if flags & 0x20 != 0 {
                    b = b.get(5..).ok_or("short headers")?;
                }
                if id == 0 {
                    return Err("headers for nothing");
                }
                inc.block = Some((id, flags & 1 != 0, b.to_vec()));
                if flags & 4 != 0 {
                    Self::headers(s, inc)?;
                }
            }
            CONTINUATION => {
                let block = &mut inc.block.as_mut().ok_or("a continuation of nothing")?.2;
                block.extend_from_slice(b);
                if block.len() > MAX_BLOCK {
                    return Err("too many headers");
                }
                if flags & 4 != 0 {
                    Self::headers(s, inc)?;
                }
            }
            RST => {
                let code = if b.len() == 4 { u32_at(b, 0) } else { return Err("a broken reset") };
                if let Some(st) = s.streams.get_mut(&id).filter(|s| !s.ended) {
                    match code {
                        // No more of the request is needed; the answer is complete.
                        0 if st.head.is_some() => st.ended = true,
                        _ => st.failed = Some(Fail { untouched: code == 7, old: code == 13, ..fail(format!("the server cancelled the request (HTTP/2 error {code})")) }),
                    }
                }
            }
            SETTINGS if flags & 1 != 0 => {}
            SETTINGS => {
                if b.len() % 6 != 0 || id != 0 {
                    return Err("broken settings");
                }
                for x in b.chunks_exact(6) {
                    let v = u32_at(x, 2);
                    match u16::from_be_bytes([x[0], x[1]]) {
                        1 => *table = Some(v as usize),
                        3 => s.max_streams = v as usize,
                        4 => {
                            if v > i32::MAX as u32 {
                                return Err("too large a window");
                            }
                            let d = v as i64 - s.initial;
                            s.initial = v as i64;
                            s.streams.values_mut().for_each(|s| s.window += d);
                        }
                        5 => s.max_frame = (v as usize).max(FRAME),
                        _ => {}
                    }
                }
                frame(reply, SETTINGS, 1, 0, &[]);
            }
            PUSH => return Err("a push, which was declined"),
            PING if b.len() != 8 => return Err("a broken ping"),
            PING if flags & 1 == 0 => frame(reply, PING, 1, 0, b),
            GOAWAY => {
                let last = if b.len() >= 8 { u32_at(b, 0) & 0x7fff_ffff } else { return Err("a broken goodbye") };
                let f = Fail { untouched: true, broken: true, ..fail("the server closed the connection") };
                for (_, st) in s.streams.iter_mut().filter(|(k, _)| **k > last) {
                    st.failed = Some(f.clone());
                }
                s.closed.get_or_insert(f);
            }
            WINDOW_UPDATE => {
                let n = if b.len() == 4 { (u32_at(b, 0) & 0x7fff_ffff) as i64 } else { return Err("a broken window") };
                let w = if id == 0 { Some(&mut s.window) } else { s.streams.get_mut(&id).map(|s| &mut s.window) };
                if let Some(w) = w {
                    *w += n;
                    if *w > i32::MAX as i64 {
                        return Err("too large a window");
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn headers(s: &mut State, inc: &mut Incoming) -> Result<(), &'static str> {
        let Some((id, end, block)) = inc.block.take() else { return Ok(()) };
        // Also if nobody wants them: the table has to stay in step.
        let all = inc.dec.decode(&block).ok_or("headers cannot be read")?;
        let Some(st) = s.streams.get_mut(&id) else { return Ok(()) };
        if st.head.is_none() {
            let status = all.iter().find(|h| h.0 == ":status").and_then(|h| h.1.parse::<u16>().ok()).ok_or("an answer without a status")?;
            if (100..200).contains(&status) && !end {
                return Ok(());
            }
            let rest = all.into_iter().filter(|h| !h.0.starts_with(':')).map(|(k, v)| (k.to_ascii_lowercase(), v)).collect();
            st.head = Some((status, rest));
        }
        // (Trailers are not used.)
        st.ended |= end;
        Ok(())
    }

    // --- requests ---

    fn request(self: &Arc<Self>, headers: &[(&str, &str)], body: Option<&[u8]>) -> Result<(u16, Vec<(String, String)>, Answer), Fail> {
        let end = Instant::now() + self.patience;
        let timeout = || fail("the server did not answer in time");
        let mut s = self.state();
        loop {
            if let Some(f) = &s.closed {
                return Err(Fail { untouched: true, ..f.clone() });
            }
            if s.streams.len() + s.opening < s.max_streams {
                break;
            }
            let left = end.checked_duration_since(Instant::now()).ok_or_else(timeout)?;
            s = self.wait(s, left);
        }
        s.opening += 1;
        // Silent for a while: it may have been cut off without a word.
        let doubtful = s.streams.is_empty() && s.heard.elapsed() > Duration::from_secs(10);
        drop(s);
        let answer = {
            let mut out = self.out();
            let id = out.next;
            out.next += 2;
            let mut s = self.state();
            s.opening -= 1;
            let window = s.initial;
            s.streams.insert(id, Stream { window, ..Stream::default() });
            if out.next > 1 << 30 {
                s.closed.get_or_insert(Fail { broken: true, untouched: true, ..fail("used up") });
            }
            drop(s);
            let answer = Answer { conn: self.clone(), id, part: Vec::new(), at: 0 };
            let block = out.enc.encode(headers);
            let mut b = Vec::with_capacity(block.len() + 32);
            let mut parts = block.chunks(FRAME).peekable();
            let mut kind = HEADERS;
            while let Some(p) = parts.next() {
                let last = if parts.peek().is_none() { 4 } else { 0 };
                let done = if kind == HEADERS && body.is_none_or(|b| b.is_empty()) { 1 } else { 0 };
                frame(&mut b, kind, last | done, id, p);
                kind = CONTINUATION;
            }
            if doubtful {
                frame(&mut b, PING, 0, 0, b"raccoon?");
            }
            if let Err(e) = out.send(&b) {
                drop(out);
                self.broke(&e.to_string());
                return Err(Fail { untouched: true, broken: true, ..fail(e.to_string()) });
            }
            answer
        };
        if let Some(b) = body.filter(|b| !b.is_empty()) {
            self.send_body(answer.id, b)?;
        }
        let sent = Instant::now();
        let mut s = self.state();
        loop {
            let State { streams, heard, .. } = &mut *s;
            let Some(st) = streams.get_mut(&answer.id) else { return Err(fail("cancelled")) };
            if let Some((status, headers)) = st.head.take() {
                // Taken, but there: data may follow.
                st.head = Some((status, Vec::new()));
                return Ok((status, headers, answer));
            }
            if let Some(f) = &st.failed {
                return Err(f.clone());
            }
            let (wait, silent) = (sent.elapsed(), *heard < sent);
            if silent && (wait > self.patience || doubtful && wait > self.patience / 6) {
                drop(s);
                self.broke("the server does not answer");
                return Err(Fail { broken: true, ..timeout() });
            }
            if wait > self.patience * 2 {
                return Err(timeout());
            }
            s = self.wait(s, Duration::from_secs(1));
        }
    }

    fn send_body(&self, id: u32, mut b: &[u8]) -> Result<(), Fail> {
        let mut moved = Instant::now();
        while !b.is_empty() {
            let mut s = self.state();
            let State { streams, window, max_frame, .. } = &mut *s;
            let Some(st) = streams.get_mut(&id) else { return Ok(()) };
            // Answered already, or not at all.
            if st.ended || st.failed.is_some() {
                return Ok(());
            }
            let n = (*window).min(st.window).clamp(0, (*max_frame).min(FRAME) as i64) as usize;
            let n = n.min(b.len());
            if n == 0 {
                if moved.elapsed() > self.patience {
                    return Err(fail("the server does not take the data"));
                }
                drop(self.wait(s, Duration::from_secs(1)));
                continue;
            }
            *window -= n as i64;
            st.window -= n as i64;
            drop(s);
            let mut f = Vec::with_capacity(n + 9);
            frame(&mut f, DATA, (n == b.len()) as u8, id, &b[..n]);
            let sent = self.out().send(&f);
            if let Err(e) = sent {
                self.broke(&e.to_string());
                return Err(Fail { broken: true, ..fail(e.to_string()) });
            }
            b = &b[n..];
            moved = Instant::now();
        }
        Ok(())
    }
}

/// The body of an answer. Dropped early, the rest is not sent.
struct Answer {
    conn: Arc<Conn>,
    id: u32,
    part: Vec<u8>,
    at: usize,
}

impl Read for Answer {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        if self.at == self.part.len() {
            let start = Instant::now();
            let mut s = self.conn.state();
            let owed = loop {
                let Some(st) = s.streams.get_mut(&self.id) else { return Ok(0) };
                if let Some(p) = st.data.pop_front() {
                    (self.part, self.at) = (p, 0);
                    // What waits here still counts.
                    let used = st.owed - st.data.iter().map(Vec::len).sum::<usize>().min(st.owed);
                    if st.ended || used < WINDOW / 4 {
                        break 0;
                    }
                    st.owed -= used;
                    break used;
                }
                if st.ended {
                    return Ok(0);
                }
                if let Some(f) = &st.failed {
                    return Err(io::Error::other(f.why.clone()));
                }
                if start.elapsed() > self.conn.patience {
                    return Err(io::Error::new(io::ErrorKind::TimedOut, "the server stopped sending"));
                }
                s = self.conn.wait(s, Duration::from_secs(1));
            };
            drop(s);
            if owed > 0 {
                let mut f = Vec::new();
                frame(&mut f, WINDOW_UPDATE, 0, self.id, &(owed as u32).to_be_bytes());
                // If it fails the reader hears of it.
                let _ = self.conn.out().send(&f);
            }
        }
        let n = buf.len().min(self.part.len() - self.at);
        buf[..n].copy_from_slice(&self.part[self.at..self.at + n]);
        self.at += n;
        Ok(n)
    }
}

impl Drop for Answer {
    fn drop(&mut self) {
        let mut s = self.conn.state();
        let st = s.streams.remove(&self.id);
        let open = s.closed.as_ref().is_none_or(|f| f.untouched);
        drop(s);
        self.conn.news.notify_all();
        if open && st.is_some_and(|s| !s.ended && s.failed.is_none()) {
            let mut f = Vec::new();
            frame(&mut f, RST, 0, self.id, &8u32.to_be_bytes());
            let _ = self.conn.out().send(&f);
        }
    }
}

// --- which connection ---

enum Slot {
    /// Someone is connecting.
    Busy,
    /// The server does not know HTTP/2.
    Old,
    Open(Arc<Conn>),
    Failed(String, Instant),
}

type Pool = HashMap<(String, u16), Slot>;

fn pool() -> (MutexGuard<'static, Pool>, &'static Condvar) {
    static P: OnceLock<(Mutex<Pool>, Condvar)> = OnceLock::new();
    let p = P.get_or_init(Default::default);
    (p.0.lock().unwrap_or_else(|e| e.into_inner()), &p.1)
}

/// The way out has changed: use no old connection.
pub(crate) fn forget() {
    pool().0.retain(|_, s| matches!(s, Slot::Old));
}

/// The connection to a server, made if there is none. None: it only speaks
/// HTTP/1.1.
fn connection(host: &str, port: u16) -> Result<Option<Arc<Conn>>, String> {
    let key = (host.to_owned(), port);
    let mut waited = false;
    loop {
        let (mut p, news) = pool();
        match p.get(&key) {
            Some(Slot::Old) => return Ok(None),
            Some(Slot::Open(c)) if c.usable() => return Ok(Some(c.clone())),
            Some(Slot::Failed(e, at)) if waited || at.elapsed() < Duration::from_millis(200) => return Err(e.clone()),
            Some(Slot::Busy) => {
                waited = true;
                drop(news.wait_timeout(p, Duration::from_secs(1)));
                continue;
            }
            _ => {}
        }
        if p.len() > 256 {
            p.retain(|_, s| match s {
                Slot::Open(c) => c.usable(),
                Slot::Busy => true,
                _ => false,
            });
        }
        p.insert(key.clone(), Slot::Busy);
        drop(p);
        let made = connect(host, port);
        let (mut p, news) = pool();
        let slot = match &made {
            Ok(Some(c)) => Slot::Open(c.clone()),
            Ok(None) => Slot::Old,
            Err(e) => Slot::Failed(e.clone(), Instant::now()),
        };
        p.insert(key, slot);
        news.notify_all();
        return made;
    }
}

fn connect(host: &str, port: u16) -> Result<Option<Arc<Conn>>, String> {
    let patience = route::patience(host);
    let mut tcp = route::connect(host, port)?;
    let _ = tcp.set_read_timeout(Some(patience));
    let _ = tcp.set_write_timeout(Some(patience));
    let conn = match tls::handshake(host, &mut tcp) {
        Ok(c) => c,
        Err(e) if tls::is_untrusted(&e) => return Err(e.to_string()),
        // Some old servers stumble over the offer itself.
        Err(_) => return Ok(None),
    };
    if conn.alpn_protocol() != Some(b"h2") {
        return Ok(None);
    }
    Conn::start(Io::Tls(Box::new(conn)), tcp, patience).map(Some).map_err(|e| e.to_string())
}

fn unpack(encoding: &str, r: Answer) -> Option<Body> {
    Some(match encoding {
        "br" => Box::new(brotli_decompressor::Decompressor::new(r, 4096)),
        "gzip" | "x-gzip" => Box::new(flate2::read::MultiGzDecoder::new(r)),
        _ => return None,
    })
}

fn ask(conn: &Arc<Conn>, url: &Url, method: &str, headers: &[(String, String)], body: Option<&[u8]>) -> Result<(Head, Body), Fail> {
    let host = url.host_str().unwrap_or("");
    let authority = url.port().map_or(host.to_owned(), |p| format!("{host}:{p}"));
    let path = url.query().map_or(url.path().to_owned(), |q| format!("{}?{q}", url.path()));
    let names: Vec<String> = headers.iter().map(|h| h.0.to_ascii_lowercase()).collect();
    let mut all = vec![(":method", method), (":authority", &authority), (":scheme", url.scheme()), (":path", &path)];
    all.extend(names.iter().map(String::as_str).zip(headers.iter().map(|h| h.1.trim())));
    all.push(("accept-encoding", "gzip, br"));
    let length = body.map(|b| b.len().to_string());
    all.extend(length.iter().map(|l| ("content-length", l.as_str())));
    let (status, mut headers, answer) = conn.request(&all, body)?;
    let none = method == "HEAD" || matches!(status, 204 | 304);
    let encoding = headers.iter().find(|h| h.0 == "content-encoding").map(|h| h.1.trim().to_ascii_lowercase()).unwrap_or_default();
    let packed = matches!(encoding.as_str(), "br" | "gzip" | "x-gzip");
    if packed && !none {
        headers.retain(|h| h.0 != "content-encoding" && h.0 != "content-length");
    }
    let empty = none || conn.state().streams.get(&answer.id).is_some_and(|s| s.ended && s.data.is_empty());
    let body: Body = if empty {
        Box::new(io::empty())
    } else if packed {
        unpack(&encoding, answer).unwrap_or_else(|| Box::new(io::empty()))
    } else {
        Box::new(answer)
    };
    Ok((Head { url: url.clone(), status, headers }, body))
}

fn enabled() -> bool {
    static E: OnceLock<bool> = OnceLock::new();
    *E.get_or_init(|| std::env::var("RACCOON_HTTP2").map_or(true, |v| v != "0"))
}

/// Send a request, by HTTP/2 if the server knows it. Redirects are not
/// followed, and a status is no error.
pub(crate) fn send(url: &Url, method: &str, headers: &[(String, String)], body: Option<&[u8]>) -> Result<(Head, Body), String> {
    let (agent, key) = route::agent(url)?;
    let token = |b: u8| b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b);
    if let Some((k, _)) = headers.iter().find(|(k, v)| k.is_empty() || !k.bytes().all(token) || v.bytes().any(|b| b < 32 && b != b'\t' || b == 127)) {
        return Err(format!("the header {k:?} is not valid"));
    }
    // Browsers send "Content-Length: 0" on a bodiless POST/PUT; Google's
    // servers answer 411 Length Required without it.
    let body = body.or((method != "GET" && method != "HEAD" && method != "OPTIONS").then_some(&[]));
    if let (true, "https", Some(host)) = (enabled(), url.scheme(), url.host_str()) {
        let port = url.port().unwrap_or(443);
        for again in (0..3).rev() {
            let Some(conn) = connection(host, port)? else { break };
            match ask(&conn, url, method, headers, body) {
                Ok(r) => return Ok(r),
                Err(f) if f.old => {
                    pool().0.insert((host.to_owned(), port), Slot::Old);
                    break;
                }
                Err(f) if again > 0 && (f.untouched || f.broken && matches!(method, "GET" | "HEAD" | "OPTIONS")) => continue,
                Err(f) => return Err(f.why),
            }
        }
    }
    let mut req = agent.request(method, url.as_str());
    if let Some(k) = key {
        req = req.set("Proxy-Authorization", &k);
    }
    for (k, v) in headers {
        req = req.set(k, v);
    }
    let result = match body {
        Some(b) => req.send_bytes(b),
        None => req.call(),
    };
    match result {
        Ok(r) | Err(ureq::Error::Status(_, r)) => Ok((Head::of(&r, url), r.into_reader())),
        Err(e) => {
            if let Some(why) = url.host_str().and_then(route::why) {
                return Err(why);
            }
            // Our own explanation of a bad certificate stands by itself.
            let e = e.to_string();
            Err(e.find("The connection to ").map(|i| e[i..].to_owned()).unwrap_or(e))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    /// The other end, as far as the tests need it.
    struct Server {
        tcp: TcpStream,
        dec: Decoder,
        enc: Encoder,
    }

    impl Server {
        fn frame(&mut self) -> Option<(u8, u8, u32, Vec<u8>)> {
            let mut h = [0; 9];
            self.tcp.read_exact(&mut h).ok()?;
            let mut b = vec![0; u32::from_be_bytes([0, h[0], h[1], h[2]]) as usize];
            self.tcp.read_exact(&mut b).ok()?;
            Some((h[3], h[4], u32_at(&h, 5), b))
        }

        /// The next request: stream, whether it is all, path.
        fn request(&mut self) -> Option<(u32, bool, String)> {
            loop {
                let (kind, flags, id, b) = self.frame()?;
                if kind == HEADERS {
                    let h = self.dec.decode(&b).unwrap();
                    return Some((id, flags & 1 != 0, h.into_iter().find(|h| h.0 == ":path").unwrap().1));
                }
            }
        }

        fn send(&mut self, kind: u8, flags: u8, id: u32, b: &[u8]) {
            let mut f = Vec::new();
            frame(&mut f, kind, flags, id, b);
            let _ = self.tcp.write_all(&f);
        }

        fn answer(&mut self, id: u32, end: bool) {
            let b = self.enc.encode(&[(":status", "200"), ("x-id", &id.to_string())]);
            self.send(HEADERS, 4 | end as u8, id, &b);
        }
    }

    fn pair(serve: impl FnOnce(Server) + Send + 'static) -> Arc<Conn> {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let tcp = TcpStream::connect(l.local_addr().unwrap()).unwrap();
        std::thread::spawn(move || {
            let mut tcp = l.accept().unwrap().0;
            tcp.read_exact(&mut [0; 24]).unwrap();
            serve(Server { tcp, dec: Decoder::new(), enc: Encoder::new() })
        });
        Conn::start(Io::Plain, tcp, Duration::from_secs(5)).unwrap()
    }

    fn get(c: &Arc<Conn>, path: &str, body: Option<&[u8]>) -> Result<Vec<u8>, Fail> {
        let (status, headers, mut a) = c.request(&[(":method", "GET"), (":path", path)], body)?;
        assert_eq!((status, &headers[0].1), (200, &a.id.to_string()));
        let mut v = Vec::new();
        a.read_to_end(&mut v).map_err(|e| fail(e.to_string()))?;
        Ok(v)
    }

    #[test]
    fn requests_share_a_connection() {
        let c = pair(|mut s| {
            s.send(SETTINGS, 0, 0, &[]);
            let a: Vec<_> = (0..3).map(|_| s.request().unwrap()).collect();
            // Answered last first, in pieces that alternate, one padded.
            for r in a.iter().rev() {
                s.send(HEADERS, 4, r.0, &[8, 3, b'1', b'0', b'3']);
                s.answer(r.0, false);
            }
            for r in &a {
                s.send(DATA, 0, r.0, r.2.as_bytes());
            }
            for r in &a {
                s.send(DATA, 1 | 8, r.0, &[2, b'!', 0, 0]);
            }
            while s.frame().is_some() {}
        });
        std::thread::scope(|t| {
            let all: Vec<_> = ["/a", "/b", "/c"].map(|p| (p, t.spawn(|| get(&c, p, None)))).into_iter().collect();
            for (p, h) in all {
                assert_eq!(h.join().unwrap().unwrap(), format!("{p}!").into_bytes());
            }
        });
        assert!(c.state().streams.is_empty());
    }

    #[test]
    fn windows_both_ways() {
        const BIG: usize = 5 << 20;
        let c = pair(|mut s| {
            // Small steps for what is sent to it.
            s.send(SETTINGS, 0, 0, &[0, 4, 0, 0, 0x10, 0]);
            let (id, end, _) = s.request().unwrap();
            assert!(!end);
            let mut got = 0;
            loop {
                let (kind, flags, _, b) = s.frame().unwrap();
                if kind == DATA {
                    got += b.len();
                    let n = (b.len() as u32).to_be_bytes();
                    s.send(WINDOW_UPDATE, 0, id, &n);
                    s.send(WINDOW_UPDATE, 0, 0, &n);
                    if flags & 1 != 0 {
                        break;
                    }
                }
            }
            assert_eq!(got, 200_000);
            s.answer(id, false);
            let (mut room, mut sent) = (WINDOW, 0);
            while sent < BIG {
                while room < FRAME {
                    let f = s.frame().unwrap();
                    if (f.0, f.2) == (WINDOW_UPDATE, id) {
                        room += u32_at(&f.3, 0) as usize;
                    }
                }
                s.send(DATA, (sent + FRAME >= BIG) as u8, id, &[7; FRAME]);
                sent += FRAME;
                room -= FRAME;
            }
            while s.frame().is_some() {}
        });
        assert_eq!(get(&c, "/", Some(&vec![1; 200_000])).unwrap().len(), BIG);
    }

    #[test]
    fn refusals_and_ends() {
        let c = pair(|mut s| {
            let a = s.request().unwrap().0;
            s.send(RST, 0, a, &7u32.to_be_bytes());
            let a = s.request().unwrap().0;
            s.send(RST, 0, a, &13u32.to_be_bytes());
            let a = s.request().unwrap().0;
            s.answer(a, false);
            // The reader leaves: so the server is told.
            while s.frame().unwrap().0 != RST {}
            let a = s.request().unwrap().0;
            s.send(GOAWAY, 0, 0, &[&a.to_be_bytes()[..], &[0; 4]].concat());
            s.answer(a, true);
            while s.frame().is_some() {}
        });
        assert!(get(&c, "/", None).unwrap_err().untouched);
        assert!(get(&c, "/", None).unwrap_err().old);
        drop(c.request(&[(":path", "/")], None).unwrap_or_else(|_| panic!()));
        // What it still answers is good, but no more may be asked.
        assert_eq!(get(&c, "/", None).unwrap(), b"");
        assert!(!c.usable() && get(&c, "/", None).unwrap_err().untouched);

        // One that sends more than it may, and one that hangs up.
        let c = pair(|mut s| {
            let a = s.request().unwrap().0;
            s.answer(a, false);
            for _ in 0..WINDOW / FRAME + 1 {
                s.send(DATA, 0, a, &[0; FRAME]);
            }
            while s.frame().is_some() {}
        });
        let r = c.request(&[(":path", "/")], None).unwrap_or_else(|_| panic!());
        while c.usable() {
            std::thread::sleep(Duration::from_millis(5));
        }
        drop(r);
        let c = pair(|mut s| drop(s.request()));
        let e = get(&c, "/", None).unwrap_err();
        assert!(e.broken && !e.untouched);
    }
}
