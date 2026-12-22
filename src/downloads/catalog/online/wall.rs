//! Paginate the actual release feeds. Never load a URL supplied by a feed or the browser.
use super::*;
mod picks;
use base64::{Engine, engine::general_purpose::STANDARD};
use std::sync::LazyLock;

const PAGE: u64 = 24;
const TV_PAGE: u64 = 100;
const FAILED: Fault = Fault(StatusCode::BAD_GATEWAY, "暂时无法读取资源目录，请稍后重试");

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(in crate::downloads::catalog) struct Browse {
    kind: String,
    sort: String,
    page: u32,
    #[serde(default)]
    quality: String,
    #[serde(default)]
    genre: String,
}
impl Browse {
    fn valid(&self) -> bool {
        self.page > 0
            && self.page <= 100000
            && matches!(self.quality.as_str(), "" | "720p" | "1080p" | "2160p")
            && match self.kind.as_str() {
                "movie" => {
                    (picks::curated(&self.sort)
                        || matches!(
                            self.sort.as_str(),
                            "download_count" | "date_added" | "rating" | "year"
                        ))
                        && picks::genre_allowed(&self.genre)
                }
                "series" => {
                    self.sort == "date_added" && self.genre.is_empty() && self.quality.is_empty()
                }
                _ => false,
            }
    }
}
pub(in crate::downloads::catalog) async fn endpoint(
    State(s): State<App>,
    h: HeaderMap,
    Json(b): Json<Browse>,
) -> Api {
    requester(&s, &h).await?;
    if !b.valid() {
        return Err(INVALID);
    }
    let body = serde_json::to_string(&b).map_err(|_| INVALID)?;
    exchange(&s, format!("ia-browse:{body}"), FAILED).await
}
pub(in crate::downloads::catalog) async fn poster(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    requester(&s, &h).await?;
    if !imdb(&id) {
        return Err(INVALID);
    }
    artwork(&s, &id).await
}
pub(in crate::downloads::catalog) async fn backdrop(
    State(s): State<App>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> Result<Response> {
    requester(&s, &h).await?;
    if !imdb(&id) {
        return Err(INVALID);
    }
    artwork(&s, &format!("wide-{id}")).await
}
async fn artwork(s: &Server, id: &str) -> Result<Response> {
    let Json(data) = exchange(s, format!("ia-poster:{id}"), FAILED).await?;
    let bytes = STANDARD
        .decode(data.as_str().ok_or(FAILED)?)
        .map_err(|_| FAILED)?;
    let mime = picture_type(&bytes).ok_or(FAILED)?;
    Ok(([(header::CONTENT_TYPE, mime)], bytes).into_response())
}
fn picture_type(buf: &[u8]) -> Option<&'static str> {
    if buf.starts_with(&[255, 216, 255]) {
        Some("image/jpeg")
    } else if buf.starts_with(b"RIFF") && buf.get(8..12) == Some(b"WEBP") {
        Some("image/webp")
    } else if buf.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else {
        None
    }
}
type Posters = std::collections::VecDeque<(String, String)>;
pub(in crate::downloads::catalog) async fn image(id: &str) -> Checked<String> {
    let (shape, external, limit) = if let Some(key) = id.strip_prefix("wide-") {
        ("background/medium", key, 2_000_000)
    } else {
        ("poster/small", id, 360000)
    };
    ensure!(imdb(external));
    static POSTERS: LazyLock<Mutex<Posters>> = LazyLock::new(Mutex::default);
    if let Some((_, data)) = POSTERS.lock().await.iter().find(|p| p.0 == id) {
        return Ok(data.clone());
    }
    static HTTP: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
    if HTTP.get().is_none() {
        let _ = HTTP.set(
            Client::builder()
                .https_only(true)
                .no_proxy()
                .connect_timeout(Duration::from_secs(5))
                .redirect(Policy::custom(|a| {
                    let u = a.url();
                    if a.previous().len() < 3
                        && u.scheme() == "https"
                        && u.port().is_none()
                        && u.username().is_empty()
                        && u.password().is_none()
                        && matches!(
                            u.host_str(),
                            Some("images.metahub.space" | "live.metahub.space")
                        )
                    {
                        a.follow()
                    } else {
                        a.stop()
                    }
                }))
                .user_agent("Cinema/1.0 (personal media library)")
                .build()?,
        );
    }
    let mut response = HTTP
        .get()
        .context("poster client")?
        .get(format!(
            "https://images.metahub.space/{shape}/{external}/img"
        ))
        .timeout(Duration::from_secs(9))
        .send()
        .await?;
    ensure!(response.status() == StatusCode::OK);
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        ensure!(buf.len() + chunk.len() <= limit);
        buf.extend_from_slice(&chunk);
    }
    ensure!(picture_type(&buf).is_some());
    let encoded = STANDARD.encode(buf);
    let mut cache = POSTERS.lock().await;
    while cache.len() >= 96
        || cache.iter().map(|v| v.1.len()).sum::<usize>() + encoded.len() > 16_000_000
    {
        cache.pop_front();
    }
    cache.push_back((id.into(), encoded.clone()));
    Ok(encoded)
}

