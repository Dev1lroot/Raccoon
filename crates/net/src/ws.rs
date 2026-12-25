// SPDX-License-Identifier: AGPL-3.0-or-later
//! WebSocket client connections for page scripts.
//!
//! Each socket runs on its own thread: it connects (TLS for `wss:`), then
//! alternates between sending queued messages and reading with a short
//! timeout. Events go to the caller through a callback.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, Receiver, Sender, TryRecvError};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tungstenite::client::IntoClientRequest;
use tungstenite::protocol::{frame::coding::CloseCode, CloseFrame, Message, WebSocket};
use url::Url;

use crate::privacy;

/// What happens on a socket, in order.
#[derive(Debug)]
pub enum WsEvent {
    /// Connected: the protocol and extensions the server chose.
    Open { protocol: String, extensions: String },
    Text(String),
    Binary(Vec<u8>),
    /// The connection failed (an `error` event, then `close`).
    Error(String),
    /// Closed: code, reason, and whether the close handshake completed.
    Close { code: u16, reason: String, clean: bool },
}

/// Messages for a socket's thread.
pub enum WsCommand {
    Text(String),
    Binary(Vec<u8>),
    Close(u16, String),
}

/// A socket owned by a page; dropping it closes the connection.
pub struct WsHandle {
    tx: Sender<WsCommand>,
}

impl WsHandle {
    pub fn send(&self, c: WsCommand) {
        let _ = self.tx.send(c);
    }
}

impl Drop for WsHandle {
    fn drop(&mut self) {
        let _ = self.tx.send(WsCommand::Close(1001, String::new()));
    }
}

trait Stream: Read + Write + Send {
    fn set_timeout(&self, d: Option<Duration>);
}

impl Stream for TcpStream {
    fn set_timeout(&self, d: Option<Duration>) {
        let _ = self.set_read_timeout(d);
    }
}

impl Stream for rustls::StreamOwned<rustls::ClientConnection, TcpStream> {
    fn set_timeout(&self, d: Option<Duration>) {
        let _ = self.sock.set_read_timeout(d);
    }
}

fn tls_config() -> Arc<rustls::ClientConfig> {
    static C: OnceLock<Arc<rustls::ClientConfig>> = OnceLock::new();
    C.get_or_init(|| {
        let roots = rustls::RootCertStore { roots: webpki_roots::TLS_SERVER_ROOTS.to_vec() };
        // ring is the provider ureq already links in (no second crypto library).
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let mut cfg = rustls::ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("TLS versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
        Arc::new(cfg)
    })
    .clone()
}

/// Open a WebSocket to `url` (ws: or wss:) on a new thread. `page` is the
/// document's URL (for Origin and cookies).
pub fn connect(url: Url, protocols: Vec<String>, page: Url, on_event: Box<dyn Fn(WsEvent) + Send>) -> WsHandle {
    let (tx, rx) = channel();
    let _ = std::thread::Builder::new()
        .name("raccoon-ws".into())
        .stack_size(256 * 1024)
        .spawn(move || run(url, protocols, page, rx, on_event));
    WsHandle { tx }
}

fn open(url: &Url, protocols: &[String], page: &Url) -> Result<(WebSocket<Box<dyn Stream>>, String, String), String> {
    if crate::isolation::is_mixed(page, url) {
        return Err("insecure connection from a secure page".into());
    }
    let host = url.host_str().ok_or("no host")?.to_owned();
    let secure = url.scheme() == "wss";
    let port = url.port().unwrap_or(if secure { 443 } else { 80 });
    let addr = (host.as_str(), port).to_socket_addrs().map_err(|e| e.to_string())?.next().ok_or("host not found")?;
    let tcp = TcpStream::connect_timeout(&addr, Duration::from_secs(15)).map_err(|e| e.to_string())?;
    let _ = tcp.set_nodelay(true);
    tcp.set_read_timeout(Some(Duration::from_secs(20))).map_err(|e| e.to_string())?;
    let stream: Box<dyn Stream> = if secure {
        let name = rustls::pki_types::ServerName::try_from(host.clone()).map_err(|e| e.to_string())?;
        let conn = rustls::ClientConnection::new(tls_config(), name).map_err(|e| e.to_string())?;
        Box::new(rustls::StreamOwned::new(conn, tcp))
    } else {
        Box::new(tcp)
    };
    let mut req = url.as_str().into_client_request().map_err(|e| e.to_string())?;
    let h = req.headers_mut();
    let mut set = |k: &'static str, v: &str| {
        if let Ok(v) = v.parse() {
            h.insert(k, v);
        }
    };
    set("User-Agent", privacy::user_agent());
    set("Origin", &page.origin().ascii_serialization());
    set("Accept-Language", privacy::accept_language());
    set("DNT", "1");
    set("Sec-GPC", "1");
    if !protocols.is_empty() {
        set("Sec-WebSocket-Protocol", &protocols.join(", "));
    }
    // Cookies go with the handshake like with any request to the host.
    let http = Url::parse(&url.as_str().replacen("ws", "http", 1)).ok();
    if let Some(http) = http.filter(|u| privacy::allow_cookies(u, Some(page), false)) {
        let ctx = crate::isolation::Context::of(Some(page), &http, false, "GET");
        let c = crate::isolation::cookie_header(&crate::isolation::jar(), &http, true, ctx);
        if !c.is_empty() {
            set("Cookie", &c);
        }
    }
    let (ws, resp) = tungstenite::client(req, stream).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(e) => e.to_string(),
        tungstenite::HandshakeError::Interrupted(_) => "handshake interrupted".into(),
    })?;
    let header = |k: &str| resp.headers().get(k).and_then(|v| v.to_str().ok()).unwrap_or("").to_owned();
    let protocol = header("sec-websocket-protocol");
    if !protocol.is_empty() && !protocols.iter().any(|p| *p == protocol) {
        return Err("the server chose a protocol that was not offered".into());
    }
    Ok((ws, protocol, header("sec-websocket-extensions")))
}

