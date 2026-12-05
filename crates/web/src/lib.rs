//! HTTP API and web UI. Reading is open; changing anything needs the password.

use std::sync::PoisonError;
pub mod auth;
pub mod history;
pub mod logs;
pub mod monitor;
pub mod system;

use auth::{Auth, Login, COOKIE};
use axum::{
    body::Body,
    extract::{DefaultBodyLimit, Request as HttpRequest, State},
    http::{header, HeaderMap, HeaderValue, StatusCode, Uri},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
    Json, Router,
};
use include_dir::{include_dir, Dir};
use pi_dante_control::{call, read_clock, Request};
use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};
use tokio::sync::Mutex;

static UI: Dir<'_> = include_dir!("$CARGO_MANIFEST_DIR/ui/dist");
const SYSTEM_INTERVAL: Duration = Duration::from_millis(900);

pub struct Options {
    pub audio_socket: PathBuf,
    pub clock_socket: PathBuf,
    pub monitor_socket: PathBuf,
    pub password_file: PathBuf,
    pub root: PathBuf,
    /// Reads the services' logs.
    pub journalctl: String,
}

struct App {
    options: Options,
    auth: Auth,
    reader: Mutex<(system::Reader, Option<(Instant, system::System)>)>,
    history: std::sync::Mutex<history::History>,
}

type Shared = State<Arc<App>>;

fn app(options: Options) -> Arc<App> {
    Arc::new(App {
        auth: Auth::new(&options.password_file),
        reader: Mutex::new((system::Reader::new(&options.root), None)),
        history: Default::default(),
        options,
    })
}

pub fn router(options: Options) -> Router {
    routes(app(options))
}

fn routes(app: Arc<App>) -> Router {
    Router::new()
        .route("/api/state", get(state))
        .route("/api/history", get(history))
        .route("/api/levels", get(levels))
        .route("/api/logs", get(logs))
        .route(
            "/api/control",
            post(control).route_layer(middleware::from_fn_with_state(app.clone(), require_login)),
        )
        .route(
            "/api/monitor",
            get(monitor::listen).route_layer(middleware::from_fn_with_state(app.clone(), require_login)),
        )
        .route("/api/login", post(login))
        .route("/api/logout", post(logout))
        .fallback(get(ui))
        .layer(DefaultBodyLimit::max(16 * 1024))
        .layer(middleware::map_response(security_headers))
        .with_state(app)
}

async fn security_headers(mut r: Response) -> Response {
    let h = r.headers_mut();
    h.insert(header::X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff"));
    h.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    h.insert(header::REFERRER_POLICY, HeaderValue::from_static("no-referrer"));
    h.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static("default-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'"),
    );
    r
}

fn error(code: StatusCode, message: impl ToString) -> Response {
    (code, Json(json!({ "error": message.to_string() }))).into_response()
}

fn token(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE)?.strip_prefix('='))
}

async fn require_login(State(app): Shared, request: HttpRequest, next: Next) -> Response {
    match token(request.headers()) {
        Some(t) if app.auth.valid(t) => next.run(request).await,
        _ => error(StatusCode::UNAUTHORIZED, "login required"),
    }
}

/// System, audio and clock as the UI shows them.
async fn snapshot(app: &App) -> (system::System, Option<pi_dante_control::AudioStatus>, Option<Value>) {
    let system = {
        let mut guard = app.reader.lock().await;
        match &guard.1 {
            Some((t, s)) if t.elapsed() < SYSTEM_INTERVAL => s.clone(),
            _ => {
                let s = guard.0.read().await;
                guard.1 = Some((Instant::now(), s.clone()));
                s
            }
        }
    };
    let (audio, clock) = tokio::join!(
        call(&app.options.audio_socket, &Request::Status {}),
        read_clock(&app.options.clock_socket)
    );
    (system, audio.ok().and_then(|r| r.status), clock.ok().map(|c| clock_summary(&c)))
}

async fn state(State(app): Shared, headers: HeaderMap) -> Json<Value> {
    let (system, mut audio, clock) = snapshot(&app).await;
    let logged_in = token(&headers).is_some_and(|t| app.auth.valid(t));
    // Who is listening is shown only to those who could take over.
    if !logged_in {
        if let Some(a) = audio.as_mut() {
            a.monitor = None;
        }
    }
    Json(json!({
        "system": system,
        "audio": audio,
        "clock": clock,
        "auth": { "password_set": app.auth.password_set(), "logged_in": logged_in },
        "version": env!("CARGO_PKG_VERSION"),
    }))
}

