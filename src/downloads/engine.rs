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

async fn work(
    conn: &mut UnixStream,
    session: &Arc<Session>,
    cmd: Command,
    base: &std::path::Path,
) -> Result<()> {
    let p = tokio::time::timeout(Duration::from_secs(55), inspect(session, &cmd.source)).await??;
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
            return Ok(());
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
async fn serve_one(
    mut conn: UnixStream,
    base: PathBuf,
    locks: Arc<[tokio::sync::Semaphore; 2]>,
) -> Result<()> {
    let mut reader = BufReader::new(&mut conn);
    let cmd: Command = tokio::time::timeout(Duration::from_secs(5), recv(&mut reader)).await??;
    let preview = cmd.job.is_empty();
    let _permit = tokio::time::timeout(
        Duration::from_secs(4),
        locks[usize::from(preview)].acquire(),
    )
    .await??;
    let mut options = SessionOptions {
        disable_trackers: true,
        disable_local_service_discovery: true,
        peer_limit: Some(32),
        ..Default::default()
    };
    if preview && !cmd.source.starts_with("magnet:") {
        options.dht = None
    }
    let session = Session::new_with_opts(base.clone(), options).await?;
    session
        .ratelimits
        .set_download_bps(NonZeroU32::new(5 * 1024 * 1024));
    session
        .ratelimits
        .set_upload_bps(NonZeroU32::new(512 * 1024));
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
