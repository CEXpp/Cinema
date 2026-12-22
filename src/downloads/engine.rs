use super::*;
use anyhow::{Context, Result, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use librqbit::{AddTorrent, AddTorrentOptions, AddTorrentResponse, Session, SessionOptions};
use std::{
    num::NonZeroU32,
    os::unix::fs::{FileTypeExt, PermissionsExt},
};
use tokio::net::UnixListener;

fn parse(source: &str) -> Result<AddTorrent<'static>> {
    if source.starts_with("magnet:") {
        let link = reqwest::Url::parse(source)?;
        let hash = link
            .query_pairs()
            .find_map(|(k, v)| {
                if k == "xt" {
                    v.strip_prefix("urn:btih:").map(str::to_owned)
                } else {
                    None
                }
            })
            .context("missing hash")?;
        ensure!(hash.len() == 40 && hash.bytes().all(|c| c.is_ascii_hexdigit()));
        Ok(AddTorrent::from_url(format!("magnet:?xt=urn:btih:{hash}")))
    } else {
        Ok(AddTorrent::from_bytes(STANDARD.decode(source)?))
    }
}

async fn inspect(session: &Arc<Session>, source: &str) -> Result<Plan> {
    let res = session
        .add_torrent(
            parse(source)?,
            Some(AddTorrentOptions {
                list_only: true,
                disable_trackers: true,
                ..Default::default()
            }),
        )
        .await?;
    let AddTorrentResponse::ListOnly(list) = res else {
        anyhow::bail!("metadata unavailable")
    };
    ensure!(!list.info.info().private && list.torrent_bytes.len() <= 2_800_000);
    let mut files = Vec::new();
    for file in list.info.iter_file_details() {
        let attrs = file.attrs();
        ensure!(
            !attrs.symlink && !attrs.executable && !attrs.padding && file.symlink_path.is_none()
        );
        let path = file.filename.to_pathbuf();
        files.push((path.to_str().context("encoding")?.to_owned(), file.len));
    }
    let p = Plan {
        hash: format!("{:?}", list.info_hash),
        files,
        raw: STANDARD.encode(&list.torrent_bytes),
    };
    p.check()?;
    Ok(p)
}

// A public hash from the online catalog can be resolved without waiting for DHT.
// Re-parse with the normal file policy and bind it to the requested info hash.
async fn cached_metadata(session: &Arc<Session>, hash: &str) -> Result<Plan> {
    let mut res = Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(reqwest::redirect::Policy::none())
        .timeout(Duration::from_secs(8))
        .user_agent("Cinema/1.0 (personal media library)")
        .build()?
        .get(format!(
            "https://itorrents.net/torrent/{}.torrent",
            hash.to_ascii_uppercase()
        ))
        .send()
        .await?;
    ensure!(res.status() == StatusCode::OK);
    let mut raw = Vec::new();
    while let Some(chunk) = res.chunk().await? {
        ensure!(raw.len() + chunk.len() <= 2_800_000);
        raw.extend_from_slice(&chunk);
    }
    let plan = inspect(session, &STANDARD.encode(raw)).await?;
    ensure!(plan.hash.eq_ignore_ascii_case(hash));
    Ok(plan)
}
async fn resolve(session: &Arc<Session>, source: &str) -> Result<Plan> {
    let Some(hash) = source.strip_prefix("btih:") else {
        return inspect(session, source).await;
    };
    ensure!(hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
    if let Ok(plan) = cached_metadata(session, hash).await {
        return Ok(plan);
    }
    let plan = inspect(session, &format!("magnet:?xt=urn:btih:{hash}")).await?;
    ensure!(plan.hash.eq_ignore_ascii_case(hash));
    Ok(plan)
}

async fn work(
    conn: &mut UnixStream,
    session: &Arc<Session>,
    cmd: Command,
    base: &std::path::Path,
) -> Result<()> {
    let p = tokio::time::timeout(Duration::from_secs(55), resolve(session, &cmd.source)).await??;
    if cmd.job.is_empty() {
        return send(conn, &p).await;
    }
    ensure!(key(&cmd.job).is_ok() && p.hash == cmd.hash);
    let path = base.join(cmd.job);
    if !path.try_exists()? {
        std::fs::create_dir(&path)?;
    }
    inspect_tree(&path, &p, false)?;
    // Moving a directory across parents also requires write access to its ".." entry.
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o770))?;
    ensure!(needed(&path, &p)? <= fs2::available_space(base)?.saturating_sub(cmd.reserve));
    let handle = session
        .add_torrent(
            parse(&p.raw)?,
            Some(AddTorrentOptions {
                output_folder: Some(path.to_str().context("path")?.to_owned()),
                overwrite: true,
                disable_trackers: true,
                ..Default::default()
            }),
        )
        .await?
        .into_handle()
        .context("handle")?;
    let mut buf = [0u8; 1];
    loop {
        tokio::select! {
         _=conn.read(&mut buf)=>anyhow::bail!("stopped"),
         _=tokio::time::sleep(Duration::from_secs(1))=>{}
        }
        let stats = handle.stats();
        ensure!(stats.error.is_none());
        if stats.finished && stats.progress_bytes == p.total() {
            session.pause(&handle).await?;
            return strip_companions(&path, &p);
        }
        ensure!(fs2::available_space(base)? > cmd.reserve);
        let (down, up) = stats
            .live
            .map(|l| (l.download_speed.as_bytes(), l.upload_speed.as_bytes()))
            .unwrap_or_default();
        send(
            conn,
            &Progress {
                bytes: stats.progress_bytes,
                down,
                up,
                done: false,
            },
        )
        .await?;
    }
}