/// Only the meters, small enough to ask for ten times a second: peak dBFS per channel (null is
/// digital silence), inputs and outputs.
async fn levels(State(app): Shared) -> Response {
    match call(&app.options.audio_socket, &Request::Status {}).await {
        Ok(pi_dante_control::Response { status: Some(a), .. }) => {
            let peaks = |list: &[pi_dante_control::Channel]| list.iter().map(|c| c.peak_db.map(|d| (d * 10.0).round() / 10.0)).collect::<Vec<_>>();
            Json(json!({ "rx": peaks(&a.rx), "tx": peaks(&a.tx) })).into_response()
        }
        _ => error(StatusCode::SERVICE_UNAVAILABLE, "the audio service is not running"),
    }
}

/// `?since=<unix seconds>` returns only newer points.
async fn history(State(app): Shared, uri: Uri) -> Json<Value> {
    let since = uri
        .query()
        .unwrap_or("")
        .split('&')
        .find_map(|kv| kv.strip_prefix("since=")?.parse().ok())
        .unwrap_or(0);
    Json(app.history.lock().unwrap_or_else(PoisonError::into_inner).columns(since))
}

/// Query parameter as a number.
fn param(uri: &Uri, name: &str) -> Option<f64> {
    uri.query()?
        .split('&')
        .find_map(|kv| kv.strip_prefix(name)?.strip_prefix('=')?.parse().ok())
}

/// GET /api/logs?since=&until=&limit= (seconds since 1970): log lines, oldest first.
async fn logs(State(app): Shared, uri: Uri) -> Response {
    let since = param(&uri, "since").unwrap_or(0.0);
    let limit = param(&uri, "limit").map_or(logs::LIMIT, |l| l as usize);
    match logs::read(&app.options.journalctl, since, param(&uri, "until"), limit).await {
        Ok(lines) => Json(json!({ "lines": lines, "limit": limit.min(logs::LIMIT) })).into_response(),
        Err(e) => (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(json!({ "error": format!("cannot read the logs: {e}") })),
        )
            .into_response(),
    }
}

/// Take a reading every second for the charts.
async fn sample(app: Arc<App>) {
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        tick.tick().await;
        let (system, audio, clock) = snapshot(&app).await;
        let now = SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0);
        let point = history::Point::new(now, &system, audio.as_ref(), clock.as_ref());
        app.history.lock().unwrap_or_else(PoisonError::into_inner).push(point);
    }
}

/// Keep only what the UI shows.
fn clock_summary(c: &Value) -> Value {
    let i = &c["instance"];
    let port = &i["port_ds"][0];
    json!({
        "port_state": port["port_state"],
        "identity": i["default_ds"]["clock_identity"],
        "leader": i["parent_ds"]["grandmaster_identity"],
        "offset": i["current_ds"]["offset_from_master"],
        "delay": i["current_ds"]["mean_delay"],
    })
}

async fn control(State(app): Shared, Json(request): Json<Request>) -> Response {
    // Routing is shown, not changed: Dante Controller does that.
    if matches!(request, Request::Subscribe { .. } | Request::Unsubscribe { .. }) {
        return error(StatusCode::FORBIDDEN, "routing is changed from Dante Controller");
    }
    match call(&app.options.audio_socket, &request).await {
        Ok(r) => match r.error {
            Some(e) => error(StatusCode::BAD_REQUEST, e),
            None => Json(json!({})).into_response(),
        },
        Err(e) => error(StatusCode::SERVICE_UNAVAILABLE, format!("audio service: {e}")),
    }
}

#[derive(Deserialize)]
struct Credentials {
    password: String,
}

fn cookie(value: &str, max_age: u32) -> [(header::HeaderName, String); 1] {
    [(
        header::SET_COOKIE,
        format!("{COOKIE}={value}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age}"),
    )]
}

