//! Listening in the browser: a WebSocket joined to the audio service's monitor socket.
//!
//! Audio frames go to the browser as binary messages, unchanged (see
//! `pi_dante_control::monitor`). The browser acknowledges what it received; frames beyond
//! [`MAX_UNACKED`] are dropped here, so a slow network never builds up delay. Text messages:
//!
//! - browser to Pi: `{"type":"ack","seq":n}`, `{"type":"ping","id":n}`
//! - Pi to browser: `{"type":"pong","id":n}`, `{"type":"taken","who":...,"at":...}`,
//!   `{"type":"error","message":...}`
//!
//! Close codes: 4001 logged out, 4002 another listener took over, 4003 the audio stopped,
//! 4000 the request was refused.

use crate::{error, token, App};
use axum::{
    extract::{
        ws::{CloseFrame, Message, WebSocket, WebSocketUpgrade},
        ConnectInfo, State,
    },
    http::{header, HeaderMap, StatusCode, Uri},
    response::Response,
    Extension,
};
use pi_dante_control::monitor::{self as proto, Channel, Direction, Listen};
use serde_json::{json, Value};
use std::{collections::VecDeque, net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
    sync::mpsc,
};

/// Blocks sent and not yet acknowledged: 300 ms. Newer blocks are dropped.
pub const MAX_UNACKED: usize = 30;
pub const LOGGED_OUT: u16 = 4001;
pub const TAKEN: u16 = 4002;
pub const AUDIO_STOPPED: u16 = 4003;
pub const REFUSED: u16 = 4000;

/// `ch=rx1,tx2`: one or two channels, inputs (rx) or outputs (tx), from 1.
fn channels(uri: &Uri) -> Option<Vec<Channel>> {
    let list = uri.query()?.split('&').find_map(|kv| kv.strip_prefix("ch="))?;
    let out: Option<Vec<Channel>> = list
        .split(',')
        .map(|c| {
            let (dir, n) = if let Some(n) = c.strip_prefix("rx") {
                (Direction::Rx, n)
            } else {
                (Direction::Tx, c.strip_prefix("tx")?)
            };
            Some(Channel { dir, n: n.parse().ok()? })
        })
        .collect();
    out.filter(|v| (1..=proto::MAX_CHANNELS).contains(&v.len()))
}

/// "Chrome · Windows (192.168.1.20)", from the User-Agent and the address.
pub fn who(headers: &HeaderMap, address: Option<SocketAddr>) -> String {
    let ua = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("");
    let browser = [
        ("Edg/", "Edge"),
        ("OPR/", "Opera"),
        ("Firefox/", "Firefox"),
        ("Chrome/", "Chrome"),
        ("Safari/", "Safari"),
    ]
    .iter()
    .find(|(k, _)| ua.contains(k))
    .map_or("Browser", |(_, v)| v);
    let os = [
        ("iPhone", "iOS"),
        ("iPad", "iOS"),
        ("Android", "Android"),
        ("Windows", "Windows"),
        ("Mac OS X", "macOS"),
        ("CrOS", "ChromeOS"),
        ("Linux", "Linux"),
    ]
    .iter()
    .find(|(k, _)| ua.contains(k))
    .map(|(_, v)| format!(" · {v}"))
    .unwrap_or_default();
    match address {
        Some(a) => format!("{browser}{os} ({})", a.ip().to_canonical()),
        None => format!("{browser}{os}"),
    }
}

/// Browsers always send Origin; it must be this page, so other sites cannot listen.
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let host = headers.get(header::HOST).and_then(|v| v.to_str().ok()).unwrap_or("");
    origin.strip_prefix("http://").or_else(|| origin.strip_prefix("https://")) == Some(host)
}

/// GET /api/monitor?ch=…, behind the login.
pub(crate) async fn listen(
    State(app): State<Arc<App>>,
    address: Option<Extension<ConnectInfo<SocketAddr>>>,
    headers: HeaderMap,
    uri: Uri,
    ws: WebSocketUpgrade,
) -> Response {
    if !same_origin(&headers) {
        return error(StatusCode::FORBIDDEN, "listening is only allowed from this page");
    }
    let Some(channels) = channels(&uri) else {
        return error(StatusCode::BAD_REQUEST, "choose one or two channels, such as ch=rx1,tx2");
    };
    let token = token(&headers).unwrap_or_default().to_owned();
    let listen = Listen {
        channels,
        who: who(&headers, address.map(|Extension(ConnectInfo(a))| a)),
    };
    ws.on_upgrade(move |socket| run(app, socket, token, listen))
}

