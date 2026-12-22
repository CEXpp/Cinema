//! Persist the complete ordered selection before resolving any torrent metadata.
use super::*;
use std::collections::HashSet;

#[derive(Deserialize)]
pub(super) struct Selection {
    title: String,
    target: String,
    source: String,
    size: u64,
    authorized: bool,
}
impl Selection {
    fn pending(&self) -> Result<Plan> {
        let hash = self.source.strip_prefix("btih:").ok_or(INVALID)?;
        if !self.authorized
            || !matches!(self.target.as_str(), "Movies" | "Series")
            || !valid_name(&self.title)
            || !(1..=i64::MAX as u64).contains(&self.size)
            || hash.len() != 40
            || !hash.bytes().all(|b| b.is_ascii_hexdigit())
            || hash.bytes().all(|n| n == b'0')
            || (self.target == "Series" && library::series_parts(&self.title).is_none())
        {
            return Err(INVALID);
        }
        Ok(Plan {
            hash: hash.to_ascii_lowercase(),
            raw: self.source.clone(),
            files: vec![],
        })
    }
}
pub(super) async fn accept(
    State(s): State<App>,
    h: HeaderMap,
    Json(items): Json<Vec<Selection>>,
) -> Api {
    let (u, admin) = requester(&s, &h).await?;
    let q = queue(&s)?;
    if items.is_empty() || items.len() > 100 {
        return Err(INVALID);
    }
    let mut st = q.store.lock().await;
    let mut free = q.disk(&st, "")?["available"].as_u64().ok_or(SPACE)?;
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
    let mut submitted = Vec::new();
    let mut ids = Vec::new();
    let mut seen = HashSet::new();
    for item in items {
        let p = item.pending()?;
        if !seen.insert(p.hash.clone()) {
            return Err(STALE);
        }
        let title = series_folder(&tx, &item.target, &item.title)?;
        check_destination(q, &tx, &item.target, &title)?;
        free = free.checked_sub(item.size).ok_or(SPACE)?;
        let job = id();
        let run = id();
        let raw = serde_json::to_string(&p).map_err(|_| TRANSFER)?;
        if tx.execute(
            "INSERT OR IGNORE INTO jobs VALUES(?1,?2,?3,?4,?5,?6,'queued',?7)",
            params![job, p.hash, title, item.target, item.size, raw, run],
        )? != 1
        {
            return Err(STALE);
        }
        tx.execute("INSERT INTO job_owners VALUES(?1,?2)", params![job, u.id])?;
        ids.push(job.clone());
        submitted.push((job, run, u.clone()));
    }
    tx.commit()?;
    for entry in submitted {
        enqueue(&mut st, &s, entry)
    }
    Ok(Json(json!({"ids":ids})))
}

fn verify_series(title: &str, p: &Plan) -> Result<()> {
    use std::sync::LazyLock;
    static EP: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:^|[^a-z0-9])s0*(\d{1,4})e0*(\d{1,4})(?:[^a-z0-9]|$)").unwrap()
    });
    let (_, s, e) = library::series_parts(title).ok_or(INVALID)?;
    let mut count = 0;
    for (path, _) in &p.files {
        let name = path.rsplit('/').next().ok_or(INVALID)?;
        if !matches!(
            name.rsplit('.')
                .next()
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str(),
            "mkv" | "mp4" | "avi" | "webm" | "mov" | "m4v" | "ts" | "m2ts"
        ) {
            continue;
        }
        count += 1;
        if let Some(caps) = EP.captures(name)
            && (caps[1].parse::<u16>().ok() != s.parse().ok()
                || e.is_some_and(|n| n.parse::<u16>().ok() != caps[2].parse().ok()))
        {
            return Err(INVALID);
        }
    }
    if e.is_some() && count != 1 {
        return Err(INVALID);
    }
    Ok(())
}

// The user approved the displayed reservation for this version. A larger
// torrent needs a new confirmation and must not hold up later entries.
pub(super) async fn resolve(
    q: &Queue,
    job: &str,
    run: &str,
    p: &Plan,
    target: &str,
    title: &str,
) -> Result<Plan> {
    let actual = inspect_source(q, p.raw.clone()).await?;
    if !actual.hash.eq_ignore_ascii_case(&p.hash) {
        return Err(TRANSFER);
    }
    if target == "Series" {
        verify_series(title, &actual)?;
    }
    let st = q.store.lock().await;
    let max: u64 = st
        .db
        .query_row(
            "SELECT size FROM jobs WHERE id=?1 AND run=?2 AND state='running'",
            params![job, run],
            |r| r.get(0),
        )
        .map_err(|_| STALE)?;
    let total = actual.total();
    let state = if total > max { "review" } else { "running" };
    st.db.execute(
        "UPDATE jobs SET size=?2,plan=?3,state=?4 WHERE id=?1",
        params![
            job,
            total,
            serde_json::to_string(&actual).map_err(|_| TRANSFER)?,
            state
        ],
    )?;
    if total > max {
        return Err(SPACE);
    }
    q.fit(&st, job, &actual)?;
    Ok(actual)
}