async fn login(State(app): Shared, Json(c): Json<Credentials>) -> Response {
    let worker = app.clone();
    match tokio::task::spawn_blocking(move || worker.auth.login(&c.password)).await {
        Ok(Login::Ok(t)) => (cookie(&t, 12 * 3600), Json(json!({}))).into_response(),
        Ok(Login::Wrong) => error(StatusCode::UNAUTHORIZED, "wrong password"),
        Ok(Login::Disabled) => error(StatusCode::FORBIDDEN, "no password set on the device"),
        Ok(Login::Locked) => error(StatusCode::TOO_MANY_REQUESTS, "too many attempts"),
        Err(e) => error(StatusCode::INTERNAL_SERVER_ERROR, e),
    }
}

async fn logout(State(app): Shared, headers: HeaderMap) -> Response {
    if let Some(t) = token(&headers) {
        app.auth.logout(t);
    }
    (cookie("", 0), Json(json!({}))).into_response()
}

async fn ui(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    let Some(file) = UI.get_file(path) else {
        return error(StatusCode::NOT_FOUND, "not found");
    };
    let kind = match path.rsplit('.').next() {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("svg") => "image/svg+xml",
        _ => "application/octet-stream",
    };
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    (
        [(header::CONTENT_TYPE, kind), (header::CACHE_CONTROL, cache)],
        Body::from(file.contents()),
    )
        .into_response()
}

