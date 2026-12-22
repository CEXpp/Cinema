//! Discovery and transfer run only in the isolated worker. The UI never supplies a URL.
use super::*;
mod online;
use anyhow::{Result as Checked, bail};
use reqwest::{Url, redirect::Policy};
use sha1::{Digest, Sha1};
use std::os::unix::fs::PermissionsExt;

const UNAVAILABLE: Fault = Fault(
    StatusCode::BAD_GATEWAY,
    "暂时无法读取公开片源，请稍后重试或换一个关键词",
);
#[derive(Deserialize)]
struct Search {
    query: Option<String>,
    identifier: Option<String>,
}
pub(super) fn routes() -> Router<App> {
    Router::new()
        .route("/api/catalog", post(search))
        .route("/api/discover", post(online::endpoint))
        .route("/api/browse", post(online::wall::endpoint))
        .route("/api/labels", post(online::names::endpoint))
        .route("/api/backdrop/{id}", get(online::wall::backdrop))
        .route("/api/poster/{id}", get(online::wall::poster))
}
async fn search(State(s): State<App>, h: HeaderMap, Json(input): Json<Search>) -> Api {
    requester(&s, &h).await?;
    let source = match (input.query, input.identifier) {
        (Some(q), None) if term(&q) => format!("ia-query:{q}"),
        (None, Some(i)) if identifier(&i) => format!("ia-show:{i}"),
        _ => return Err(INVALID),
    };
    exchange(&s, source, UNAVAILABLE).await
}
async fn exchange(s: &Server, source: String, error: Fault) -> Api {
    let mut r = queue(s)?
        .connect(Command {
            source,
            limits: Limits::default(),
            job: String::new(),
            hash: String::new(),
            reserve: 0,
        })
        .await
        .map_err(|_| Fault(error.0, error.1))?;
    let out = tokio::time::timeout(Duration::from_secs(25), recv::<Value, _>(&mut r))
        .await
        .map_err(|_| Fault(error.0, error.1))?
        .map_err(|_| Fault(error.0, error.1))?;
    Ok(Json(out))
}