fn text(v: Value) -> Message {
    Message::Text(v.to_string().into())
}

/// Close, then read until the browser answers (at most 1 s): dropping the connection with its
/// acknowledgements unread would reset it, and the browser would see 1006 instead of the code.
async fn close(ws: &mut WebSocket, code: u16, reason: &str) {
    if ws.send(Message::Close(Some(CloseFrame { code, reason: reason.into() }))).await.is_err() {
        return;
    }
    let _ = tokio::time::timeout(Duration::from_secs(1), async {
        while let Some(Ok(m)) = ws.recv().await {
            if matches!(m, Message::Close(_)) {
                break;
            }
        }
    })
    .await;
}

/// Stops the reading task with the WebSocket, so the audio service sees the listener leave even
/// while it sends nothing.
struct Reader(tokio::task::JoinHandle<()>);

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Connect to the audio service and send the request. Returns its frames.
async fn start(path: &std::path::Path, listen: &Listen) -> Result<(mpsc::Receiver<Vec<u8>>, Reader), (u16, String)> {
    let stopped = |e: std::io::Error| (AUDIO_STOPPED, format!("audio service: {e}"));
    let stream = UnixStream::connect(path).await.map_err(stopped)?;
    let (read, mut write) = stream.into_split();
    let mut line = serde_json::to_vec(listen).expect("serializable");
    line.push(b'\n');
    write.write_all(&line).await.map_err(stopped)?;
    let mut read = BufReader::new(read);
    let mut answer = String::new();
    tokio::time::timeout(Duration::from_secs(3), read.read_line(&mut answer))
        .await
        .map_err(|_| (AUDIO_STOPPED, "audio service: no answer".to_owned()))?
        .map_err(stopped)?;
    let answer: Value = serde_json::from_str(&answer).map_err(|_| (AUDIO_STOPPED, "audio service: bad answer".to_owned()))?;
    if let Some(e) = answer["error"].as_str() {
        return Err((REFUSED, e.to_owned()));
    }
    // Read in a task of its own: reading a frame must not be cut in half.
    let (frames, received) = mpsc::channel(4);
    let task = tokio::spawn(async move {
        let _write = write; // closing it would end the session
        while let Ok(Some(f)) = proto::read_frame(&mut read).await {
            if frames.send(f).await.is_err() {
                break;
            }
        }
    });
    Ok((received, Reader(task)))
}

