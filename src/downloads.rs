use super::*;
use anyhow::{Context, ensure};
use rusqlite::{Connection, params};
use serde::{Serialize, de::DeserializeOwned};
use std::{os::unix::fs::MetadataExt, path::Path as FsPath};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};
mod batch;
mod catalog;
mod engine;
mod library;
pub use engine::worker;

const TRANSFER: Fault = Fault(
    StatusCode::SERVICE_UNAVAILABLE,
    "下载服务不可用，或资源无效、缺少做种者、文件类型不受支持",
);
const SPACE: Fault = Fault(
    StatusCode::CONFLICT,
    "空间不足，请先手动清理磁盘或取消其他任务",
);
const STALE: Fault = Fault(
    StatusCode::CONFLICT,
    "任务已变更、重复或预览已过期，请刷新重试",
);
impl From<rusqlite::Error> for Fault {
    fn from(_: rusqlite::Error) -> Self {
        TRANSFER
    }
}

#[derive(Clone, Copy, Deserialize, Serialize)]
struct Limits {
    down: u32,
    up: u32,
    peers: u16,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            down: 5120,
            up: 512,
            peers: 32,
        }
    }
}
impl Limits {
    fn valid(self) -> bool {
        (64..=262144).contains(&self.down)
            && (16..=65536).contains(&self.up)
            && (1..=128).contains(&self.peers)
    }
    fn load(db: &Connection) -> Result<Self> {
        let limits: Self =
            db.query_row("SELECT down,up,peers FROM limits WHERE id=1", [], |r| {
                Ok(Self {
                    down: r.get(0)?,
                    up: r.get(1)?,
                    peers: r.get(2)?,
                })
            })?;
        if !limits.valid() {
            return Err(INVALID);
        }
        Ok(limits)
    }
}
async fn save_limits(State(s): State<App>, h: HeaderMap, Json(l): Json<Limits>) -> Api {
    s.admin(&h).await?;
    if !l.valid() {
        return Err(INVALID);
    }
    queue(&s)?.store.lock().await.db.execute(
        "UPDATE limits SET down=?1,up=?2,peers=?3 WHERE id=1",
        params![l.down, l.up, l.peers],
    )?;
    Ok(Json(json!(l)))
}
#[derive(Serialize, Deserialize)]
struct Command {
    limits: Limits,
    source: String,
    job: String,
    hash: String,
    reserve: u64,
}
#[derive(Serialize, Deserialize, Default, Clone)]
struct Progress {
    bytes: u64,
    down: u64,
    up: u64,
    done: bool,
}
#[derive(Serialize, Deserialize)]
struct Plan {
    hash: String,
    raw: String,
    files: Vec<(String, u64)>,
}
fn companion(name: &str) -> bool {
    name.rsplit_once('.').is_some_and(|(_, ext)| {
        matches!(
            ext.to_ascii_lowercase().as_str(),
            "nfo" | "txt" | "jpg" | "jpeg" | "png" | "sfv"
        )
    })
}
impl Plan {
    fn media_only(&self) -> Self {
        Self {
            files: self
                .files
                .iter()
                .filter(|(name, _)| !companion(name))
                .cloned()
                .collect(),
            hash: String::new(),
            raw: String::new(),
        }
    }
    fn check(&self) -> anyhow::Result<()> {
        ensure!(!self.files.is_empty() && self.files.len() <= 4096);
        let mut video = false;
        let mut seen = std::collections::HashSet::new();
        let mut total = 0u64;
        for (name, n) in &self.files {
            ensure!(
                name.len() <= 900
                    && name.split('/').count() <= 12
                    && name.split('/').all(valid_name)
                    && seen.insert(name)
            );
            match name
                .rsplit_once('.')
                .context("type")?
                .1
                .to_ascii_lowercase()
                .as_str()
            {
                "mkv" | "mp4" | "m4v" | "mov" | "webm" | "avi" | "ts" | "m2ts" => video = true,
                "srt" | "ass" | "ssa" | "vtt" => {}
                _ if companion(name) && *n <= 4 * 1024 * 1024 => {}
                _ => anyhow::bail!("unsupported file"),
            }
            ensure!(*n > 0);
            total = total.checked_add(*n).context("size")?;
        }
        ensure!(video && total <= i64::MAX as u64);
        Ok(())
    }
    fn total(&self) -> u64 {
        self.files.iter().map(|f| f.1).sum()
    }
}
fn valid_name(n: &str) -> bool {
    !n.starts_with('.')
        && !n.trim().is_empty()
        && n.len() <= 240
        && !n
            .chars()
            .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))
}
fn inspect_tree(path: &FsPath, p: &Plan, complete: bool) -> anyhow::Result<()> {
    ensure!(path.symlink_metadata()?.is_dir());
    let mut expected: HashMap<_, _> = p
        .files
        .iter()
        .map(|(n, len)| (path.join(n), *len))
        .collect();
    let mut stack = vec![path.to_owned()];
    while let Some(dir) = stack.pop() {
        for e in dir.read_dir()? {
            let name = e?.path();
            let meta = name.symlink_metadata()?;
            if meta.is_dir() {
                ensure!(expected.keys().any(|f| f.starts_with(&name)));
                stack.push(name);
            } else {
                ensure!(meta.is_file() && meta.nlink() == 1);
                let size = expected.remove(&name).context("unexpected file")?;
                ensure!(if complete {
                    meta.len() == size
                } else {
                    meta.len() <= size
                });
            }
        }
    }
    ensure!(!complete || expected.is_empty());
    Ok(())
}
fn needed(path: &FsPath, p: &Plan) -> anyhow::Result<u64> {
    if !path.try_exists()? {
        return Ok(p.total());
    }
    inspect_tree(path, p, false)?;
    let mut left = p.total();
    for (name, n) in &p.files {
        if let Ok(m) = path.join(name).symlink_metadata() {
            left -= (*n).min(m.blocks() * 512)
        }
    }
    Ok(left)
}
async fn send<T: Serialize>(s: &mut UnixStream, v: &T) -> anyhow::Result<()> {
    let mut data = serde_json::to_vec(v)?;
    data.push(b'\n');
    s.write_all(&data).await?;
    Ok(())
}
async fn recv<T: DeserializeOwned, S: tokio::io::AsyncRead + Unpin>(
    r: &mut BufReader<S>,
) -> anyhow::Result<T> {
    let mut buf = vec![];
    r.take(9_000_000).read_until(b'\n', &mut buf).await?;
    ensure!(buf.last() == Some(&b'\n'));
    Ok(serde_json::from_slice(&buf)?)
}
struct Preview {
    discovery: bool,
    owner: String,
    created: Instant,
    plan: Plan,
}
struct Store {
    db: Connection,
    previews: HashMap<String, Preview>,
    progress: HashMap<String, Progress>,
    pending: std::collections::VecDeque<(String, String, User)>,
}
pub struct Queue {
    socket: String,
    base: PathBuf,
    reserve: u64,
    store: Mutex<Store>,
    slot: tokio::sync::Semaphore,
    cursor: Mutex<library::Cursor>,
}
impl Queue {
    pub async fn busy(&self) -> Result<bool> {
        Ok(self.store.lock().await.db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE state IN ('queued','running','stopping','importing'))",[],|r|r.get(0))?)
    }
    pub async fn release_movie(&self, title: &str) -> Result<()> {
        self.store.lock().await.db.execute("UPDATE jobs SET hash=id,state='removed' WHERE target='Movies' AND title=?1 AND state IN ('imported','archived')",[title])?;
        Ok(())
    }
    pub fn open(media: &FsPath, vault: bool) -> anyhow::Result<Option<Self>> {
        let (state, socket) = if vault {
            (
                PathBuf::from("/var/lib/cinema/vault"),
                String::from("/run/vault/transfer.sock"),
            )
        } else {
            let Some(state) = env::var_os("CINEMA_STATE_DIR") else {
                return Ok(None);
            };
            (PathBuf::from(state), env::var("CINEMA_TRANSFER_SOCKET")?)
        };
        let reserve = env::var("CINEMA_RESERVE_GIB")
            .unwrap_or_else(|_| "10".into())
            .parse::<u64>()?
            .checked_mul(1 << 30)
            .context("reserve")?;
        let root = if vault {
            media.join("library/Downloads")
        } else {
            media.to_path_buf()
        };
        let media = &root;
        let base = media.join("incoming").canonicalize()?;
        ensure!(!vault || base == media.join("incoming"));
        ensure!(base.metadata()?.dev() == media.join("library").metadata()?.dev());
        let db = Connection::open(state.join("jobs.sqlite"))?;
        db.execute_batch("BEGIN IMMEDIATE;
    CREATE TABLE IF NOT EXISTS jobs(id TEXT PRIMARY KEY, hash TEXT UNIQUE, title TEXT, target TEXT, size INTEGER, plan TEXT, state TEXT, run TEXT);
    UPDATE jobs SET state='paused' WHERE state IN ('running','queued','stopping');
    CREATE TABLE IF NOT EXISTS limits(id INTEGER PRIMARY KEY CHECK(id=1),down INTEGER,up INTEGER,peers INTEGER);
    INSERT OR IGNORE INTO limits VALUES(1,5120,512,32);
    CREATE TABLE IF NOT EXISTS requesters(uid TEXT PRIMARY KEY);
    CREATE TABLE IF NOT EXISTS job_owners(job TEXT PRIMARY KEY,uid TEXT NOT NULL);
    CREATE TABLE IF NOT EXISTS imports(job TEXT PRIMARY KEY,file TEXT NOT NULL,dev INTEGER NOT NULL,ino INTEGER NOT NULL,item TEXT);
    PRAGMA user_version=4; COMMIT;")?;
        library::recover(&db, &base)?;
        Ok(Some(Self {
            socket,
            base,
            reserve,
            store: Mutex::new(Store {
                db,
                previews: HashMap::new(),
                progress: HashMap::new(),
                pending: Default::default(),
            }),
            slot: tokio::sync::Semaphore::new(1),
            cursor: Mutex::default(),
        }))
    }
    async fn connect(&self, c: Command) -> anyhow::Result<BufReader<UnixStream>> {
        let mut s = UnixStream::connect(&self.socket).await?;
        send(&mut s, &c).await?;
        Ok(BufReader::new(s))
    }
    fn disk(&self, state: &Store, skip: &str) -> Result<Value> {
        let mut reserved = 0u64;
        let mut sql = state.db.prepare(
            "SELECT id,plan,size FROM jobs WHERE state IN ('queued','running','stopping') AND id != ?1",
        )?;
        let rows = sql.query_map([skip], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, u64>(2)?,
            ))
        })?;
        for row in rows {
            let (job, raw, size) = row?;
            let p: Plan = serde_json::from_str(&raw).map_err(|_| TRANSFER)?;
            reserved = reserved.saturating_add(if p.files.is_empty() {
                size
            } else {
                needed(&self.base.join(key(&job)?), &p).map_err(|_| TRANSFER)?
            });
        }
        let total = fs2::total_space(&self.base).map_err(|_| TRANSFER)?;
        let free = fs2::available_space(&self.base).map_err(|_| TRANSFER)?;
        Ok(
            json!({"total":total,"free":free,"used":total-free,"reserve":self.reserve,"reserved":reserved,"available":free.saturating_sub(self.reserve).saturating_sub(reserved)}),
        )
    }
    fn fit(&self, state: &Store, job: &str, p: &Plan) -> Result<()> {
        let left = if p.files.is_empty() {
            state
                .db
                .query_row("SELECT size FROM jobs WHERE id=?1", [job], |r| {
                    r.get::<_, u64>(0)
                })?
        } else {
            needed(&self.base.join(key(job)?), p).map_err(|_| TRANSFER)?
        };
        let disk = self.disk(state, job)?;
        if left > disk["available"].as_u64().unwrap_or(0)
            || disk["free"].as_u64().unwrap_or(0) <= self.reserve
        {
            return Err(SPACE);
        }
        Ok(())
    }
}
fn queue(s: &Server) -> Result<&Queue> {
    s.jobs.as_ref().ok_or(DENIED)
}
fn eligible(info: &Value) -> bool {
    let p = &info["Policy"];
    p["IsAdministrator"] == false
        && p["IsDisabled"] != true
        && p["EnableUserPreferenceAccess"] == true
        && p["EnableMediaPlayback"] == true
        && p["EnableAllFolders"] == true
}
pub async fn allowed(s: &Server, info: &Value) -> Result<bool> {
    let Some(q) = s.jobs.as_ref() else {
        return Ok(false);
    };
    if info["Policy"]["IsAdministrator"] == true {
        return Ok(true);
    }
    if s.private || !eligible(info) {
        return Ok(false);
    }
    let uid = key(info["Id"].as_str().ok_or(UPSTREAM)?)?;
    Ok(q.store.lock().await.db.query_row(
        "SELECT EXISTS(SELECT 1 FROM requesters WHERE uid=?1)",
        [uid],
        |r| r.get(0),
    )?)
}
async fn requester(s: &Server, h: &HeaderMap) -> Result<(User, bool)> {
    let u = s.user(h).await?;
    let info = s.verify(&u).await?;
    if !allowed(s, &info).await? {
        return Err(DENIED);
    }
    Ok((u, info["Policy"]["IsAdministrator"] == true))
}
#[derive(Deserialize)]
struct Grant {
    enabled: bool,
}
async fn grant(
    State(s): State<App>,
    h: HeaderMap,
    Path(uid): Path<String>,
    Json(g): Json<Grant>,
) -> Api {
    let u = s.admin(&h).await?;
    if key(&uid)? == u.id {
        return Err(DENIED);
    }
    let q = queue(&s)?;
    if g.enabled {
        let info = read(s.request(&u, Method::GET, &format!("/Users/{uid}"))).await?;
        if info["Id"] != uid || !eligible(&info) {
            return Err(DENIED);
        }
        q.store
            .lock()
            .await
            .db
            .execute("INSERT OR IGNORE INTO requesters(uid) VALUES(?1)", [uid])?;
    } else {
        revoke(s.as_ref(), &uid).await?;
    }
    Ok(Json(json!(g.enabled)))
}
pub async fn revoke(s: &Server, uid: &str) -> Result<()> {
    if let Some(q) = &s.jobs {
        let mut st = q.store.lock().await;
        st.previews.retain(|_, v| v.owner != uid);
        let tx = st.db.transaction()?;
        tx.execute("DELETE FROM requesters WHERE uid=?1", [uid])?;
        tx.execute("UPDATE jobs SET state=CASE WHEN state='queued' THEN 'paused' ELSE 'stopping' END WHERE state IN ('queued','running') AND id IN (SELECT job FROM job_owners WHERE uid=?1)",[uid])?;
        tx.commit()?;
        st.pending.retain(|v| v.2.id != uid);
    }
    Ok(())
}
pub fn discovery_preview() -> Router<App> {
    Router::new().route("/preview", post(preview::<true>))
}
pub fn vault_routes() -> Router<App> {
    Router::new()
        .route("/jobs", get(list).post(confirm))
        .route("/limits", post(save_limits))
        .route("/discard/{job}", post(discard))
        .route("/jobs/{job}/{action}", post(control))
}
pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/batch", post(batch::accept))
        .route("/api/jobs", get(list).post(confirm))
        .route("/api/preview", post(preview::<false>))
        .route("/api/limits", post(save_limits))
        .route("/api/requesters/{uid}", post(grant))
        .route("/api/discard/{job}", post(discard))
        .merge(catalog::routes())
        .route("/api/jobs/{job}/{action}", post(control))
}
async fn list(State(s): State<App>, h: HeaderMap) -> Api {
    let (u, admin) = requester(&s, &h).await?;
    let q = queue(&s)?;
    let mut pending = HashMap::new();
    let response = {
        let state = q.store.lock().await;
        let mut sql=state.db.prepare("SELECT j.id,j.title,j.size,j.state,j.target,i.file,i.item,i.dev,i.ino,j.run FROM jobs j LEFT JOIN imports i ON j.id=i.job WHERE j.state!='archived' AND (?1 OR j.id IN (SELECT job FROM job_owners WHERE uid=?2)) ORDER BY j.rowid DESC")?;
        let mut records = sql.query(params![admin, u.id])?;
        let mut rows = Vec::new();
        while let Some(row) = records.next()? {
            let job: String = row.get(0)?;
            let title: String = row.get(1)?;
            let mut status: String = row.get(3)?;
            let target: String = row.get(4)?;
            let mut media_id = None;
            if status == "imported"
                && let Some(file) = row.get::<_, Option<String>>(5)?
                && valid_name(&title)
                && matches!(target.as_str(), "Movies" | "Series")
                && file.split('/').all(valid_name)
            {
                let folder = q
                    .base
                    .parent()
                    .ok_or(TRANSFER)?
                    .join("library")
                    .join(&target)
                    .join(library::relative(&target, &title));
                let path = folder.join(file);
                if library::same_folder(&folder, row.get(7)?, row.get(8)?)
                    && path.is_file()
                    && path.canonicalize().ok().as_ref() == Some(&path)
                {
                    media_id = row.get::<_, Option<String>>(6)?;
                    if media_id.is_none() {
                        pending.insert(path, job.clone());
                    }
                } else {
                    status = "unavailable".to_string();
                }
            }
            let run: String = row.get(9)?;
            let position = if status == "queued" {
                state
                    .pending
                    .iter()
                    .position(|j| j.0 == job && j.1 == run)
                    .map(|i| i + 1)
            } else {
                None
            };
            rows.push(json!({"position":position,"id":job,"title":title,"size":row.get::<_,u64>(2)?,"state":status,"target":target,"item":media_id,"progress":state.progress.get(&job)}));
        }
        rows.sort_by_key(|j| match j["state"].as_str() {
            Some("running" | "stopping" | "importing") => 0,
            Some("queued") => j["position"].as_u64().unwrap_or(u64::MAX - 1),
            _ => u64::MAX,
        });
        json!({"disk":q.disk(&state,"")?,"jobs":rows,"limits":Limits::load(&state.db)?})
    };
    if !pending.is_empty() {
        tokio::spawn(async move {
            let _ = library::poll(&s, u, pending).await;
        });
    }
    Ok(Json(response))
}
#[derive(Deserialize)]
struct Input {
    source: String,
}
async fn inspect_source(q: &Queue, source: String) -> Result<Plan> {
    let mut r = q
        .connect(Command {
            source,
            limits: Limits::default(),
            job: String::new(),
            hash: String::new(),
            reserve: 0,
        })
        .await
        .map_err(|_| TRANSFER)?;
    let p: Plan = tokio::time::timeout(Duration::from_secs(65), recv(&mut r))
        .await
        .map_err(|_| TRANSFER)?
        .map_err(|_| TRANSFER)?;
    p.check().map_err(|_| INVALID)?;
    Ok(p)
}
async fn preview<const DISCOVERY: bool>(
    State(s): State<App>,
    h: HeaderMap,
    Json(input): Json<Input>,
) -> Api {
    let (user, admin) = requester(&s, &h).await?;
    if DISCOVERY && !admin {
        return Err(DENIED);
    }
    if DISCOVERY
        && !input
            .source
            .strip_prefix("btih:")
            .is_some_and(vault::valid_hash)
    {
        return Err(INVALID);
    }
    if input.source.starts_with("ia-") || input.source.starts_with("discard:") {
        return Err(INVALID);
    }
    let q = queue(&s)?;
    let p = inspect_source(q, input.source).await?;
    if DISCOVERY && !single_video(&p) {
        return Err(Fault(
            StatusCode::BAD_REQUEST,
            "该资源包含多个视频，发现页仅允许逐片确认。",
        ));
    }
    let mut st = q.store.lock().await;
    st.previews
        .retain(|_, v| v.created.elapsed().as_secs() < 600 && v.owner != user.id);
    if st.previews.len() >= 6 {
        return Err(STALE);
    }
    let token = id();
    let out = json!({"preview":token,"size":p.total(),"files":p.files,"disk":q.disk(&st,"")?});
    st.previews.insert(
        token,
        Preview {
            discovery: DISCOVERY,
            owner: user.id,
            created: Instant::now(),
            plan: p,
        },
    );
    Ok(Json(out))
}
#[derive(Deserialize)]
struct Confirmation {
    preview: String,
    title: String,
    target: String,
    authorized: bool,
}
// Browse feeds may omit the year or use an alias. Keep subsequent episodes
// in the same directory as the first request for this IMDb series.
fn series_folder(db: &Connection, target: &str, title: &str) -> Result<String> {
    if target == "Series"
        && let Some((show, _, _)) = library::series_parts(title)
        && let Some((_, imdb)) = show.rsplit_once(" [imdbid-")
    {
        let marker = format!(" [imdbid-{imdb} S");
        let mut sql=db.prepare("SELECT title FROM jobs WHERE target='Series' AND instr(title,?1)>0 AND state NOT IN ('removed','discarded') ORDER BY rowid")?;
        let mut rows = sql.query([marker])?;
        while let Some(r) = rows.next()? {
            let saved: String = r.get(0)?;
            if let Some((prefix, _, _)) = library::series_parts(&saved)
                && prefix.ends_with(imdb)
            {
                let result = format!("{}{}", prefix, &title[show.len()..]);
                if !valid_name(&result) {
                    return Err(INVALID);
                }
                return Ok(result);
            }
        }
    }
    Ok(title.to_owned())
}
fn check_destination(q: &Queue, db: &Connection, target: &str, title: &str) -> Result<()> {
    let dest = library::destination(&q.base, target, title).map_err(|_| TRANSFER)?;
    if let Some((show, season, _)) = library::series_parts(title)
        && target == "Series"
    {
        let pack = format!("{show} S{season}");
        if db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE target='Series' AND (title=?1 OR (?1=?2 AND substr(title,1,length(?1)+1)=?1||'E')) AND state NOT IN ('removed','discarded'))",params![pack,title],|r|r.get::<_,bool>(0))?{
            return Err(Fault(StatusCode::CONFLICT,"该季已有整季或分集任务，请查看下载记录"));
        }
    }
    if dest.try_exists().map_err(|_|TRANSFER)? || db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE title=?1 AND target=?2 AND (state IN ('queued','running','stopping','review','paused','error','cancelled','imported','importing') OR (state='archived' AND hash!=id)))",params![title,target],|r|r.get::<_,bool>(0))?{
        return Err(Fault(StatusCode::CONFLICT,"已存在同名目录或任务，请更换名称"));
    }

    if let Some((_, tag)) = title.rsplit_once(" [imdbid-tt") {
        let suffix = format!(" [imdbid-tt{tag}");
        if db.query_row("SELECT EXISTS(SELECT 1 FROM jobs WHERE target=?1 AND substr(title,-length(?2))=?2 AND state NOT IN ('discarded','removed') AND hash!=id)",params![target,suffix],|r|r.get::<_,bool>(0))?{return Err(STALE)}
    }
    Ok(())
}
fn enqueue(st: &mut Store, s: &App, entry: (String, String, User)) {
    st.pending.push_back(entry);
    tokio::spawn(execute(s.clone()));
}
fn single_video(p: &Plan) -> bool {
    p.media_only()
        .files
        .iter()
        .filter(|(name, _)| {
            !matches!(
                name.rsplit('.')
                    .next()
                    .unwrap_or_default()
                    .to_ascii_lowercase()
                    .as_str(),
                "srt" | "ass" | "ssa" | "vtt"
            )
        })
        .count()
        == 1
}
async fn confirm(State(s): State<App>, h: HeaderMap, Json(c): Json<Confirmation>) -> Api {
    let (u, admin) = requester(&s, &h).await?;
    let q = queue(&s)?;
    if !c.authorized || !matches!(c.target.as_str(), "Movies" | "Series") || !valid_name(&c.title) {
        return Err(INVALID);
    }
    let mut st = q.store.lock().await;
    let prev = st
        .previews
        .get(&c.preview)
        .filter(|v| v.owner == u.id && v.created.elapsed().as_secs() < 600)
        .ok_or(STALE)?;
    if prev.discovery && (!admin || c.target != "Movies") {
        return Err(DENIED);
    }
    let p = &prev.plan;
    let job = id();
    let run = id();
    let title = series_folder(&st.db, &c.target, &c.title)?;
    check_destination(q, &st.db, &c.target, &title)?;
    q.fit(&st, &job, p)?;
    let raw = serde_json::to_string(p).map_err(|_| TRANSFER)?;
    let hash = p.hash.clone();
    let total = p.total();
    let tx = st.db.transaction()?;
    if !admin
        && !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM requesters WHERE uid=?1)",
            [&u.id],
            |r| r.get::<_, bool>(0),
        )?
    {
        return Err(DENIED);
    }
    let count = tx.execute(
        "INSERT OR IGNORE INTO jobs VALUES(?1,?2,?3,?4,?5,?6,'queued',?7)",
        params![job, hash, title, c.target, total, raw, run],
    )?;
    if count == 0 {
        return Err(STALE);
    }
    tx.execute(
        "INSERT INTO job_owners(job,uid) VALUES(?1,?2)",
        params![job, u.id],
    )?;
    tx.commit()?;
    st.previews.remove(&c.preview);
    enqueue(&mut st, &s, (job.clone(), run, u));
    Ok(Json(json!({"id":job})))
}