fn movie_card(m: &Value, b: &Browse) -> Option<Value> {
    let id = m["imdb_code"].as_str().filter(|s| imdb(s))?;
    let name = label(&m["title"]);
    if name.trim().is_empty() {
        return None;
    }
    let year = number(&m["year"])
        .filter(|y| *y > 0)
        .map(|y| y.to_string())
        .unwrap_or_default();
    let q = Lookup {
        kind: "movie".into(),
        id: id.into(),
        ..Default::default()
    };
    let mut versions = movie_versions(m);
    versions.retain(|r| b.quality.is_empty() || r.quality == b.quality);
    if versions.is_empty() {
        return None;
    }
    let rating = m["rating"]
        .as_f64()
        .filter(|r| *r > 0.0 && *r <= 10.0)
        .map(|r| format!("{r:.1}"));
    Some(json!({"id":id,"name":name,"year":year,"rating":rating,
            "title":directory(&name,&year,&q),"versions":versions}))
}
fn cards(movies: &Value, b: &Browse) -> Checked<Value> {
    let data = &movies["data"];
    let total = number(&data["movie_count"]).context("count")?;
    let mut items = Vec::new();
    let mut seen = HashSet::new();
    for m in data["movies"].as_array().into_iter().flatten() {
        let Some(id) = m["imdb_code"].as_str().filter(|x| imdb(x)) else {
            continue;
        };
        if seen.insert(id)
            && let Some(item) = movie_card(m, b)
        {
            items.push(item);
        }
    }
    Ok(json!({"total":total,"items":items,"more":u64::from(b.page)*PAGE<total}))
}