// Only remove validated, single-link companion files inside this finished job.
// The web service independently checks the media-only manifest before publishing.
fn strip_companions(root: &std::path::Path, p: &Plan) -> Result<()> {
    inspect_tree(root, p, true)?;
    let mut dirs = std::collections::BTreeSet::new();
    for (name, _) in &p.files {
        if companion(name) {
            let path = root.join(name);
            std::fs::remove_file(&path)?;
            dirs.extend(
                path.ancestors()
                    .skip(1)
                    .take_while(|x| *x != root)
                    .map(|d| d.to_path_buf()),
            );
        }
    }
    for d in dirs.iter().rev() {
        if d.read_dir()?.next().is_none() {
            std::fs::remove_dir(d)?;
        }
    }
    inspect_tree(root, &p.media_only(), true)
}
fn discard(path: &std::path::Path, manifest: &str) -> Result<()> {
    let p = Plan {
        hash: String::new(),
        raw: String::new(),
        files: serde_json::from_str(manifest)?,
    };
    p.check()?;
    if !path.try_exists()? {
        return Ok(());
    }
    ensure!(path.canonicalize()? == path);
    inspect_tree(path, &p, false)?;
    let mut dirs = std::collections::BTreeSet::new();
    for (name, _) in &p.files {
        let file = path.join(name);
        for parent in file.ancestors().skip(1).take_while(|x| *x != path) {
            dirs.insert(parent.to_owned());
        }
        if file.try_exists()? {
            let meta = file.symlink_metadata()?;
            ensure!(meta.is_file() && meta.nlink() == 1);
            std::fs::remove_file(file)?;
        }
    }
    for dir in dirs.iter().rev() {
        if dir.try_exists()? {
            std::fs::remove_dir(dir)?
        }
    }
    std::fs::remove_dir(path)?;
    Ok(())
}

async fn serve_one(
    mut conn: UnixStream,
    base: PathBuf,
    locks: Arc<[tokio::sync::Semaphore; 4]>,
) -> Result<()> {
    let mut reader = BufReader::new(&mut conn);
    let cmd: Command = tokio::time::timeout(Duration::from_secs(5), recv(&mut reader)).await??;
    let preview = cmd.job.is_empty();
    let _permit = tokio::time::timeout(
        Duration::from_secs(if cmd.source.starts_with("ia-poster:") {
            14
        } else {
            4
        }),
        locks[if preview && cmd.source.starts_with("ia-poster:") {
            3
        } else if preview && cmd.source.starts_with("ia-") {
            2
        } else {
            usize::from(preview)
        }]
        .acquire(),
    )
    .await??;
    if let Some(manifest) = cmd.source.strip_prefix("discard:") {
        ensure!(!preview && key(&cmd.job).is_ok());
        discard(&base.join(&cmd.job), manifest)?;
        return send(&mut conn, &true).await;
    }
    let limits = cmd.limits;
    ensure!(limits.valid());
    if cmd.source.starts_with("archive:") || cmd.source.starts_with("ia-") {
        return catalog::serve(&mut conn, cmd, &base, u64::from(limits.down) * 1024).await;
    }
    let mut options = SessionOptions {
        disable_trackers: true,
        disable_local_service_discovery: true,
        peer_limit: Some(limits.peers.into()),
        ..Default::default()
    };
    if preview && !cmd.source.starts_with("magnet:") && !cmd.source.starts_with("btih:") {
        options.dht = None
    }
    let session = Session::new_with_opts(base.clone(), options).await?;
    session
        .ratelimits
        .set_download_bps(NonZeroU32::new(limits.down * 1024));
    session
        .ratelimits
        .set_upload_bps(NonZeroU32::new(limits.up * 1024));
    let result = work(&mut conn, &session, cmd, &base).await;
    session.stop().await;
    result?;
    if !preview {
        send(
            &mut conn,
            &Progress {
                done: true,
                ..Default::default()
            },
        )
        .await?;
    }
    Ok(())
}