#[derive(Deserialize)]
struct DeleteFiles {
    confirm: String,
}
async fn discard(
    State(s): State<App>,
    h: HeaderMap,
    Path(job): Path<String>,
    Json(body): Json<DeleteFiles>,
) -> Api {
    s.admin(&h).await?;
    let q = queue(&s)?;
    let job = key(&job)?;
    // Hold both gates until the worker has finished. A resume cannot race cleanup.
    let _permit = q
        .slot
        .try_acquire()
        .map_err(|_| Fault(StatusCode::CONFLICT, "请先暂停下载中的任务"))?;
    let st = q.store.lock().await;
    let raw: String = st
        .db
        .query_row(
            "SELECT plan FROM jobs WHERE id=?1 AND title=?2 AND state='cancelled'",
            params![job, body.confirm],
            |r| r.get(0),
        )
        .map_err(|_| STALE)?;
    let p: Plan = serde_json::from_str(&raw).map_err(|_| TRANSFER)?;
    if p.files.is_empty() && !q.base.join(job).try_exists().map_err(|_| TRANSFER)? {
        st.db.execute(
            "UPDATE jobs SET state='discarded',hash=id,plan='' WHERE id=?1",
            [job],
        )?;
        return Ok(Json(json!(true)));
    }
    p.check().map_err(|_| TRANSFER)?;
    let mut r = q
        .connect(Command {
            source: format!(
                "discard:{}",
                serde_json::to_string(&p.files).map_err(|_| TRANSFER)?
            ),
            job: job.to_owned(),
            hash: String::new(),
            reserve: 0,
            limits: Limits::default(),
        })
        .await
        .map_err(|_| TRANSFER)?;
    let ok = tokio::time::timeout(Duration::from_secs(45), recv::<bool, _>(&mut r))
        .await
        .map_err(|_| TRANSFER)?
        .map_err(|_| TRANSFER)?;
    if !ok {
        return Err(STALE);
    }
    st.db.execute(
        "UPDATE jobs SET state='discarded',hash=id,plan='' WHERE id=?1",
        [job],
    )?;
    Ok(Json(json!(true)))
}

