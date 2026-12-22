use super::*;
use anyhow::ensure;
use rustix::fs::{CWD, RenameFlags, renameat_with};
use serde::Serialize;
use std::{
    collections::BTreeMap,
    fs,
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::Path as DiskPath,
};

const UNSAFE: Fault = Fault(
    StatusCode::CONFLICT,
    "仅支持独立目录内的单版本电影。遇到链接、共享目录、文件变化或重名时会停止操作",
);
const PLAYING: Fault = Fault(StatusCode::CONFLICT, "影片正在播放，请停止播放后再试");
type Manifest = BTreeMap<String, (u64, u64, u64, i64, i64)>;
#[derive(Deserialize, Serialize, Debug, PartialEq)]
struct Entry {
    id: String,
    movie: String,
    folder: String,
    title: String,
    video: String,
    bytes: u64,
    files: Manifest,
}
impl Entry {
    fn public(&self) -> Value {
        json!({"id":self.id,"title":self.title,"bytes":self.bytes,"count":self.files.len()})
    }
}
pub struct Ticket {
    user: String,
    entry: Entry,
    time: Instant,
}
fn plain(n: &str) -> bool {
    !n.is_empty()
        && !n.starts_with('.')
        && !n.contains(['/', '\\', ':'])
        && !n.chars().any(char::is_control)
}
fn inspect(folder: &DiskPath, video: &str) -> anyhow::Result<Manifest> {
    ensure!(folder.canonicalize()? == folder && folder.is_dir() && plain(video));
    let (stem, ext) = video
        .rsplit_once('.')
        .ok_or_else(|| anyhow::anyhow!("video extension"))?;
    ensure!(matches!(
        ext.to_ascii_lowercase().as_str(),
        "mp4" | "mkv" | "avi" | "mov" | "m4v" | "webm" | "ts" | "m2ts"
    ));
    let mut files = Manifest::new();
    for e in folder.read_dir()? {
        let name = e?
            .file_name()
            .into_string()
            .map_err(|_| anyhow::anyhow!("filename"))?;
        ensure!(plain(&name) && files.len() < 256);
        let meta = folder.join(&name).symlink_metadata()?;
        ensure!(meta.is_file() && meta.nlink() == 1);
        if name != video {
            let (base, ext) = name
                .rsplit_once('.')
                .ok_or_else(|| anyhow::anyhow!("extension"))?;
            let related = base == stem
                || base
                    .strip_prefix(stem)
                    .is_some_and(|r| r.starts_with(['.', '-']));
            let allowed = match ext.to_ascii_lowercase().as_str() {
                "srt" | "vtt" | "ass" | "ssa" => related,
                "nfo" => base == stem || base == "movie",
                "jpg" | "jpeg" | "png" | "webp" => {
                    related
                        || matches!(
                            base,
                            "poster"
                                | "cover"
                                | "fanart"
                                | "backdrop"
                                | "logo"
                                | "folder"
                                | "thumb"
                        )
                }
                _ => false,
            };
            ensure!(allowed);
        }
        files.insert(
            name,
            (
                meta.dev(),
                meta.ino(),
                meta.len(),
                meta.mtime(),
                meta.mtime_nsec(),
            ),
        );
    }
    ensure!(files.contains_key(video));
    Ok(files)
}
fn roots(s: &Server) -> Result<(PathBuf, PathBuf)> {
    if s.jobs.is_none() {
        return Err(DENIED);
    }
    let lib = s.media.join("library/Movies");
    let bin = s.media.join(".trash");
    if !bin.exists() {
        fs::create_dir(&bin).map_err(|_| UNSAFE)?;
        fs::set_permissions(&bin, fs::Permissions::from_mode(0o700)).map_err(|_| UNSAFE)?;
    }
    for p in [&lib, &bin] {
        if p.canonicalize().map_err(|_| UNSAFE)? != *p || !p.is_dir() {
            return Err(UNSAFE);
        }
    }
    Ok((lib, bin))
}
async fn idle(s: &Server, u: &User, i: &str) -> Result<()> {
    let data = read(s.request(u, Method::GET, "/Sessions")).await?;
    if data
        .as_array()
        .ok_or(UPSTREAM)?
        .iter()
        .any(|v| v["NowPlayingItem"]["Id"] == i || v["PlayState"]["MediaSourceId"] == i)
    {
        return Err(PLAYING);
    }
    Ok(())
}
async fn candidate(s: &Server, u: &User, i: &str) -> Result<Entry> {
    let (lib, _) = roots(s)?;
    let info = media::item(s, u, i).await?;
    let [src] = info["MediaSources"].as_array().ok_or(UNSAFE)?.as_slice() else {
        return Err(UNSAFE);
    };
    if info["Type"] != "Movie" || src["Protocol"] != "File" || src["IsRemote"] == true {
        return Err(UNSAFE);
    }
    let file = DiskPath::new(src["Path"].as_str().ok_or(UNSAFE)?);
    let dir = file.parent().ok_or(UNSAFE)?;
    let video = file.file_name().and_then(|n| n.to_str()).ok_or(UNSAFE)?;
    let folder = dir.file_name().and_then(|n| n.to_str()).ok_or(UNSAFE)?;
    if dir.parent() != Some(&lib)
        || !plain(folder)
        || file.canonicalize().map_err(|_| UNSAFE)? != file
    {
        return Err(UNSAFE);
    }
    let files = inspect(dir, video).map_err(|_| UNSAFE)?;
    let bytes = files.values().map(|x| x.2).sum();
    idle(s, u, i).await?;
    Ok(Entry {
        id: String::new(),
        movie: i.to_string(),
        folder: folder.to_owned(),
        title: info["Name"].as_str().ok_or(UNSAFE)?.to_owned(),
        video: video.to_owned(),
        bytes,
        files,
    })
}
async fn preview(State(s): State<App>, h: HeaderMap, Path(i): Path<String>) -> Api {
    let u = s.admin(&h).await?;
    let mut e = candidate(&s, &u, &i).await?;
    let token = id();
    e.id.clone_from(&token);
    let result = e.public();
    let mut pending = s.removals.lock().await;
    pending.retain(|_, x| x.time.elapsed().as_secs() < 120 && x.user != u.id);
    pending.insert(
        token,
        Ticket {
            entry: e,
            user: u.id,
            time: Instant::now(),
        },
    );
    Ok(Json(result))
}
fn move_to(source: &DiskPath, dest: &DiskPath) -> Result<()> {
    renameat_with(CWD, source, CWD, dest, RenameFlags::NOREPLACE).map_err(|_| UNSAFE)
}
#[derive(Deserialize)]
struct Confirmation {
    confirm: String,
}
async fn recycle(
    State(s): State<App>,
    h: HeaderMap,
    Path(token): Path<String>,
    Json(c): Json<Confirmation>,
) -> Api {
    let u = s.admin(&h).await?;
    let _gate = s.recycle.lock().await;
    let ticket = s.removals.lock().await.remove(key(&token)?).ok_or(UNSAFE)?;
    if ticket.user != u.id
        || ticket.time.elapsed().as_secs() >= 120
        || c.confirm != ticket.entry.title
    {
        return Err(UNSAFE);
    }
    let (lib, bin) = roots(&s)?;
    let mut e = candidate(&s, &u, &ticket.entry.movie).await?;
    e.id.clone_from(&token);
    if e != ticket.entry {
        return Err(UNSAFE);
    }
    let dir = bin.join(token);
    fs::create_dir(&dir).map_err(|_| UNSAFE)?;
    let mut record = fs::File::create_new(dir.join("manifest.json")).map_err(|_| UNSAFE)?;
    serde_json::to_writer(&mut record, &e).map_err(|_| UNSAFE)?;
    record.sync_all().map_err(|_| UNSAFE)?;
    move_to(&lib.join(&e.folder), &dir.join("contents"))?;
    let _ = checked(s.request(&u, Method::POST, "/Library/Refresh")).await;
    Ok(Json(e.public()))
}
fn load(bin: &DiskPath, token: &str) -> Result<Entry> {
    let dir = bin.join(key(token)?);
    let path = dir.join("manifest.json");
    if path.canonicalize().map_err(|_| UNSAFE)? != path {
        return Err(UNSAFE);
    }
    let e: Entry =
        serde_json::from_reader(fs::File::open(path).map_err(|_| UNSAFE)?).map_err(|_| UNSAFE)?;
    if e.id != token
        || !plain(&e.folder)
        || key(&e.movie).is_err()
        || inspect(&dir.join("contents"), &e.video).map_err(|_| UNSAFE)? != e.files
    {
        return Err(UNSAFE);
    }
    Ok(e)
}
async fn list(State(s): State<App>, h: HeaderMap) -> Api {
    s.admin(&h).await?;
    let _gate = s.recycle.lock().await;
    let (_, bin) = roots(&s)?;
    let mut rows = vec![];
    for d in bin.read_dir().map_err(|_| UNSAFE)? {
        let d = d.map_err(|_| UNSAFE)?;
        if d.path().join("contents").exists() {
            let e = load(&bin, &d.file_name().to_string_lossy())?;
            rows.push(e.public())
        }
    }
    Ok(Json(json!(rows)))
}
async fn update(
    State(s): State<App>,
    h: HeaderMap,
    Path((token, action)): Path<(String, String)>,
    Json(c): Json<Confirmation>,
) -> Api {
    let u = s.admin(&h).await?;
    let _gate = s.recycle.lock().await;
    let (lib, bin) = roots(&s)?;
    let dir = bin.join(key(&token)?);
    let e = load(&bin, &token)?;
    if c.confirm != e.title {
        return Err(UNSAFE);
    }
    idle(&s, &u, &e.movie).await?;
    let contents = dir.join("contents");
    if inspect(&contents, &e.video).map_err(|_| UNSAFE)? != e.files {
        return Err(UNSAFE);
    }
    match action.as_str() {
        "restore" => move_to(&contents, &lib.join(&e.folder))?,
        "purge" => {
            for name in e.files.keys() {
                fs::remove_file(contents.join(name)).map_err(|_| UNSAFE)?;
            }
            fs::remove_dir(&contents).map_err(|_| UNSAFE)?;
            if let Some(q) = &s.jobs {
                q.release_movie(&e.folder).await?
            }
        }
        _ => return Err(INVALID),
    }
    fs::remove_file(dir.join("manifest.json")).map_err(|_| UNSAFE)?;
    fs::remove_dir(dir).map_err(|_| UNSAFE)?;
    let _ = checked(s.request(&u, Method::POST, "/Library/Refresh")).await;
    Ok(Json(json!(true)))
}
pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/remove/{item}", post(preview))
        .route("/api/trash", get(list))
        .route("/api/trash/{token}", post(recycle))
        .route("/api/trash/{token}/{action}", post(update))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reject_shared_folders_and_links() {
        let root = env::temp_dir().canonicalize().unwrap().join(id());
        fs::create_dir(&root).unwrap();
        let main = root.join("Film.mp4");
        let other = root.join("Other.mp4");
        fs::write(&main, b"test").unwrap();
        fs::write(root.join("Film.zh.srt"), b"subtitle").unwrap();
        assert_eq!(inspect(&root, "Film.mp4").unwrap().len(), 2);
        fs::write(&other, b"second").unwrap();
        assert!(inspect(&root, "Film.mp4").is_err());
        fs::remove_file(&other).unwrap();
        std::os::unix::fs::symlink(&main, &other).unwrap();
        assert!(inspect(&root, "Film.mp4").is_err());
        assert!(!plain("../Movies"));
        assert!(move_to(&main, &other).is_err());
        fs::remove_file(&other).unwrap();
        fs::remove_file(main).unwrap();
        fs::remove_file(root.join("Film.zh.srt")).unwrap();
        fs::remove_dir(root).unwrap();
    }
}