pub async fn worker() -> Result<()> {
    let base = std::fs::canonicalize(env::var("CINEMA_INCOMING")?)?;
    let socket = PathBuf::from(env::var("CINEMA_TRANSFER_SOCKET")?);
    if let Ok(meta) = socket.symlink_metadata() {
        ensure!(meta.file_type().is_socket() && UnixStream::connect(&socket).await.is_err());
        std::fs::remove_file(&socket)?;
    }
    let listener = UnixListener::bind(&socket)?;
    std::fs::set_permissions(socket, std::fs::Permissions::from_mode(0o660))?;
    let lock = Arc::new([
        tokio::sync::Semaphore::new(1),
        tokio::sync::Semaphore::new(1),
        tokio::sync::Semaphore::new(3),
        tokio::sync::Semaphore::new(8),
    ]);
    loop {
        let (conn, _) = listener.accept().await?;
        tokio::spawn(serve_one(conn, base.clone(), lock.clone()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn discard_refuses_unlisted_and_linked_entries() {
        let root = env::temp_dir().canonicalize().unwrap().join(id());
        let folder = root.join("a");
        std::fs::create_dir_all(&folder).unwrap();
        let file = folder.join("demo.mp4");
        let other = root.join("other");
        std::fs::write(&file, b"temp").unwrap();
        std::fs::write(&other, b"keep").unwrap();
        let manifest = r#"[["a/demo.mp4",8]]"#;
        assert!(discard(&root, manifest).is_err());
        assert!(file.exists());
        std::fs::remove_file(&other).unwrap();
        let link = root.with_extension("link");
        std::fs::hard_link(&file, &link).unwrap();
        assert!(discard(&root, manifest).is_err());
        std::fs::remove_file(link).unwrap();
        discard(&root, manifest).unwrap();
        assert!(!root.exists());
    }
    #[test]
    fn only_publish_verified_media() -> Result<()> {
        let root = env::temp_dir().join(id());
        std::fs::create_dir_all(root.join("extras"))?;
        let plan = Plan {
            files: vec![
                ("movie.mp4".into(), 3),
                ("extras/file.nfo".into(), 3),
                ("movie.srt".into(), 3),
            ],
            hash: id(),
            raw: String::new(),
        };
        plan.check()?;
        for (f, _) in &plan.files {
            std::fs::write(root.join(f), b"abc")?;
        }
        strip_companions(&root, &plan)?;
        assert!(!root.join("extras").exists());
        assert!(root.join("movie.srt").exists());
        std::fs::remove_dir_all(root)?;
        Ok(())
    }
    #[test]
    fn reject_other_inputs() {
        for bad in [
            "https://example.com/a.torrent",
            "file:///tmp/source",
            "magnet:?xt=urn:btih:bad",
        ] {
            assert!(parse(bad).is_err())
        }
    }
}

#[cfg(test)]
mod local_bt {
    use super::*;
    use sha1::{Digest, Sha1};
    #[tokio::test]
    async fn verify_local_bitfield_before_import() -> Result<()> {
        let dir = env::temp_dir().canonicalize()?.join(id());
        std::fs::create_dir(&dir)?;
        let session = Session::new_with_opts(
            dir.clone(),
            SessionOptions {
                dht: None,
                disable_trackers: true,
                disable_local_service_discovery: true,
                ..Default::default()
            },
        )
        .await?;
        let data = b"abc";
        let mut raw =
            b"d4:infod6:lengthi3e4:name8:test.mp412:piece lengthi16384e6:pieces20:".to_vec();
        raw.extend_from_slice(&Sha1::digest(data));
        raw.extend_from_slice(b"ee");
        let expected = format!("{:x}", Sha1::digest(&raw[7..raw.len() - 1]));
        let source = STANDARD.encode(raw);
        let plan = inspect(&session, &source).await?;
        assert_eq!(plan.total(), 3);
        assert_eq!(plan.hash, expected);
        let job = id();
        let path = dir.join(&job);
        std::fs::create_dir(&path)?;
        let file = path.join("test.mp4");
        std::fs::write(&file, data)?;
        let cmd = Command {
            job,
            limits: Limits::default(),
            hash: plan.hash.clone(),
            source,
            reserve: 0,
        };
        let (mut conn, _other) = UnixStream::pair()?;
        tokio::time::timeout(
            Duration::from_secs(10),
            work(&mut conn, &session, cmd, &dir),
        )
        .await??;
        session.stop().await;
        inspect_tree(&path, &plan, true)?;
        assert_eq!(std::fs::read(&file)?, data);
        std::fs::remove_file(file)?;
        std::fs::remove_dir(path)?;
        std::fs::remove_dir(dir)?;
        Ok(())
    }
}
