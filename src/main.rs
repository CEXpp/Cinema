use axum::{
    Json, Router,
    body::Body,
    extract::{DefaultBodyLimit, Path, Request, State},
    http::{HeaderMap, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use reqwest::{Client, Method, RequestBuilder};
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    env,
    net::SocketAddr,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::Mutex;
use uuid::Uuid;

mod downloads;
mod family;
mod media;
mod origins;
mod trash;
mod vault;

type App = Arc<Server>;
type Result<T> = std::result::Result<T, Fault>;
type Api = Result<Json<Value>>;
#[derive(Debug)]
struct Fault(StatusCode, &'static str);
const DENIED: Fault = Fault(StatusCode::FORBIDDEN, "没有操作权限");
const LOGIN: Fault = Fault(StatusCode::UNAUTHORIZED, "请重新登录");
const INVALID: Fault = Fault(StatusCode::BAD_REQUEST, "请求无效");
const UPSTREAM: Fault = Fault(StatusCode::BAD_GATEWAY, "暂时无法连接媒体库，请稍后再试");
impl IntoResponse for Fault {
    fn into_response(self) -> Response {
        (self.0, Json(json!({"error":self.1}))).into_response()
    }
}
impl From<reqwest::Error> for Fault {
    fn from(_: reqwest::Error) -> Self {
        UPSTREAM
    }
}
struct Server {
    client: Client,
    base: String,
    origins: origins::TrustedOrigins,
    sessions: Mutex<HashMap<String, User>>,
    playing: Mutex<HashMap<(String, String), Instant>>,
    attempts: Mutex<Vec<Instant>>,
    media: PathBuf,
    private: bool,
    discovery: Option<vault::Discovery>,
    jobs: Option<downloads::Queue>,
    removals: Mutex<HashMap<String, trash::Ticket>>,
    recycle: Mutex<()>,
}
#[derive(Clone)]
struct User {
    id: String,
    name: String,
    token: String,
    device: String,
    expires: Instant,
}
fn id() -> String {
    Uuid::new_v4().simple().to_string()
}
fn key(s: &str) -> Result<&str> {
    if s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()) {
        Ok(s)
    } else {
        Err(INVALID)
    }
}
fn cookie(headers: &HeaderMap, private: bool) -> Result<&str> {
    headers
        .get(header::COOKIE)
        .and_then(|h| h.to_str().ok())
        .and_then(|s| {
            s.split(';').find_map(|p| {
                p.trim().strip_prefix(if private {
                    "vault_session="
                } else {
                    "cinema_session="
                })
            })
        })
        .ok_or(LOGIN)
}
fn auth(device: &str, token: &str) -> String {
    let mut value = format!(
        r#"MediaBrowser Client="Cinema", Device="Web", DeviceId="{device}", Version="{}""#,
        env!("CARGO_PKG_VERSION")
    );
    if !token.is_empty() {
        value.push_str(&format!(r#", Token="{token}""#));
    }
    value
}
impl Server {
    async fn user(&self, h: &HeaderMap) -> Result<User> {
        let mut sessions = self.sessions.lock().await;
        sessions.retain(|_, u| u.expires > Instant::now());
        sessions.get(cookie(h, self.private)?).cloned().ok_or(LOGIN)
    }
    fn request(&self, u: &User, m: Method, path: &str) -> RequestBuilder {
        self.client
            .request(m, format!("{}{path}", self.base))
            .header(header::AUTHORIZATION, auth(&u.device, &u.token))
    }
    async fn verify(&self, u: &User) -> Result<Value> {
        let v = read(self.request(u, Method::GET, "/Users/Me")).await?;
        if v["Id"] != u.id || v["Policy"]["IsDisabled"] == true {
            return Err(LOGIN);
        }
        Ok(v)
    }
    async fn admin(&self, h: &HeaderMap) -> Result<User> {
        let u = self.user(h).await?;
        if self.verify(&u).await?["Policy"]["IsAdministrator"] != true {
            return Err(DENIED);
        }
        Ok(u)
    }
}
async fn checked(r: RequestBuilder) -> Result<reqwest::Response> {
    let response = r.timeout(Duration::from_secs(18)).send().await?;
    match response.status() {
        x if x.is_success() => Ok(response),
        StatusCode::UNAUTHORIZED => Err(LOGIN),
        StatusCode::FORBIDDEN => Err(DENIED),
        StatusCode::NOT_FOUND => Err(Fault(StatusCode::NOT_FOUND, "影片不存在或无权限")),
        _ => Err(UPSTREAM),
    }
}
async fn read(r: RequestBuilder) -> Result<Value> {
    Ok(checked(r).await?.json().await?)
}
#[derive(Deserialize)]
struct Login {
    username: String,
    password: String,
}
async fn sign_in(State(s): State<App>, Json(payload): Json<Login>) -> Result<Response> {
    if payload.username.trim().is_empty()
        || payload.username.len() > 128
        || payload.password.len() > 512
    {
        return Err(INVALID);
    }
    {
        let mut attempts = s.attempts.lock().await;
        attempts.retain(|t| t.elapsed() < Duration::from_secs(60));
        if attempts.len() >= 15 {
            return Err(Fault(
                StatusCode::TOO_MANY_REQUESTS,
                "尝试次数过多，请稍后再试",
            ));
        }
        attempts.push(Instant::now());
    }
    let device = id();
    let data = read(
        s.client
            .post(format!("{}/Users/AuthenticateByName", s.base))
            .header(header::AUTHORIZATION, auth(&device, ""))
            .json(&json!({"Username":payload.username.trim(),"Pw":payload.password})),
    )
    .await
    .map_err(|e| {
        if e.0 == StatusCode::UNAUTHORIZED {
            Fault(e.0, "账号或密码不正确")
        } else {
            e
        }
    })?;
    let u = User {
        id: data["User"]["Id"].as_str().ok_or(UPSTREAM)?.to_owned(),
        name: payload.username,
        token: data["AccessToken"]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or(UPSTREAM)?
            .to_owned(),
        device,
        expires: Instant::now() + Duration::from_secs(43200),
    };
    let sid = id();
    let out = session_info(&s, &u, &data["User"]).await?;
    let mut sessions = s.sessions.lock().await;
    sessions.retain(|_, u| u.expires > Instant::now());
    if sessions.len() >= 256 {
        return Err(Fault(StatusCode::SERVICE_UNAVAILABLE, "会话数量已达上限"));
    }
    sessions.insert(sid.clone(), u);
    let name = if s.private {
        "vault_session"
    } else {
        "cinema_session"
    };
    let secure = if s.origins.secure() { "; Secure" } else { "" };
    Ok((
        [(
            header::SET_COOKIE,
            format!("{name}={sid}; Max-Age=43200; Path=/; HttpOnly; SameSite=Strict{secure}"),
        )],
        Json(out),
    )
        .into_response())
}
async fn session_info(s: &Server, u: &User, info: &Value) -> Result<Value> {
    let admin = info["Policy"]["IsAdministrator"] == true;
    Ok(json!({"name":u.name,"private":s.private,
        "request":!s.private && downloads::allowed(s,info).await?,
        "admin": !s.private && admin && s.jobs.is_some(),
        "discover": admin && s.discovery.is_some()}))
}
async fn me(State(s): State<App>, h: HeaderMap) -> Api {
    let u = s.user(&h).await?;
    let info = s.verify(&u).await?;
    Ok(Json(session_info(&s, &u, &info).await?))
}
async fn sign_out(State(s): State<App>, h: HeaderMap) -> impl IntoResponse {
    let old = {
        s.sessions
            .lock()
            .await
            .remove(cookie(&h, s.private).unwrap_or(""))
    };
    if let Some(u) = old {
        let _ = checked(s.request(&u, Method::POST, "/Sessions/Logout")).await;
    }
    (
        [(
            header::SET_COOKIE,
            if s.private {
                "vault_session=; Max-Age=0; Path=/; HttpOnly; SameSite=Strict"
            } else {
                "cinema_session=; Max-Age=0; Path=/; HttpOnly; SameSite=Strict"
            },
        )],
        StatusCode::NO_CONTENT,
    )
}
#[derive(RustEmbed)]
#[folder = "web/dist/"]
struct Assets;
async fn files(req: Request) -> Response {
    let path = req.uri().path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };
    if let Some(a) = Assets::get(path) {
        (
            [(
                header::CONTENT_TYPE,
                mime_guess::from_path(path)
                    .first_or_octet_stream()
                    .to_string(),
            )],
            a.data,
        )
            .into_response()
    } else {
        StatusCode::NOT_FOUND.into_response()
    }
}
async fn guard(State(s): State<App>, req: Request, next: Next) -> Response {
    if !matches!(*req.method(), Method::GET | Method::HEAD) && !s.origins.allows(req.headers()) {
        return DENIED.into_response();
    }
    // Decoder code stays in dedicated, fixed, same-origin workers. Only the
    // HEVC worker imports a companion JS file and WASM from this site.
    let codec_worker = matches!(
        req.uri().path(),
        "/assets/dolby.worker.js"
            | "/assets/dts.worker.js"
            | "/assets/truehd.worker.js"
            | "/assets/aac.worker.js"
            | "/assets/prores.worker.js"
    );
    let hevc_worker = req.uri().path() == "/assets/hevc/decode-worker.js";
    let mut resp = next.run(req).await;
    for (name, value) in [
        ("x-content-type-options", "nosniff"),
        ("cache-control", "private, no-store"),
        ("referrer-policy", "no-referrer"),
        (
            "content-security-policy",
            if hevc_worker {
                "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self'; worker-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
            } else if codec_worker {
                "default-src 'none'; script-src 'wasm-unsafe-eval'; worker-src 'none'; connect-src 'none'; frame-ancestors 'none'; base-uri 'none'; form-action 'none'"
            } else {
                "default-src 'self'; style-src 'self' 'unsafe-inline'; media-src 'self' blob:; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'self'"
            },
        ),
    ] {
        resp.headers_mut().insert(name, value.parse().unwrap());
    }
    resp
}
// Used only by the host updater via docker exec. No account or title is returned.
async fn idle(
    State(s): State<App>,
    axum::extract::ConnectInfo(peer): axum::extract::ConnectInfo<SocketAddr>,
) -> Result<StatusCode> {
    if !peer.ip().is_loopback() {
        return Ok(StatusCode::NOT_FOUND);
    }
    let mut sessions = s.playing.lock().await;
    sessions.retain(|_, last| last.elapsed() < Duration::from_secs(120));
    if !sessions.is_empty() {
        return Ok(StatusCode::CONFLICT);
    }
    drop(sessions);
    if let Some(q) = &s.jobs
        && q.busy().await?
    {
        return Ok(StatusCode::CONFLICT);
    }
    Ok(StatusCode::NO_CONTENT)
}
fn router(state: App) -> Router {
    let private = state.private;
    let core = Router::new()
        .route(
            "/api/mode",
            get(move || async move { Json(json!({"private":private})) }),
        )
        .route("/internal/idle", get(idle))
        .route("/healthz", get(|| async { "ok" }))
        .route("/api/session", get(me).post(sign_in).delete(sign_out))
        .route("/api/items", get(media::items))
        .route("/api/art/{item}/{kind}", get(media::art))
        .route("/api/favorites/{item}", post(media::favorite))
        .route("/api/play/{item}", post(media::start))
        .route("/api/file/{item}/{source}", get(media::stream))
        .route("/api/sub/{item}/{source}/{index}", get(media::subtitle))
        .route("/api/events/{item}", post(media::report))
        .route("/api/genres", get(media::genres))
        .route("/api/studios", get(media::studios))
        .route("/api/password", post(family::password))
        .route("/api/scan", post(family::scan));
    let core = if state.discovery.is_some() {
        let prefix = if private {
            "/api/vault"
        } else {
            "/api/discovery"
        };
        let catalog = vault::routes().merge(downloads::discovery_preview());
        core.nest(
            prefix,
            if private {
                catalog.merge(downloads::vault_routes())
            } else {
                catalog
            },
        )
    } else {
        core
    };
    let routes = if private {
        core
    } else {
        core.merge(family::routes())
            .merge(trash::routes())
            .merge(downloads::routes())
    };
    routes
        .fallback(files)
        .layer(DefaultBodyLimit::max(4_000_000))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .with_state(state)
}
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let listen: SocketAddr = env::var("CINEMA_LISTEN")
        .unwrap_or_else(|_| "127.0.0.1:8080".into())
        .parse()?;
    let mut local = listen;
    local.set_ip(if listen.is_ipv4() {
        std::net::Ipv4Addr::LOCALHOST.into()
    } else {
        std::net::Ipv6Addr::LOCALHOST.into()
    });
    if env::args().nth(1).as_deref() == Some("idle") {
        let status = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(5))
            .build()?
            .get(format!("http://{local}/internal/idle"))
            .send()
            .await?
            .status();
        match status {
            StatusCode::NO_CONTENT => return Ok(()),
            StatusCode::CONFLICT => std::process::exit(75),
            _ => anyhow::bail!("Unable to determine activity"),
        }
    }
    if env::args().nth(1).as_deref() == Some("health") {
        if env::var_os("CINEMA_INCOMING").is_some() {
            tokio::net::UnixStream::connect(env::var("CINEMA_TRANSFER_SOCKET")?).await?;
        } else {
            Client::builder()
                .no_proxy()
                .timeout(Duration::from_secs(5))
                .build()?
                .get(format!("http://{local}/healthz"))
                .send()
                .await?
                .error_for_status()?;
        }
        return Ok(());
    }
    if env::args().nth(1).as_deref() == Some("transfer") {
        return downloads::worker().await;
    }
    let origin = env::var("CINEMA_ORIGIN").unwrap_or_else(|_| format!("http://{listen}"));
    let extra = env::var("CINEMA_EXTRA_ORIGINS").unwrap_or_default();
    let media = PathBuf::from(
        env::var("CINEMA_MEDIA_ROOT").unwrap_or_else(|_| "/srv/cinema/family".into()),
    );
    let private = env::var("CINEMA_PRIVATE").as_deref() == Ok("true");
    let origins = origins::TrustedOrigins::new(&origin, &extra, private)?;
    if private {
        anyhow::ensure!(
            env::var_os("CINEMA_STATE_DIR").is_none()
                && env::var_os("CINEMA_TRANSFER_SOCKET").is_none()
                && env::var_os("CINEMA_JELLYFIN_URL").is_some()
                && media == std::path::Path::new("/srv/cinema/vault"),
            "private deployment requires isolated mounts, a separate upstream and loopback"
        );
    }
    let switch = if private {
        "CINEMA_VAULT_DISCOVERY"
    } else {
        "CINEMA_FAMILY_DISCOVERY"
    };
    let discovery = if env::var(switch).as_deref() == Ok("true") {
        Some(vault::Discovery::new()?)
    } else {
        None
    };
    let jobs = downloads::Queue::open(&media, private && discovery.is_some())?;
    anyhow::ensure!(
        discovery.is_none() || jobs.is_some(),
        "discovery requires a configured download queue"
    );
    let server = Arc::new(Server {
        client: Client::builder()
            .connect_timeout(Duration::from_secs(6))
            .read_timeout(Duration::from_secs(45))
            .redirect(reqwest::redirect::Policy::none())
            .build()?,
        origins,
        base: env::var("CINEMA_JELLYFIN_URL")
            .unwrap_or_else(|_| "http://127.0.0.1:8096".into())
            .trim_end_matches('/')
            .to_owned(),
        attempts: Mutex::default(),
        removals: Mutex::default(),
        recycle: Mutex::default(),
        sessions: Mutex::default(),
        playing: Mutex::default(),
        media,
        private,
        discovery,
        jobs,
    });
    let listener = tokio::net::TcpListener::bind(listen).await?;
    println!("Cinema listening on {listen}");
    axum::serve(
        listener,
        router(server).into_make_service_with_connect_info::<SocketAddr>(),
    )
    .await?;
    Ok(())
}