fn run(url: Url, protocols: Vec<String>, page: Url, rx: Receiver<WsCommand>, on_event: Box<dyn Fn(WsEvent) + Send>) {
    if privacy::should_block(&url.as_str().replacen("ws", "http", 1).parse().unwrap_or_else(|_| url.clone()), false) {
        on_event(WsEvent::Error("blocked".into()));
        on_event(WsEvent::Close { code: 1006, reason: String::new(), clean: false });
        return;
    }
    let (mut ws, protocol, extensions) = match open(&url, &protocols, &page) {
        Ok(x) => x,
        Err(e) => {
            on_event(WsEvent::Error(e));
            on_event(WsEvent::Close { code: 1006, reason: String::new(), clean: false });
            return;
        }
    };
    on_event(WsEvent::Open { protocol, extensions });
    ws.get_ref().set_timeout(Some(Duration::from_millis(25)));
    let mut closing = false;
    loop {
        // Outgoing messages first.
        loop {
            match rx.try_recv() {
                Ok(WsCommand::Text(t)) => {
                    let _ = ws.write(Message::text(t));
                }
                Ok(WsCommand::Binary(b)) => {
                    let _ = ws.write(Message::binary(b));
                }
                Ok(WsCommand::Close(code, reason)) => {
                    if !closing {
                        closing = true;
                        let _ = ws.close(Some(CloseFrame { code: CloseCode::from(code), reason: reason.into() }));
                    }
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    if !closing {
                        closing = true;
                        let _ = ws.close(Some(CloseFrame { code: CloseCode::Away, reason: "".into() }));
                    }
                    break;
                }
            }
        }
        let _ = ws.flush();
        match ws.read() {
            Ok(Message::Text(t)) => on_event(WsEvent::Text(t.to_string())),
            Ok(Message::Binary(b)) => on_event(WsEvent::Binary(b.to_vec())),
            Ok(Message::Close(f)) => {
                let (code, reason) = f.map(|f| (u16::from(f.code), f.reason.to_string())).unwrap_or((1005, String::new()));
                // Finish the close handshake.
                let _ = ws.flush();
                on_event(WsEvent::Close { code, reason, clean: true });
                return;
            }
            Ok(_) => {}
            Err(tungstenite::Error::Io(e)) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut) => {}
            Err(tungstenite::Error::ConnectionClosed) | Err(tungstenite::Error::AlreadyClosed) => {
                on_event(WsEvent::Close { code: if closing { 1000 } else { 1006 }, reason: String::new(), clean: closing });
                return;
            }
            Err(e) => {
                if !closing {
                    on_event(WsEvent::Error(e.to_string()));
                }
                on_event(WsEvent::Close { code: 1006, reason: String::new(), clean: false });
                return;
            }
        }
    }
}
