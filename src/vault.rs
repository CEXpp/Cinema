use super::*;
use axum::http::HeaderValue;
use tokio::sync::Semaphore;
mod sources;
pub use sources::valid_hash;

const REMOTE: Fault = Fault(
    StatusCode::BAD_GATEWAY,
    "FansDB 暂时不可用，请检查连接与 API 授权后重试",
);
const BUSY: Fault = Fault(StatusCode::TOO_MANY_REQUESTS, "请求较多，请稍后再试");
const SCENES: &str = r#"query Catalog($input:SceneQueryInput!){
  queryScenes(input:$input){ count scenes {
    id title release_date code duration details images { url }
    studio { name } performers { performer { id name } } tags { name } urls { url }
  }}
}"#;

pub struct Discovery {
    api_key: HeaderValue,
    client: Client,
    covers: Mutex<HashMap<String, (Instant, String)>>,
    slots: Semaphore,
    searches: Semaphore,
}
impl Discovery {
    pub fn new() -> anyhow::Result<Self> {
        let raw = std::fs::read_to_string("/run/secrets/fansdb.key")?;
        anyhow::ensure!(
            (16..=4096).contains(&raw.trim().len()),
            "Invalid FansDB credential file"
        );
        let mut api_key = HeaderValue::from_str(raw.trim())?;
        api_key.set_sensitive(true);
        Ok(Self {
            api_key,
            client: Client::builder()
                .no_proxy()
                .https_only(true)
                .redirect(reqwest::redirect::Policy::none())
                .timeout(Duration::from_secs(16))
                .connect_timeout(Duration::from_secs(6))
                .user_agent("Cinema/1.0 (personal media library)")
                .build()?,
            covers: Mutex::default(),
            slots: Semaphore::new(8),
            searches: Semaphore::new(2),
        })
    }
    async fn graphql(&self, query: &str, variables: Value) -> Result<Value> {
        let r = self
            .client
            .post("https://fansdb.cc/graphql")
            .header("ApiKey", self.api_key.clone())
            .json(&json!({"query":query,"variables":variables}));
        let bytes = bounded(r, 2_000_000).await?;
        let mut v: Value = serde_json::from_slice(&bytes).map_err(|_| REMOTE)?;
        if !v["data"].is_object() || v["errors"].as_array().is_some_and(|e| !e.is_empty()) {
            return Err(REMOTE);
        }
        Ok(v["data"].take())
    }
}
async fn bounded(request: RequestBuilder, limit: usize) -> Result<Vec<u8>> {
    let mut r = request.send().await.map_err(|_| REMOTE)?;
    if r.status() != StatusCode::OK {
        return Err(REMOTE);
    }
    let mut out = Vec::new();
    while let Some(b) = r.chunk().await.map_err(|_| REMOTE)? {
        if out.len() + b.len() > limit {
            return Err(REMOTE);
        }
        out.extend_from_slice(&b);
    }
    Ok(out)
}
pub fn routes() -> Router<App> {
    Router::new()
        .route("/scenes", post(scenes))
        .route("/cover/{id}", get(cover))
        .route("/search", post(sources::search))
}
async fn access<'a>(s: &'a Server, h: &HeaderMap) -> Result<&'a Discovery> {
    let d = s.discovery.as_ref().filter(|_| s.private).ok_or(DENIED)?;
    s.admin(h).await?;
    Ok(d)
}
fn clean(v: &Value, n: usize) -> String {
    v.as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .filter(|c| !c.is_control())
        .take(n)
        .collect()
}
fn valid_url(s: &str) -> Option<reqwest::Url> {
    reqwest::Url::parse(s).ok().filter(|u| {
        u.scheme() == "https"
            && u.port().is_none()
            && u.username().is_empty()
            && u.password().is_none()
    })
}
fn fan_cover(s: &str) -> bool {
    valid_url(s).is_some_and(|u| u.host_str() == Some("fansdb.cc"))
}
fn official(url: &str) -> Option<&str> {
    let u = valid_url(url)?;
    let host = u.host_str()?;
    [
        "fantia.jp",
        "share.myfreecams.com",
        "manyvids.com",
        "fansly.com",
        "onlyfans.com",
        "jvid.com",
        "swag.live",
        "adult.contents.fc2.com",
        "contents.fc2.com",
        "fanvue.com",
    ]
    .into_iter()
    .any(|domain| host == domain || host == format!("www.{domain}"))
    .then_some(url)
}
#[derive(Deserialize)]
struct Browse {
    page: u32,
    sort: String,
    term: String,
    performer: Option<String>,
}
async fn scenes(State(s): State<App>, h: HeaderMap, Json(f): Json<Browse>) -> Api {
    let d = access(&s, &h).await?;
    let _slot = d.searches.try_acquire().map_err(|_| BUSY)?;
    if !(1..=2000).contains(&f.page)
        || !matches!(f.sort.as_str(), "DATE" | "CREATED_AT" | "TRENDING")
        || f.term.len() > 220
    {
        return Err(INVALID);
    }
    let mut input = json!({"page":f.page,"per_page":24,"sort":f.sort,"direction":"DESC"});
    let term = f.term.trim();
    let mut people = vec![];
    if let Some(person) = f.performer {
        Uuid::parse_str(&person).map_err(|_| INVALID)?;
        input["performers"] = json!({"value":[person],"modifier":"INCLUDES"});
    } else if !term.is_empty() {
        input["text"] = json!(term);
        if f.page == 1
            && let Ok(data) = d
                .graphql(
                    "query People($q:String!){searchPerformer(term:$q,limit:6){id name}}",
                    json!({"q":term}),
                )
                .await
        {
            for p in data["searchPerformer"].as_array().into_iter().flatten() {
                people.push(json!({"id":p["id"],"name":clean(&p["name"],80)}));
            }
        }
    }
    let data = d.graphql(SCENES, json!({"input":input})).await?;
    let group = &data["queryScenes"];
    let mut items = vec![];
    let mut covers = d.covers.lock().await;
    covers.retain(|_, (t, _)| t.elapsed() < Duration::from_secs(3600));
    for scene in group["scenes"].as_array().ok_or(REMOTE)?.iter().take(24) {
        let id = clean(&scene["id"], 40);
        if Uuid::parse_str(&id).is_err() {
            continue;
        }
        let cover = scene["images"][0]["url"]
            .as_str()
            .filter(|s| fan_cover(s) && s.len() < 2048);
        if let Some(url) = cover {
            if covers.len() >= 600
                && let Some(first) = covers
                    .iter()
                    .min_by_key(|(_, v)| v.0)
                    .map(|(k, _)| k.clone())
            {
                covers.remove(&first);
            }
            covers.insert(id.clone(), (Instant::now(), url.to_owned()));
        }
        let cast: Vec<_> = scene["performers"]
            .as_array()
            .into_iter()
            .flatten()
            .take(12)
            .map(|p| {
                let v = &p["performer"];
                json!({"name":clean(&v["name"],80),"id":v["id"]})
            })
            .collect();
        let tags: Vec<_> = scene["tags"]
            .as_array()
            .into_iter()
            .flatten()
            .take(12)
            .map(|p| clean(&p["name"], 48))
            .collect();
        let links: Vec<_> = scene["urls"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|p| official(p["url"].as_str()?))
            .take(5)
            .collect();
        let date = clean(&scene["release_date"], 10);
        items.push(json!({"id":id,"title":clean(&scene["title"],240),"code":clean(&scene["code"],100),
          "date":if date.starts_with("1970"){""}else{&date},"studio":clean(&scene["studio"]["name"],120),
          "overview":clean(&scene["details"],900),"duration":scene["duration"].as_u64().unwrap_or(0),
          "cast":cast,"tags":tags,"links":links,"cover":cover.is_some()}))
    }
    Ok(Json(
        json!({"people":people,"items":items,"total":group["count"]}),
    ))
}
async fn cover(State(s): State<App>, h: HeaderMap, Path(id): Path<String>) -> Result<Response> {
    let d = access(&s, &h).await?;
    let _slot = tokio::time::timeout(Duration::from_secs(18), d.slots.acquire())
        .await
        .map_err(|_| BUSY)?
        .map_err(|_| BUSY)?;
    let url = d
        .covers
        .lock()
        .await
        .get(&id)
        .filter(|v| v.0.elapsed() < Duration::from_secs(3600))
        .map(|v| v.1.clone())
        .ok_or(INVALID)?;
    // The key is only attached to the fixed GraphQL POST, never to images or searches.
    let b = bounded(d.client.get(url), 6 * 1024 * 1024).await?;
    let mime = if b.starts_with(&[255, 216, 255]) {
        "image/jpeg"
    } else if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if b.starts_with(b"RIFF") && b.get(8..12) == Some(b"WEBP") {
        "image/webp"
    } else {
        return Err(REMOTE);
    };
    Ok(([(header::CONTENT_TYPE, mime)], b).into_response())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restrict_hosts() {
        assert!(fan_cover("https://fansdb.cc/image/example"));
        for u in [
            "http://fansdb.cc/",
            "https://fansdb.cc.example.org/",
            "https://fansdb.cc@localhost/",
            "https://fansdb.cc:8080/",
        ] {
            assert!(!fan_cover(u))
        }
        assert!(official("https://fantia.jp/posts/1").is_some());
        assert!(official("https://fantia.jp.example.com/").is_none());
    }
}