async fn run(app: Arc<App>, mut ws: WebSocket, token: String, listen: Listen) {
    let (mut frames, _reader) = match start(&app.options.monitor_socket, &listen).await {
        Ok(f) => f,
        Err((code, message)) => {
            let _ = ws.send(text(json!({"type": "error", "message": message}))).await;
            return close(&mut ws, code, "refused").await;
        }
    };
    // Blocks sent and not yet acknowledged, oldest first.
    let mut unacked: VecDeque<u32> = VecDeque::new();
    let mut check = tokio::time::interval(Duration::from_millis(500));
    loop {
        tokio::select! {
            frame = frames.recv() => match frame {
                Some(f) if f.first() == Some(&proto::AUDIO) => {
                    let Some(seq) = proto::seq(&f) else { continue };
                    if unacked.len() >= MAX_UNACKED {
                        continue; // dropped: the browser sees the gap in the sequence
                    }
                    if ws.send(Message::Binary(f.into())).await.is_err() {
                        return;
                    }
                    unacked.push_back(seq);
                }
                Some(f) => {
                    let event: Value = serde_json::from_slice(&f[1..]).unwrap_or(Value::Null);
                    let taken = event["type"] == "taken";
                    let _ = ws.send(text(event)).await;
                    if taken {
                        return close(&mut ws, TAKEN, "taken").await;
                    }
                }
                None => return close(&mut ws, AUDIO_STOPPED, "audio stopped").await,
            },
            message = ws.recv() => match message {
                Some(Ok(Message::Text(t))) => {
                    let m: Value = serde_json::from_str(&t).unwrap_or(Value::Null);
                    match m["type"].as_str() {
                        Some("ack") => {
                            if let Some(seq) = m["seq"].as_u64().map(|s| s as u32) {
                                while unacked.front().is_some_and(|&s| seq.wrapping_sub(s) as i32 >= 0) {
                                    unacked.pop_front();
                                }
                            }
                        }
                        Some("ping") if ws.send(text(json!({"type": "pong", "id": m["id"]}))).await.is_err() => return,
                        _ => {}
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => return,
                Some(Ok(_)) => {}
            },
            _ = check.tick() => {
                if !app.auth.valid(&token) {
                    return close(&mut ws, LOGGED_OUT, "logged out").await;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn channel_list() {
        let c = |q: &str| channels(&format!("/api/monitor?{q}").parse().unwrap());
        assert_eq!(c("ch=rx3").unwrap(), vec![Channel { dir: Direction::Rx, n: 3 }]);
        assert_eq!(
            c("x=1&ch=tx1,rx64").unwrap(),
            vec![Channel { dir: Direction::Tx, n: 1 }, Channel { dir: Direction::Rx, n: 64 }]
        );
        for bad in ["ch=", "ch=rx1,rx2,rx3", "ch=up1", "ch=rx", "ch=rx-1", "other=1"] {
            assert!(c(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn who_is_listening() {
        let mut h = HeaderMap::new();
        h.insert(
            header::USER_AGENT,
            "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36 Edg/141.0.0.0"
                .parse()
                .unwrap(),
        );
        assert_eq!(
            who(&h, Some("[::ffff:192.168.1.20]:5000".parse().unwrap())),
            "Edge · Windows (192.168.1.20)"
        );
        h.insert(
            header::USER_AGENT,
            "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36"
                .parse()
                .unwrap(),
        );
        assert_eq!(who(&h, None), "Chrome · macOS");
        assert_eq!(who(&HeaderMap::new(), None), "Browser");
    }

    #[test]
    fn origin_must_be_this_page() {
        let h = |origin: Option<&str>| {
            let mut h = HeaderMap::new();
            h.insert(header::HOST, "10.0.0.5".parse().unwrap());
            if let Some(o) = origin {
                h.insert(header::ORIGIN, o.parse().unwrap());
            }
            h
        };
        assert!(same_origin(&h(Some("http://10.0.0.5"))));
        assert!(same_origin(&h(None)));
        assert!(!same_origin(&h(Some("http://evil.example"))));
        assert!(!same_origin(&h(Some("http://10.0.0.5.evil.example"))));
    }

    /// A real server and a real WebSocket client, with a stand-in for the audio service.
    mod live {
        use super::*;
        use futures_util::{SinkExt, StreamExt};
        use std::path::PathBuf;
        use tokio::net::{TcpStream, UnixListener};
        use tokio_tungstenite::{
            client_async,
            tungstenite::{self, client::IntoClientRequest, protocol::frame::coding::CloseCode, Message as M},
            WebSocketStream,
        };

        type Ws = WebSocketStream<TcpStream>;

        struct Env {
            addr: SocketAddr,
            token: String,
            app: Arc<App>,
            socket: PathBuf,
        }

        async fn env(name: &str) -> Env {
            let d = std::env::temp_dir().join(format!("pdm-{name}-{}", std::process::id()));
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("pw"), crate::auth::hash("correct horse").unwrap()).unwrap();
            let socket = d.join("m.sock");
            let _ = std::fs::remove_file(&socket);
            let app = crate::app(crate::Options {
                audio_socket: d.join("a.sock"),
                clock_socket: d.join("c.sock"),
                monitor_socket: socket.clone(),
                password_file: d.join("pw"),
                root: d.join("root"),
                journalctl: "false".into(),
            });
            let a = app.clone();
            let token = match tokio::task::spawn_blocking(move || a.auth.login("correct horse")).await.unwrap() {
                crate::auth::Login::Ok(t) => t,
                _ => panic!("login"),
            };
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            let routes = crate::routes(app.clone()).into_make_service_with_connect_info::<SocketAddr>();
            tokio::spawn(async move { axum::serve(listener, routes).await });
            Env { addr, token, app, socket }
        }

        async fn connect(e: &Env, query: &str, cookie: bool, origin: Option<&str>) -> Result<Ws, tungstenite::Error> {
            let mut r = format!("ws://{}/api/monitor?{query}", e.addr).into_client_request().unwrap();
            if cookie {
                r.headers_mut()
                    .insert("cookie", format!("{}={}", crate::COOKIE, e.token).parse().unwrap());
            }
            if let Some(o) = origin {
                r.headers_mut().insert("origin", o.parse().unwrap());
            }
            r.headers_mut().insert(
                "user-agent",
                "Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0 Safari/537.36".parse().unwrap(),
            );
            let stream = TcpStream::connect(e.addr).await.unwrap();
            client_async(r, stream).await.map(|(ws, _)| ws)
        }

        /// Accept one listener: check its request, answer, then let `then` write frames.
        fn audio_service<F, R>(path: &std::path::Path, answer: &'static str, then: F) -> tokio::task::JoinHandle<Listen>
        where
            F: FnOnce(tokio::net::unix::OwnedWriteHalf) -> R + Send + 'static,
            R: std::future::Future<Output = ()> + Send,
        {
            let listener = UnixListener::bind(path).unwrap();
            tokio::spawn(async move {
                let (s, _) = listener.accept().await.unwrap();
                let (read, mut write) = s.into_split();
                let mut line = String::new();
                BufReader::new(read).read_line(&mut line).await.unwrap();
                write.write_all(format!("{answer}\n").as_bytes()).await.unwrap();
                then(write).await;
                serde_json::from_str(&line).unwrap()
            })
        }

        async fn next(ws: &mut Ws, ms: u64) -> Option<M> {
            tokio::time::timeout(Duration::from_millis(ms), ws.next())
                .await
                .ok()
                .flatten()
                .map(|m| m.unwrap())
        }

        async fn closed_with(ws: &mut Ws, code: u16) -> Vec<Value> {
            let mut texts = vec![];
            loop {
                match next(ws, 3000).await {
                    Some(M::Text(t)) => texts.push(serde_json::from_str(&t).unwrap()),
                    Some(M::Close(Some(f))) => {
                        assert_eq!(f.code, CloseCode::from(code), "{texts:?}");
                        return texts;
                    }
                    Some(M::Binary(_)) => {}
                    other => panic!("expected close {code}, got {other:?}"),
                }
            }
        }

        fn status(e: tungstenite::Error) -> u16 {
            match e {
                tungstenite::Error::Http(r) => r.status().as_u16(),
                e => panic!("{e}"),
            }
        }

        #[tokio::test]
        async fn needs_the_login_and_this_page() {
            let e = env("refuse").await;
            assert_eq!(status(connect(&e, "ch=rx1", false, None).await.unwrap_err()), 401);
            let host = format!("http://{}", e.addr);
            assert_eq!(status(connect(&e, "ch=rx1", true, Some("http://evil.example")).await.unwrap_err()), 403);
            assert_eq!(status(connect(&e, "ch=rx1,rx2,rx3", true, Some(&host)).await.unwrap_err()), 400);
            // Refused by the audio service, or no audio service at all.
            let mut ws = connect(&e, "ch=rx1", true, Some(&host)).await.unwrap();
            let t = closed_with(&mut ws, AUDIO_STOPPED).await;
            assert!(t[0]["message"].as_str().unwrap().starts_with("audio service"), "{t:?}");
            let _a = audio_service(&e.socket, r#"{"error":"there is no input 9"}"#, |_| async {});
            let mut ws = connect(&e, "ch=rx9", true, Some(&host)).await.unwrap();
            assert_eq!(closed_with(&mut ws, REFUSED).await[0]["message"], "there is no input 9");
        }

        #[tokio::test]
        async fn audio_flows_and_a_slow_browser_drops_instead_of_lagging() {
            let e = env("flow").await;
            let (more, more_wanted) = tokio::sync::oneshot::channel::<()>();
            let service = audio_service(&e.socket, "{}", |mut w| async move {
                for seq in 0..100 {
                    proto::write_frame(&mut w, &proto::audio(seq, seq as u64 * 480, 0, 2, &[seq as i32 * 256; 960]))
                        .await
                        .unwrap();
                }
                more_wanted.await.unwrap();
                for seq in 100..110 {
                    proto::write_frame(&mut w, &proto::audio(seq, 0, 0, 2, &[0; 960])).await.unwrap();
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            });
            let mut ws = connect(&e, "ch=tx2,rx1", true, None).await.unwrap();
            let mut seqs = vec![];
            while let Some(M::Binary(b)) = next(&mut ws, 500).await {
                let a = proto::parse_audio(&b).unwrap();
                assert_eq!(a.samples, vec![a.seq as i32 * 256; 960]);
                seqs.push(a.seq);
            }
            // Nothing acknowledged: only the first 300 ms went out.
            assert_eq!(seqs, (0..MAX_UNACKED as u32).collect::<Vec<_>>());
            ws.send(M::Text(r#"{"type":"ping","id":7}"#.into())).await.unwrap();
            let pong: Value = match next(&mut ws, 1000).await {
                Some(M::Text(t)) => serde_json::from_str(&t).unwrap(),
                other => panic!("{other:?}"),
            };
            assert_eq!(pong, json!({"type": "pong", "id": 7}));
            // Once acknowledged, new blocks flow again.
            ws.send(M::Text(r#"{"type":"ack","seq":29}"#.into())).await.unwrap();
            tokio::time::sleep(Duration::from_millis(100)).await;
            more.send(()).unwrap();
            let mut later = vec![];
            while let Some(M::Binary(b)) = next(&mut ws, 500).await {
                later.push(proto::seq(&b).unwrap());
            }
            assert_eq!(later, (100..110).collect::<Vec<_>>());
            drop(ws);
            let listen = service.await.unwrap();
            assert_eq!(listen.who, "Chrome · Linux (127.0.0.1)");
            assert_eq!(
                listen.channels,
                vec![Channel { dir: Direction::Tx, n: 2 }, Channel { dir: Direction::Rx, n: 1 }]
            );
        }

        /// The audio service must see the listener leave even while it sends nothing (before the
        /// clock is ready, for example), or it would show someone listening who is gone.
        #[tokio::test]
        async fn leaving_is_noticed_even_without_audio() {
            use tokio::io::AsyncReadExt;
            let e = env("leave").await;
            let listener = UnixListener::bind(&e.socket).unwrap();
            let watcher = tokio::spawn(async move {
                let (s, _) = listener.accept().await.unwrap();
                let (read, mut write) = s.into_split();
                let mut read = BufReader::new(read);
                let mut line = String::new();
                read.read_line(&mut line).await.unwrap();
                write.write_all(b"{}\n").await.unwrap();
                let mut rest = vec![];
                tokio::time::timeout(Duration::from_secs(3), read.read_to_end(&mut rest)).await.is_ok()
            });
            let ws = connect(&e, "ch=rx1", true, None).await.unwrap();
            tokio::time::sleep(Duration::from_millis(300)).await;
            drop(ws);
            assert!(watcher.await.unwrap(), "the audio service did not see the listener leave");
        }

        /// A browser keeps acknowledging until the end; the closing code must still reach it (closing
        /// with its messages unread would reset the connection, which browsers report as 1006).
        #[tokio::test]
        async fn the_close_reaches_a_busy_browser() {
            for round in 0..20 {
                let e = env(&format!("busy{round}")).await;
                let _a = audio_service(&e.socket, "{}", |mut w| async move {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    let taken = json!({"type": "taken", "who": "x", "at": 1});
                    proto::write_frame(&mut w, &proto::event(&taken)).await.unwrap();
                    tokio::time::sleep(Duration::from_secs(5)).await;
                });
                let ws = connect(&e, "ch=rx1", true, None).await.unwrap();
                let (mut tx, mut rx) = ws.split();
                let acks = tokio::spawn(async move {
                    while tx.send(M::Text(r#"{"type":"ack","seq":0}"#.into())).await.is_ok() {
                        tokio::time::sleep(Duration::from_millis(1)).await;
                    }
                });
                let mut code = None;
                while let Ok(Some(m)) = tokio::time::timeout(Duration::from_secs(3), rx.next()).await {
                    match m {
                        Ok(M::Close(f)) => {
                            code = f.map(|f| u16::from(f.code));
                            break;
                        }
                        Ok(_) => {}
                        Err(e) => panic!("round {round}: {e}"),
                    }
                }
                acks.abort();
                assert_eq!(code, Some(TAKEN), "round {round}");
            }
        }

        #[tokio::test]
        async fn taken_over_and_logged_out() {
            let e = env("taken").await;
            let _a = audio_service(&e.socket, "{}", |mut w| async move {
                let taken = json!({"type": "taken", "who": "Edge · Windows (10.0.0.9)", "at": 1_800_000_000});
                proto::write_frame(&mut w, &proto::event(&taken)).await.unwrap();
                tokio::time::sleep(Duration::from_secs(5)).await;
            });
            let mut ws = connect(&e, "ch=rx1", true, None).await.unwrap();
            let t = closed_with(&mut ws, TAKEN).await;
            assert_eq!(
                (t[0]["type"].as_str(), t[0]["who"].as_str()),
                (Some("taken"), Some("Edge · Windows (10.0.0.9)"))
            );

            std::fs::remove_file(&e.socket).unwrap();
            let _b = audio_service(&e.socket, "{}", |w| async move {
                let _keep = w;
                tokio::time::sleep(Duration::from_secs(5)).await
            });
            let mut ws = connect(&e, "ch=rx1", true, None).await.unwrap();
            let early = next(&mut ws, 700).await;
            assert!(early.is_none(), "still listening: {early:?}");
            e.app.auth.logout(&e.token);
            closed_with(&mut ws, LOGGED_OUT).await;
        }
    }
}