pub async fn serve(listen: &str, options: Options) -> std::io::Result<()> {
    let listener = tokio::net::TcpListener::bind(listen).await?;
    log::info!("listening on {listen}");
    let app = app(options);
    tokio::spawn(sample(app.clone()));
    axum::serve(listener, routes(app).into_make_service_with_connect_info::<std::net::SocketAddr>()).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use pi_dante_control as control;
    use tower::ServiceExt;

    struct Env {
        app: Router,
        audio: PathBuf,
    }

    fn env(name: &str, password: Option<&str>) -> Env {
        let d = std::env::temp_dir().join(format!("pdw-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        let f = d.join("password");
        if let Some(p) = password {
            std::fs::write(&f, auth::hash(p).unwrap()).unwrap();
        }
        let audio = d.join("a.sock");
        let options = Options {
            audio_socket: audio.clone(),
            clock_socket: d.join("c.sock"),
            monitor_socket: d.join("m.sock"),
            password_file: f,
            root: d.join("root"),
            journalctl: fake_journalctl(&d).display().to_string(),
        };
        Env { app: router(options), audio }
    }

    #[tokio::test]
    async fn logs_come_from_the_journal() {
        let e = env("logs", None);
        let (s, _, b) = send(&e.app, "GET", "/api/logs?since=1764749500&limit=50", "", "").await;
        assert_eq!(s, StatusCode::OK, "{b}");
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["limit"], 50);
        let lines = v["lines"].as_array().unwrap();
        assert_eq!(lines.len(), 1, "older than since: dropped; {b}");
        assert_eq!(lines[0]["service"], "audio");
        assert_eq!(lines[0]["level"], "warn");
        assert_eq!(lines[0]["message"], "late");
        // The arguments reach journalctl.
        let args = std::fs::read_to_string(std::env::temp_dir().join(format!("pdw-logs-{}", std::process::id())).join("args")).unwrap();
        assert!(
            args.contains("--since=@1764749500.000000") && args.contains("--lines=50") && args.contains("--unit=pi-dante-clock.service"),
            "{args}"
        );
    }

    #[tokio::test]
    async fn logs_say_why_they_are_missing() {
        let e = env("nologs", None);
        std::fs::write(std::env::temp_dir().join(format!("pdw-nologs-{}", std::process::id())).join("fail"), "").unwrap();
        let (s, _, b) = send(&e.app, "GET", "/api/logs", "", "").await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
        assert!(b.contains("No journal files"), "{b}");
    }

    /// A journalctl that records its arguments and prints two lines, or fails if "fail" exists.
    fn fake_journalctl(d: &std::path::Path) -> std::path::PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let old = r#"{"__REALTIME_TIMESTAMP":"1764749400000000","_SYSTEMD_UNIT":"pi-dante-audio.service","MESSAGE":"old"}"#;
        let new = r#"{"__REALTIME_TIMESTAMP":"1764749564000000","_SYSTEMD_UNIT":"pi-dante-audio.service","MESSAGE":"{\"level\":\"WARN\",\"target\":\"x\",\"message\":\"late\"}"}"#;
        let script = format!(
            "#!/bin/sh\ncd \"$(dirname \"$0\")\"\necho \"$@\" > args\nif [ -e fail ]; then echo 'No journal files were found.' >&2; exit 1; fi\necho '{old}'\necho '{new}'\n"
        );
        let p = d.join("journalctl");
        std::fs::write(&p, script).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[tokio::test]
    async fn history_is_open_and_empty_at_first() {
        let e = env("history", None);
        let (s, _, b) = send(&e.app, "GET", "/api/history?since=0", "", "").await;
        assert_eq!(s, StatusCode::OK);
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["t"], json!([]));
    }

    async fn send(app: &Router, method: &str, path: &str, cookie: &str, body: &str) -> (StatusCode, HeaderMap, String) {
        let r = axum::http::Request::builder()
            .method(method)
            .uri(path)
            .header("content-type", "application/json")
            .header("cookie", cookie)
            .body(Body::from(body.to_owned()))
            .unwrap();
        let r = app.clone().oneshot(r).await.unwrap();
        let (p, b) = r.into_parts();
        let b = axum::body::to_bytes(b, 1 << 20).await.unwrap();
        (p.status, p.headers, String::from_utf8_lossy(&b).into_owned())
    }

    async fn log_in(app: &Router) -> String {
        let (s, h, _) = send(app, "POST", "/api/login", "", r#"{"password":"correct horse"}"#).await;
        assert_eq!(s, 200);
        let c = h["set-cookie"].to_str().unwrap();
        assert!(c.contains("HttpOnly") && c.contains("SameSite=Strict"));
        c.split(';').next().unwrap().to_owned()
    }

    #[tokio::test]
    async fn state_works_without_the_other_services() {
        let e = env("state", None);
        let (s, h, b) = send(&e.app, "GET", "/api/state", "", "").await;
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(s, 200);
        assert!(v["audio"].is_null() && v["clock"].is_null());
        assert_eq!(v["auth"], json!({"password_set": false, "logged_in": false}));
        assert_eq!(h["x-frame-options"], "DENY");
    }

    #[tokio::test]
    async fn control_needs_login() {
        let e = env("deny", Some("correct horse"));
        for cookie in ["", "pi_dante_session=", "pi_dante_session=0000", "other=1"] {
            let (s, ..) = send(&e.app, "POST", "/api/control", cookie, r#"{"cmd":"restart"}"#).await;
            assert_eq!(s, 401, "{cookie}");
        }
        let (s, ..) = send(&e.app, "POST", "/api/login", "", r#"{"password":"nope nope"}"#).await;
        assert_eq!(s, 401);
    }

    #[tokio::test]
    async fn without_a_password_nothing_can_change() {
        let e = env("nopw", None);
        let (s, ..) = send(&e.app, "POST", "/api/login", "", r#"{"password":""}"#).await;
        assert_eq!(s, 403);
        let (s, ..) = send(&e.app, "POST", "/api/control", "", r#"{"cmd":"restart"}"#).await;
        assert_eq!(s, 401);
    }

    #[tokio::test]
    async fn control_reaches_the_audio_service() {
        let e = env("ctl", Some("correct horse"));
        let seen = Arc::new(std::sync::Mutex::new(vec![]));
        let (s2, path) = (seen.clone(), e.audio.clone());
        tokio::spawn(async move {
            control::serve(&path, move |r| {
                s2.lock().unwrap_or_else(PoisonError::into_inner).push(r.clone());
                async move {
                    let error = matches!(r, Request::SetChannels { rx: 99, .. }).then(|| "too many channels".to_owned());
                    control::Response { error, status: None }
                }
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let c = log_in(&e.app).await;
        let (s, ..) = send(&e.app, "POST", "/api/control", &c, r#"{"cmd":"set_channels","rx":4,"tx":2}"#).await;
        assert_eq!(s, 200);
        let (s, _, b) = send(&e.app, "POST", "/api/control", &c, r#"{"cmd":"set_channels","rx":99,"tx":2}"#).await;
        assert!(s == 400 && b.contains("too many channels"));
        for routing in [
            r#"{"cmd":"subscribe","rx":1,"channel":"01","device":"d"}"#,
            r#"{"cmd":"unsubscribe","rx":1}"#,
        ] {
            let (s, _, b) = send(&e.app, "POST", "/api/control", &c, routing).await;
            assert!(s == 403 && b.contains("Dante Controller"), "{routing}");
        }
        let (s, ..) = send(&e.app, "POST", "/api/control", &c, r#"{"cmd":"format_disk"}"#).await;
        assert_eq!(s, 422);
        assert_eq!(seen.lock().unwrap_or_else(PoisonError::into_inner).len(), 2);
        send(&e.app, "POST", "/api/logout", &c, "").await;
        let (s, ..) = send(&e.app, "POST", "/api/control", &c, r#"{"cmd":"restart"}"#).await;
        assert_eq!(s, 401);
    }

    #[tokio::test]
    async fn levels_are_open_and_small() {
        let e = env("levels", Some("correct horse"));
        let (s, ..) = send(&e.app, "GET", "/api/levels", "", "").await;
        assert_eq!(s, StatusCode::SERVICE_UNAVAILABLE);
        let status: control::AudioStatus = serde_json::from_value(json!({
            "name": "pi", "version": "0", "tone": {"on": false, "hz": 1000.0, "dbfs": -9.0, "channels": []},
            "sample_rate": 48000, "latency_ms": 10.0, "clock_ready": true, "uptime_s": 1,
            "rx": [{"name": "01", "peak_db": -12.345}, {"name": "02", "peak_db": null}], "tx": [{"name": "01", "peak_db": -3.0}],
            "usb": null, "devices": [{"name": "WING", "channels": ["01"]}],
        }))
        .unwrap();
        let path = e.audio.clone();
        tokio::spawn(async move {
            control::serve(&path, move |_| {
                let status = status.clone();
                async move {
                    control::Response {
                        error: None,
                        status: Some(status),
                    }
                }
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (s, _, b) = send(&e.app, "GET", "/api/levels", "", "").await;
        assert_eq!(s, 200);
        assert_eq!(serde_json::from_str::<Value>(&b).unwrap(), json!({"rx": [-12.3, null], "tx": [-3.0]}));
    }

    #[tokio::test]
    async fn who_listens_is_shown_only_after_logging_in() {
        let e = env("who", Some("correct horse"));
        let status: control::AudioStatus = serde_json::from_value(json!({
            "name": "pi", "version": "0", "tone": {"on": false, "hz": 1000.0, "dbfs": -9.0, "channels": []},
            "sample_rate": 48000, "latency_ms": 10.0, "clock_ready": true, "uptime_s": 1, "rx": [], "tx": [],
            "usb": null, "devices": [],
            "monitor": {"who": "Edge · Windows (10.0.0.9)", "since": 1, "channels": [{"dir": "rx", "n": 1}], "sent": 0, "dropped": 0},
        }))
        .unwrap();
        let path = e.audio.clone();
        tokio::spawn(async move {
            control::serve(&path, move |_| {
                let status = status.clone();
                async move {
                    control::Response {
                        error: None,
                        status: Some(status),
                    }
                }
            })
            .await
        });
        tokio::time::sleep(Duration::from_millis(100)).await;
        let (_, _, b) = send(&e.app, "GET", "/api/state", "", "").await;
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["audio"]["name"], "pi");
        assert!(v["audio"].get("monitor").is_none(), "{b}");
        let c = log_in(&e.app).await;
        let (_, _, b) = send(&e.app, "GET", "/api/state", &c, "").await;
        let v: Value = serde_json::from_str(&b).unwrap();
        assert_eq!(v["audio"]["monitor"]["who"], "Edge · Windows (10.0.0.9)");
    }

    #[tokio::test]
    async fn serves_the_ui_and_nothing_else() {
        let e = env("ui", None);
        let (s, h, _) = send(&e.app, "GET", "/", "", "").await;
        assert!(s == 200 && h["content-type"].to_str().unwrap().starts_with("text/html"));
        for p in ["/../Cargo.toml", "/%2e%2e/Cargo.toml", "/etc/passwd", "/nope"] {
            assert_eq!(send(&e.app, "GET", p, "", "").await.0, 404, "{p}");
        }
    }
}