fn term(s: &str) -> bool {
    s.len() <= 180
        && s.chars().any(char::is_alphanumeric)
        && s.chars()
            .all(|c| c.is_alphanumeric() || " '-_·.,()".contains(c))
}
fn identifier(s: &str) -> bool {
    s.len() <= 100
        && s.starts_with(|c: char| c.is_ascii_alphanumeric())
        && s.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_-.".contains(&c))
}
fn accepted(u: &Url) -> bool {
    u.scheme() == "https"
        && u.port().is_none()
        && u.username().is_empty()
        && u.password().is_none()
        && u.host_str()
            .is_some_and(|n| n == "archive.org" || n.ends_with(".archive.org"))
}
fn client() -> Checked<Client> {
    Ok(Client::builder()
        .https_only(true)
        .no_proxy()
        .connect_timeout(Duration::from_secs(6))
        .read_timeout(Duration::from_secs(15))
        .redirect(Policy::custom(|a| {
            if a.previous().len() <= 5 && accepted(a.url()) {
                a.follow()
            } else {
                a.stop()
            }
        }))
        .user_agent("Cinema/1.0 (personal media library)")
        .build()?)
}
fn license(v: &Value) -> Option<String> {
    let url = Url::parse(v.as_str()?).ok()?;
    if !matches!(url.scheme(), "https" | "http")
        || url.host_str()? != "creativecommons.org"
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    let parts: Vec<_> = url.path().trim_matches('/').split('/').collect();
    let kind = match parts.as_slice() {
        ["publicdomain", "zero", "1.0"] => "CC0",
        ["licenses", which, version, rest @ ..]
            if matches!(*version, "1.0" | "2.0" | "2.5" | "3.0" | "4.0")
                && (rest.is_empty() || *rest == ["us"]) =>
        {
            match *which {
                "by" => "CC BY",
                "by-sa" => "CC BY-SA",
                _ => return None,
            }
        }
        _ => return None,
    };
    Some(format!("{kind} {}", parts[2]))
}
async fn fetch(req: RequestBuilder) -> Checked<Value> {
    let mut response = req
        .timeout(Duration::from_secs(18))
        .send()
        .await?
        .error_for_status()?;
    ensure!(response.status() == StatusCode::OK);
    let mut bytes = Vec::new();
    while let Some(b) = response.chunk().await? {
        ensure!(bytes.len() + b.len() <= 4_000_000);
        bytes.extend_from_slice(&b)
    }
    Ok(serde_json::from_slice(&bytes)?)
}
fn label(v: &Value) -> String {
    v.as_str().unwrap_or("").chars().take(180).collect()
}
fn number(v: &Value) -> Option<u64> {
    v.as_u64().or_else(|| v.as_str()?.parse().ok())
}
async fn discover(c: &Client, q: &str) -> Checked<Value> {
    ensure!(term(q));
    let query = format!("mediatype:movies AND title:\"{q}\" AND licenseurl:*");
    let r = fetch(c.get("https://archive.org/advancedsearch.php").query(&[
        ("q", query.as_str()),
        ("fl[]", "identifier,title,year,licenseurl"),
        ("rows", "60"),
        ("output", "json"),
    ]))
    .await?;
    let items:Vec<_>=r["response"]["docs"].as_array().context("search")?.iter().filter_map(|v|{
 let i=v["identifier"].as_str()?;
 if !identifier(i){return None}
 Some(json!({"identifier":i,"title":label(&v["title"]),"year":number(&v["year"]),"license":license(&v["licenseurl"])?}))
 }).take(20).collect();
    Ok(json!({"items":items}))
}
#[derive(Serialize, Debug)]
struct Version {
    name: String,
    format: String,
    height: Option<u64>,
    size: u64,
    source: String,
}
#[derive(Serialize)]
struct Listing {
    title: String,
    license: String,
    versions: Vec<Version>,
}
fn versions(i: &str, r: &Value) -> Checked<Listing> {
    let m = &r["metadata"];
    ensure!(
        identifier(i)
            && m["identifier"] == i
            && m["mediatype"] == "movies"
            && r["is_dark"] != true
            && m["access-restricted-item"].is_null()
    );
    let license = license(&m["licenseurl"]).context("license")?;
    let versions = r["files"]
        .as_array()
        .context("files")?
        .iter()
        .filter_map(|f| {
            let name = f["name"].as_str()?;
            let digest = f["sha1"].as_str()?;
            let size = number(&f["size"])?;
            if !valid_name(name)
                || !f["private"].is_null()
                || !matches!(
                    name.rsplit_once('.')?.1.to_ascii_lowercase().as_str(),
                    "mp4" | "m4v" | "webm" | "mkv" | "mov" | "avi"
                )
                || !(1..=i64::MAX as u64).contains(&size)
                || digest.len() != 40
                || !digest.bytes().all(|c| c.is_ascii_hexdigit())
            {
                return None;
            }
            Some(Version {
                name: name.into(),
                format: label(&f["format"]),
                height: number(&f["height"]),
                size,
                source: format!("archive:{i}:{}", digest.to_ascii_lowercase()),
            })
        })
        .take(100)
        .collect();
    Ok(Listing {
        title: label(&m["title"]),
        license,
        versions,
    })
}
async fn listing(c: &Client, i: &str) -> Checked<Listing> {
    ensure!(identifier(i));
    versions(
        i,
        &fetch(c.get(format!("https://archive.org/metadata/{i}"))).await?,
    )
}
async fn transfer(
    conn: &mut UnixStream,
    req: RequestBuilder,
    dir: &FsPath,
    plan: &Plan,
    reserve: u64,
    limit: u64,
) -> Checked<()> {
    let (name, total) = &plan.files[0];
    let total = *total;
    ensure!(limit > 0);
    if !dir.try_exists()? {
        std::fs::create_dir(dir)?
    }
    inspect_tree(dir, plan, false)?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o770))?;
    ensure!(needed(dir, plan)? <= fs2::available_space(dir)?.saturating_sub(reserve));
    let mut file = tokio::fs::OpenOptions::new()
        .read(true)
        .append(true)
        .create(true)
        .custom_flags(rustix::fs::OFlags::NOFOLLOW.bits() as i32)
        .open(dir.join(name))
        .await?;
    let mut digest = Sha1::new();
    let mut buf = vec![0u8; 256 * 1024];
    let mut last = Instant::now();
    let mut bytes = 0;
    // Re-read a partial file before appending, so verification covers both old and new bytes.
    loop {
        let n = file.read(&mut buf).await?;
        if n == 0 {
            break;
        }
        bytes += n as u64;
        digest.update(&buf[..n]);
        if last.elapsed() >= Duration::from_secs(1) {
            send(
                conn,
                &Progress {
                    bytes,
                    ..Default::default()
                },
            )
            .await?;
            last = Instant::now();
        }
    }
    ensure!(bytes <= total);
    if bytes < total {
        let mut res = req
            .header(header::RANGE, format!("bytes={bytes}-"))
            .header(header::ACCEPT_ENCODING, "identity")
            .send()
            .await?;
        if res.status() == StatusCode::PARTIAL_CONTENT {
            let expected = format!("bytes {bytes}-{}/{total}", total - 1);
            ensure!(
                res.headers()
                    .get(header::CONTENT_RANGE)
                    .is_some_and(|value| value == expected.as_str())
            );
        } else {
            ensure!(bytes == 0 && res.status() == StatusCode::OK)
        }
        ensure!(res.content_length().is_none_or(|n| n == total - bytes));
        let mut block = 0;
        last = Instant::now();
        while let Some(chunk) = res.chunk().await? {
            ensure!(chunk.len() as u64 <= total - bytes);
            if block == 0 {
                ensure!(
                    fs2::available_space(dir)?.saturating_sub(reserve) >= limit.min(total - bytes)
                );
            }
            file.write_all(&chunk).await?;
            digest.update(&chunk);
            bytes += chunk.len() as u64;
            block += chunk.len() as u64;
            let target = Duration::from_secs_f64(block as f64 / limit as f64);
            if let Some(delay) = target.checked_sub(last.elapsed()) {
                tokio::time::sleep(delay).await;
            }
            if last.elapsed() >= Duration::from_secs(1) {
                send(
                    conn,
                    &Progress {
                        bytes,
                        down: (block as f64 / last.elapsed().as_secs_f64()) as u64,
                        ..Default::default()
                    },
                )
                .await?;
                last = Instant::now();
                block = 0;
            }
        }
    }
    ensure!(bytes == total && plan.hash == format!("ia-{:x}", digest.finalize()));
    file.sync_all().await?;
    Ok(())
}
pub(super) async fn serve(
    conn: &mut UnixStream,
    cmd: Command,
    base: &FsPath,
    limit: u64,
) -> Checked<()> {
    if let Some(raw) = cmd.source.strip_prefix("ia-labels:") {
        ensure!(cmd.job.is_empty());
        return send(conn, &online::names::wikidata(raw).await?).await;
    }
    if let Some(data) = cmd.source.strip_prefix("ia-browse:") {
        ensure!(cmd.job.is_empty());
        return send(conn, &online::wall::page(data).await?).await;
    }
    if let Some(id) = cmd.source.strip_prefix("ia-poster:") {
        ensure!(cmd.job.is_empty());
        return send(conn, &online::wall::image(id).await?).await;
    }
    if let Some(data) = cmd.source.strip_prefix("ia-online:") {
        ensure!(cmd.job.is_empty());
        return send(conn, &online::resolve(data).await?).await;
    }
    let c = client()?;
    let source = &cmd.source;
    if let Some(q) = source.strip_prefix("ia-query:") {
        return send(conn, &discover(&c, q).await?).await;
    }
    if let Some(i) = source.strip_prefix("ia-show:") {
        return send(conn, &listing(&c, i).await?).await;
    }
    let Some((i, sha)) = source
        .strip_prefix("archive:")
        .and_then(|s| s.split_once(':'))
    else {
        bail!("bad selection")
    };
    let v = listing(&c, i)
        .await?
        .versions
        .into_iter()
        .find(|v| v.source == *source)
        .context("unavailable")?;
    let mut url = Url::parse("https://archive.org/download/")?;
    url.path_segments_mut()
        .unwrap()
        .pop_if_empty()
        .push(i)
        .push(&v.name);
    let p = Plan {
        hash: format!("ia-{sha}"),
        raw: source.clone(),
        files: vec![(v.name, v.size)],
    };
    p.check()?;
    if cmd.job.is_empty() {
        return send(conn, &p).await;
    }
    ensure!(key(&cmd.job).is_ok() && cmd.hash == p.hash);
    transfer(
        conn,
        c.get(url),
        &base.join(cmd.job),
        &p,
        cmd.reserve,
        limit,
    )
    .await?;
    send(
        conn,
        &Progress {
            bytes: v.size,
            done: true,
            ..Default::default()
        },
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn license_and_metadata_filters() {
        assert!(
            license(&json!(
                "https://creativecommons.org.evil.test/licenses/by/3.0/"
            ))
            .is_none()
        );
        assert!(license(&json!("http://creativecommons.org/licenses/by-nc/3.0/")).is_none());
        assert!(license(&json!("https://creativecommons.org/publicdomain/zero/1.0/")).is_some());
        assert!(accepted(
            &Url::parse("https://dn.example.archive.org/data/").unwrap()
        ));
        for url in [
            "http://archive.org/",
            "https://archive.org.test/",
            "https://127.0.0.1/",
            "https://archive.org:8096/",
        ] {
            assert!(!accepted(&Url::parse(url).unwrap()))
        }
        assert!(!term("x\" OR *:*"));
        assert!(!identifier("../x"));
        let digest = "3".repeat(40);
        let mut r = json!({"metadata":{"mediatype":"movies","identifier":"open1","title":"Demo","licenseurl":"http://creativecommons.org/licenses/by/3.0/us/"},"files":[
 {"name":"a.mp4","size":"512","sha1":digest,"height":"720"},
 {"name":"../x.mp4","size":"1","sha1":digest},
 {"name":"secret.mp4","private":"true","size":"1","sha1":digest},
 {"name":"other.html","size":"1","sha1":digest}]});
        let result = versions("open1", &r).unwrap();
        assert_eq!(result.versions.len(), 1);
        assert_eq!(result.versions[0].height, Some(720));
        r["metadata"]["access-restricted-item"] = json!(true);
        assert!(versions("open1", &r).is_err());
    }
    #[tokio::test]
    async fn resume_verifies_complete_file() {
        let dir = env::temp_dir().join(id());
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("demo.mp4");
        std::fs::write(&file, b"ab").unwrap();
        let plan = Plan {
            raw: String::new(),
            hash: format!("ia-{:x}", Sha1::digest(b"abcdef")),
            files: vec![("demo.mp4".to_owned(), 6)],
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/demo", listener.local_addr().unwrap());
        let fixture = tokio::spawn(async move {
            for start in [1, 2] {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut buf = [0; 2048];
                let n = socket.read(&mut buf).await.unwrap();
                assert!(
                    String::from_utf8_lossy(&buf[..n])
                        .to_lowercase()
                        .contains("range: bytes=2-")
                );
                let response = format!(
                    "HTTP/1.1 206 Partial Content\r\nContent-Length: 4\r\nContent-Range: bytes {start}-5/6\r\nConnection: close\r\n\r\ncdef"
                );
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        let (mut conn, _other) = UnixStream::pair().unwrap();
        let c = Client::builder().no_proxy().build().unwrap();
        let req = || c.get(&url);
        assert!(
            transfer(&mut conn, req(), &dir, &plan, 0, 1024)
                .await
                .is_err()
        );
        assert_eq!(std::fs::read(&file).unwrap(), b"ab");
        transfer(&mut conn, req(), &dir, &plan, 0, 1024)
            .await
            .unwrap();
        fixture.await.unwrap();
        assert_eq!(std::fs::read(&file).unwrap(), b"abcdef");
        std::fs::write(&file, b"xxxxxx").unwrap();
        assert!(
            transfer(&mut conn, req(), &dir, &plan, 0, 1024)
                .await
                .is_err()
        );
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
}