struct Episode {
    q: Lookup,
    name: String,
    versions: Vec<Release>,
}
fn episodes(data: &Value, page: u32) -> Checked<Value> {
    static MARK: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)(?:^|[ ._-])s(\d{1,4})e(\d{1,4})\b").unwrap());
    let total = number(&data["torrents_count"]).context("tv count")?;
    let mut rows = Vec::<Episode>::new();
    let mut seen = HashSet::new();
    for entry in data["torrents"].as_array().into_iter().flatten() {
        let (Some(im), Some(s @ 1..=9999), Some(e @ 1..=9999)) = (
            number(&entry["imdb_id"]),
            number(&entry["season"]),
            number(&entry["episode"]),
        ) else {
            continue;
        };
        let id = format!("tt{im:07}");
        if im == 0 || !imdb(&id) {
            continue;
        }
        let release = label(&entry["title"]);
        let Some(mark) = MARK.find(&release) else {
            continue;
        };
        if !matches_episode(&release, s as u16, Some(e as u16)) {
            continue;
        }
        let name = release[..mark.start()]
            .replace(['.', '_'], " ")
            .trim()
            .to_owned();
        if name.is_empty() {
            continue;
        }
        let Some(r) = torrent(
            &entry["hash"],
            release,
            "EZTV",
            &entry["size_bytes"],
            &entry["seeds"],
        ) else {
            continue;
        };
        if !seen.insert(r.source.clone()) {
            continue;
        }
        let q = Lookup {
            kind: "series".into(),
            id,
            season: Some(s as u16),
            episode: Some(e as u16),
            ..Default::default()
        };
        if let Some(row) = rows
            .iter_mut()
            .find(|v| v.q.id == q.id && v.q.season == q.season && v.q.episode == q.episode)
        {
            row.versions.push(r);
        } else {
            rows.push(Episode {
                q,
                name,
                versions: vec![r],
            });
        }
    }
    let items: Vec<_> = rows
        .into_iter()
        .map(|row| {
            let q = row.q;
            json!({"id":q.id,"name":row.name,"year":"","season":q.season,"episode":q.episode,
            "title":directory(&row.name,"",&q),"versions":row.versions})
        })
        .collect();
    Ok(json!({"total":total,"items":items,"more":u64::from(page)*TV_PAGE<total}))
}
pub(in crate::downloads::catalog) async fn page(raw: &str) -> Checked<Value> {
    let b: Browse = serde_json::from_str(raw)?;
    ensure!(b.valid());
    let c = http()?;
    if b.kind == "series" {
        let v = data(
            c.get("https://eztvx.to/api/get-torrents")
                .query(&[("limit", TV_PAGE), ("page", u64::from(b.page))]),
        )
        .await?;
        return episodes(&v, b.page);
    }
    if picks::curated(&b.sort) {
        return picks::feed(b, &c).await;
    }
    all_movies(&c, &b, &b.sort).await
}
async fn all_movies(c: &Client, b: &Browse, sort: &str) -> Checked<Value> {
    let mut req = c
        .get(MOVIES)
        .query(&[("limit", PAGE), ("page", u64::from(b.page))])
        .query(&[("sort_by", sort), ("order_by", "desc")]);
    if !b.genre.is_empty() {
        req = req.query(&[("genre", &b.genre)]);
    }
    if !b.quality.is_empty() {
        req = req.query(&[("quality", &b.quality)]);
    }
    let mut result = cards(&data(req).await?, b)?;
    if let Some(rows) = result["items"].as_array_mut() {
        let year = picks::current_year();
        rows.retain(|m| number(&m["year"]).is_none_or(|y| y <= year));
    }
    Ok(result)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validates_poster_formats() {
        assert_eq!(picture_type(b"RIFF1234WEBPdata"), Some("image/webp"));
        assert_eq!(picture_type(b"RIFF1234WAVE"), None);
        assert_eq!(picture_type(b"<svg/onload=x>"), None);
    }
    #[test]
    fn episodes_group_only_one_identity_and_scope() {
        let row = json!({"imdb_id":"903747","season":"1","episode":"2","title":"Example S01E02 720p WEB","hash":"a".repeat(40),"size_bytes":"2048","seeds":8});
        let mut other = row.clone();
        other["title"] = json!("Example S01E02 1080p WEB");
        other["hash"] = json!("b".repeat(40));
        let mut wrong = row.clone();
        wrong["episode"] = json!(3);
        wrong["hash"] = json!("c".repeat(40));
        let out = episodes(
            &json!({"torrents_count":101,"torrents":[row,row,other,wrong]}),
            1,
        )
        .unwrap();
        assert_eq!(out["items"].as_array().unwrap().len(), 1);
        assert_eq!(out["items"][0]["id"], "tt0903747");
        assert_eq!(out["items"][0]["versions"].as_array().unwrap().len(), 2);
        assert_eq!(out["more"], true);
    }
    #[test]
    fn page_filter_and_paging() {
        let mut b: Browse = serde_json::from_value(
            json!({"kind":"movie","sort":"download_count","page":2,"quality":"1080p"}),
        )
        .unwrap();
        assert!(b.valid());
        let data = json!({"data":{"movie_count":48,"movies":[{"title":"Film","imdb_code":"tt1234567","year":2000,
            "torrents":[{"quality":"1080p","size_bytes":23,"hash":"a".repeat(40)},{"quality":"720p","size_bytes":12,"hash":"b".repeat(40)}]}]}});
        let v = cards(&data, &b).unwrap();
        assert_eq!(v["more"], false);
        assert_eq!(v["items"][0]["versions"].as_array().unwrap().len(), 1);
        b.sort = "https://example.org".into();
        assert!(!b.valid());
    }
}
