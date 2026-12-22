//! Tie completed transfers to the exact files seen by Jellyfin.
use super::*;
use rustix::fs::{CWD, RenameFlags, renameat_with};

fn primary(plan: &Plan, target: &str) -> anyhow::Result<String> {
    plan.check()?;
    let videos = plan.files.iter().filter(|(n, _)| {
        !matches!(
            n.rsplit_once('.').unwrap().1.to_ascii_lowercase().as_str(),
            "srt" | "vtt" | "ass" | "ssa"
        )
    });
    let file = if target == "Movies" {
        videos.max_by_key(|(_, n)| *n)
    } else {
        videos.min_by_key(|(n, _)| n)
    };
    Ok(file.context("no playable video")?.0.clone())
}

// Preserve legacy manually named folders. Only the IMDb-tagged request format is grouped.
pub(super) fn series_parts(title: &str) -> Option<(&str, &str, Option<&str>)> {
    static SERIES: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^(.+ \[imdbid-tt[0-9]{7,10}\]) S([0-9]{2,4})(?:E([0-9]{2,4}))?$")
            .unwrap()
    });
    let parts = SERIES.captures(title)?;
    Some((
        parts.get(1)?.as_str(),
        parts.get(2)?.as_str(),
        parts.get(3).map(|v| v.as_str()),
    ))
}
pub(super) fn relative(target: &str, title: &str) -> PathBuf {
    if target == "Series"
        && let Some((show, season, episode)) = series_parts(title)
    {
        let mut path = PathBuf::from(show).join(format!("Season {season}"));
        if let Some(e) = episode {
            path.push(format!("S{season}E{e}"));
        }
        path
    } else {
        PathBuf::from(title)
    }
}
pub(super) fn destination(base: &FsPath, target: &str, title: &str) -> anyhow::Result<PathBuf> {
    ensure!(valid_name(title) && matches!(target, "Movies" | "Series"));
    let dir = base
        .parent()
        .context("media root")?
        .join("library")
        .join(target);
    ensure!(dir.canonicalize()? == dir && dir.is_dir());
    let dest = dir.join(relative(target, title));
    for parent in dest.ancestors().skip(1).take_while(|x| *x != dir) {
        match parent.symlink_metadata() {
            Ok(m) => ensure!(m.is_dir()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(dest)
}

// A crash can happen after the atomic move and before the SQLite commit.
// Persist the directory identity first. Never infer ownership from a name alone.
pub(super) fn publish(
    db: &mut Connection,
    base: &FsPath,
    job: &str,
    plan: &Plan,
    target: &str,
    title: &str,
) -> anyhow::Result<()> {
    ensure!(key(job).is_ok());
    let path = base.join(job);
    let dest = destination(base, target, title)?;
    let media = plan.media_only();
    let file = primary(&media, target)?;
    inspect_tree(&path, &media, true)?;
    let parent = dest.parent().context("parent")?;
    std::fs::create_dir_all(parent)?;
    ensure!(parent.canonicalize()? == parent);
    let info = path.symlink_metadata()?;
    let tx = db.transaction()?;
    tx.execute(
        "INSERT OR REPLACE INTO imports(job,file,dev,ino) VALUES(?1,?2,?3,?4)",
        params![job, file, info.dev(), info.ino()],
    )?;
    ensure!(
        tx.execute(
            "UPDATE jobs SET state='importing' WHERE id=?1 AND state='running'",
            [job]
        )? == 1
    );
    tx.commit()?;
    if let Err(e) = renameat_with(CWD, &path, CWD, &dest, RenameFlags::NOREPLACE) {
        db.execute("UPDATE jobs SET state='error' WHERE id=?1", [job])?;
        return Err(e.into());
    }
    db.execute(
        "UPDATE jobs SET state='imported',plan='' WHERE id=?1",
        [job],
    )?;
    Ok(())
}

pub(super) fn recover(db: &Connection, base: &FsPath) -> anyhow::Result<()> {
    let mut query=db.prepare("SELECT j.id,j.plan,j.target,j.title,i.dev,i.ino FROM jobs j JOIN imports i ON j.id=i.job WHERE j.state='importing'")?;
    let rows = query
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, String>(3)?,
                r.get::<_, u64>(4)?,
                r.get::<_, u64>(5)?,
            ))
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    for (job, raw, target, title, dev, ino) in rows {
        let matched = (|| -> anyhow::Result<()> {
            ensure!(key(&job).is_ok() && !base.join(&job).try_exists()?);
            let plan: Plan = serde_json::from_str(&raw)?;
            plan.check()?;
            let dest = destination(base, &target, &title)?;
            let m = dest.symlink_metadata()?;
            ensure!(m.is_dir() && m.dev() == dev && m.ino() == ino);
            inspect_tree(&dest, &plan.media_only(), true)
        })();
        if matched.is_ok() {
            db.execute(
                "UPDATE jobs SET state='imported',plan='' WHERE id=?1",
                [job],
            )?;
        } else {
            db.execute("UPDATE jobs SET state='paused' WHERE id=?1", [job])?;
        }
    }
    Ok(())
}

pub(super) fn same_folder(root: &FsPath, dev: u64, ino: u64) -> bool {
    root.symlink_metadata()
        .is_ok_and(|m| m.is_dir() && m.dev() == dev && m.ino() == ino)
}

#[derive(Default)]
pub(super) struct Cursor {
    last: Option<Instant>,
    offset: u64,
    owner: String,
}
fn match_paths(data: &Value, paths: &HashMap<PathBuf, String>) -> Vec<(String, String)> {
    let mut matches = Vec::new();
    for v in data["Items"].as_array().into_iter().flatten() {
        if v["PlayAccess"] == "None" || !matches!(v["Type"].as_str(), Some("Movie" | "Episode")) {
            continue;
        }
        let Some(item) = v["Id"].as_str().filter(|k| key(k).is_ok()) else {
            continue;
        };
        let names = v["Path"].as_str().into_iter().chain(
            v["MediaSources"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|m| m["Path"].as_str()),
        );
        for name in names {
            if let Some(job) = paths.get(FsPath::new(name)) {
                matches.push((job.clone(), item.to_owned()));
            }
        }
    }
    matches
}

// Path query filters are ignored by some Jellyfin versions. Compare the
// returned paths locally; never guess by title or take the first result.
pub(super) async fn poll(s: &Server, u: User, paths: HashMap<PathBuf, String>) -> Result<()> {
    let q = queue(s)?;
    let Ok(mut cursor) = q.cursor.try_lock() else {
        return Ok(());
    };
    if cursor.owner != u.id {
        *cursor = Cursor {
            owner: u.id.clone(),
            ..Default::default()
        };
    }
    if cursor
        .last
        .is_some_and(|t| t.elapsed() < Duration::from_secs(12))
    {
        return Ok(());
    }
    cursor.last = Some(Instant::now());
    let data = read(s.request(&u, Method::GET, "/Items").query(&[
        ("UserId", u.id.as_str()),
        ("Recursive", "true"),
        ("IncludeItemTypes", "Movie,Episode"),
        ("Fields", "Path,MediaSources"),
        ("Limit", "64"),
        ("SortBy", "DateCreated"),
        ("SortOrder", "Descending"),
        ("StartIndex", &cursor.offset.to_string()),
    ]))
    .await?;
    let n = data["Items"].as_array().ok_or(UPSTREAM)?.len() as u64;
    cursor.offset += n;
    if n < 64 || cursor.offset >= data["TotalRecordCount"].as_u64().unwrap_or_default() {
        cursor.offset = 0;
    }
    let store = q.store.lock().await;
    for (job, item) in match_paths(&data, &paths) {
        store.db.execute("UPDATE imports SET item=?1 WHERE job=?2 AND EXISTS (SELECT 1 FROM jobs WHERE id=?2 AND state='imported')",params![item,job])?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn series_grouping() {
        let key = "Show (2020) [imdbid-tt1234567]";
        for (tag, sub) in [("S01", "Season 01"), ("S02E03", "Season 02/S02E03")] {
            let title = format!("{key} {tag}");
            assert_eq!(relative("Series", &title), PathBuf::from(key).join(sub));
            assert_eq!(relative("Movies", &title), PathBuf::from(title));
        }
        assert_eq!(
            relative("Series", "Manual S01"),
            PathBuf::from("Manual S01")
        );
    }
    #[test]
    fn match_by_authorized_path_only() {
        let path = "/films/Test/Test.mp4";
        let targets = HashMap::from([(PathBuf::from(path), "job".to_string())]);
        let item = id();
        let data = json!({"Items":[{"Id":id(),"Name":"Test","Type":"Movie","Path":"/other/Test.mp4"},{"Id":id(),"Type":"Movie","Path":path,"PlayAccess":"None"},{"Id":item,"Type":"Movie","Path":path}]});
        assert_eq!(
            match_paths(&data, &targets),
            vec![("job".to_string(), item)]
        );
    }
    #[test]
    fn move_and_crash_recovery() -> anyhow::Result<()> {
        let root = env::temp_dir().canonicalize()?.join(id());
        let base = root.join("incoming");
        let library = root.join("library/Movies");
        std::fs::create_dir_all(&library)?;
        let job = id();
        let source = base.join(&job);
        std::fs::create_dir_all(&source)?;
        std::fs::write(source.join("film.mp4"), b"demo")?;
        let mut db = Connection::open_in_memory()?;
        db.execute_batch("CREATE TABLE imports(job TEXT PRIMARY KEY,file TEXT,dev INTEGER,ino INTEGER,item TEXT);CREATE TABLE jobs(id TEXT PRIMARY KEY,state TEXT,plan TEXT,target TEXT,title TEXT);")?;
        let p = Plan {
            hash: String::new(),
            raw: String::new(),
            files: vec![("film.mp4".into(), 4)],
        };
        let raw = serde_json::to_string(&p)?;
        db.execute(
            "INSERT INTO jobs VALUES(?1,'running',?2,'Movies','Test')",
            params![job, raw],
        )?;
        publish(&mut db, &base, &job, &p, "Movies", "Test")?;
        let moved = library.join("Test");
        assert!(moved.join("film.mp4").exists() && !source.exists());
        db.execute("UPDATE jobs SET state='importing',plan=?1", [&raw])?;
        recover(&db, &base)?;
        assert_eq!(
            db.query_row("SELECT state FROM jobs", [], |r| r.get::<_, String>(0))?,
            "imported"
        );
        db.execute("UPDATE jobs SET state='importing',plan=?1", [&raw])?;
        db.execute("UPDATE imports SET ino=0", [])?;
        recover(&db, &base)?;
        assert_eq!(
            db.query_row("SELECT state FROM jobs", [], |r| r.get::<_, String>(0))?,
            "paused"
        );
        std::fs::remove_file(moved.join("film.mp4"))?;
        for dir in [moved, library, root.join("library"), base, root] {
            std::fs::remove_dir(dir)?
        }
        Ok(())
    }
}