async fn control(
    State(s): State<App>,
    h: HeaderMap,
    Path((job, action)): Path<(String, String)>,
) -> Api {
    let u = s.admin(&h).await?;
    let q = queue(&s)?;
    key(&job)?;
    let mut st = q.store.lock().await;
    let count=match action.as_str(){
  "forget"=>st.db.execute("UPDATE jobs SET state='archived' WHERE id=?1 AND state IN ('removed','imported','discarded')",[&job])?,
  "pause"=>st.db.execute("UPDATE jobs SET state=CASE state WHEN 'queued' THEN 'paused' ELSE 'stopping' END WHERE id=?1 AND state IN ('running','queued')",[&job])?,
  "resume"|"approve"=>{
   let raw:String=st.db.query_row("SELECT plan FROM jobs WHERE id=?1 AND ((?2='resume' AND state IN ('paused','error','cancelled')) OR (?2='approve' AND state='review'))",params![job,action],|r|r.get(0)).map_err(|_|STALE)?;
   let p:Plan=serde_json::from_str(&raw).map_err(|_|TRANSFER)?;
   q.fit(&st,&job,&p)?;
   let run=id();
   let n=st.db.execute("UPDATE jobs SET state='queued',run=?1 WHERE id=?2",params![run,job])?;
   enqueue(&mut st,&s,(job.clone(),run,u));n
  }
  "cancel"=>st.db.execute("UPDATE jobs SET state='cancelled' WHERE id=?1 AND state IN ('paused','error','review','queued')",[&job])?,
  _=>return Err(INVALID)
 };
    if count != 1 {
        return Err(STALE);
    }
    if matches!(action.as_str(), "pause" | "cancel") {
        st.pending.retain(|v| v.0 != job);
    }
    Ok(Json(json!(true)))
}

async fn run_one(q: &Queue, job: &str, run: &str) -> Result<()> {
    let (plan, target, title, limits) = {
        let state = q.store.lock().await;
        let (raw, target, title): (String, String, String) = state
            .db
            .query_row(
                "SELECT plan,target,title FROM jobs WHERE id=?1 AND run=?2 AND state='queued'",
                params![job, run],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .map_err(|_| STALE)?;
        let p: Plan = serde_json::from_str(&raw).map_err(|_| TRANSFER)?;
        q.fit(&state, job, &p)?;
        state
            .db
            .execute("UPDATE jobs SET state='running' WHERE id=?1", [job])?;
        (p, target, title, Limits::load(&state.db)?)
    };
    let plan = if plan.files.is_empty() {
        batch::resolve(q, job, run, &plan, &target, &title).await?
    } else {
        plan
    };
    let mut r = q
        .connect(Command {
            source: plan.raw.clone(),
            limits,
            hash: plan.hash.clone(),
            job: job.to_string(),
            reserve: q.reserve,
        })
        .await
        .map_err(|_| TRANSFER)?;
    let mut last = Instant::now();
    let mut received = 0;
    loop {
        let p: Progress = tokio::time::timeout(Duration::from_secs(70), recv(&mut r))
            .await
            .map_err(|_| TRANSFER)?
            .map_err(|_| TRANSFER)?;
        let mut st = q.store.lock().await;
        let status: String = st
            .db
            .query_row("SELECT state FROM jobs WHERE id=?1", [job], |r| r.get(0))?;
        if status != "running" {
            return Err(STALE);
        }
        if p.done {
            library::publish(&mut st.db, &q.base, job, &plan, &target, &title)
                .map_err(|_| TRANSFER)?;
            return Ok(());
        }
        if p.bytes > received {
            last = Instant::now();
            received = p.bytes;
        }
        if last.elapsed() > Duration::from_secs(300) {
            return Err(TRANSFER);
        }
        st.progress.insert(job.to_owned(), p);
    }
}
async fn execute(s: App) {
    let q = s.jobs.as_ref().unwrap();
    let Ok(_slot) = q.slot.acquire().await else {
        return;
    };
    let Some((job, run, u)) = q.store.lock().await.pending.pop_front() else {
        return;
    };
    let result = run_one(q, &job, &run).await;
    {
        let mut st = q.store.lock().await;
        st.progress.remove(&job);
        if result.is_err() {
            let _=st.db.execute("UPDATE jobs SET state=CASE state WHEN 'stopping' THEN 'paused' ELSE 'error' END WHERE id=?1 AND run=?2 AND state IN ('running','queued','stopping')",params![job,run]);
        }
    }
    if result.is_ok() {
        *q.cursor.lock().await = library::Cursor::default();
        drop(_slot);
        let _ = checked(s.request(&u, Method::POST, "/Library/Refresh")).await;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn vault_rejects_video_bundles() {
        let mut p = Plan {
            files: vec![
                ("film.mp4".into(), 1),
                ("film.srt".into(), 2),
                ("art.jpg".into(), 3),
            ],
            hash: String::new(),
            raw: String::new(),
        };
        assert!(single_video(&p));
        p.files.push(("extra.MKV".into(), 4));
        assert!(!single_video(&p));
    }
    #[test]
    fn check_paths_and_sizes() {
        let mut p = Plan {
            files: vec![("Movie/film.mkv".into(), 180u64 << 30)],
            raw: String::new(),
            hash: String::new(),
        };
        assert!(p.check().is_ok());
        for name in [
            "/film.mp4",
            "../film.mp4",
            "x/../../film.mp4",
            "a\\x.mkv",
            "x.exe",
            "x.srt",
            ".x.mp4",
        ] {
            p.files[0].0 = name.into();
            assert!(p.check().is_err());
        }
    }
    #[test]
    fn import_requires_complete_regular_files() {
        let root = env::temp_dir().join(id());
        std::fs::create_dir(&root).unwrap();
        let p = Plan {
            files: vec![("file.mkv".into(), 3)],
            raw: String::new(),
            hash: String::new(),
        };
        let path = root.join("file.mkv");
        assert!(inspect_tree(&root, &p, true).is_err());
        std::fs::write(&path, b"abc").unwrap();
        assert!(inspect_tree(&root, &p, true).is_ok());
        let link = root.join("hard");
        std::fs::hard_link(&path, &link).unwrap();
        assert!(inspect_tree(&root, &p, true).is_err());
        std::fs::remove_file(link).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink("other", &path).unwrap();
        assert!(inspect_tree(&root, &p, true).is_err());
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(root).unwrap();
    }
}
