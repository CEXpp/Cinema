//! Untrusted indexes supply metadata only. Never follow provider links or trackers.
use super::*;
use regex::Regex;
use std::{
    collections::{BTreeMap, HashSet},
    sync::LazyLock,
};

const META: &str = "https://v3-cinemeta.strem.io";
const RELEASES: &str = "https://apibay.org/q.php";
const MOVIES: &str = "https://movies-api.accel.li/api/v2/list_movies.json";
// Open films often absent from the general search index.
const OPEN: &[(&str, &str, &str, &str, &str)] = &[
    ("tt1727587", "Sintel", "辛特尔", "2010", "Sintel"),
    (
        "tt1254207",
        "Big Buck Bunny",
        "大雄兔",
        "2008",
        "BigBuckBunny_328",
    ),
];

#[derive(Deserialize, Serialize, Default)]
#[serde(default, deny_unknown_fields)]
pub(super) struct Lookup {
    kind: String,
    query: String,
    id: String,
    season: Option<u16>,
    episode: Option<u16>,
}
fn imdb(id: &str) -> bool {
    (9..=12).contains(&id.len())
        && id.starts_with("tt")
        && id[2..].bytes().all(|n| n.is_ascii_digit())
}
impl Lookup {
    fn valid(&self) -> bool {
        let series = self.kind == "series";
        (series || self.kind == "movie")
            && if self.id.is_empty() {
                self.season.is_none()
                    && self.episode.is_none()
                    && self.query.len() <= 180
                    && self.query.chars().any(char::is_alphanumeric)
                    && !self.query.chars().any(char::is_control)
            } else {
                imdb(&self.id)
                    && self.query.is_empty()
                    && match (self.season, self.episode) {
                        (None, None) => true,
                        (Some(1..=9999), None | Some(1..=9999)) => series,
                        _ => false,
                    }
            }
    }
}
pub(super) async fn endpoint(State(s): State<App>, h: HeaderMap, Json(input): Json<Lookup>) -> Api {
    requester(&s, &h).await?;
    if !input.valid() {
        return Err(INVALID);
    }
    let body = serde_json::to_string(&input).map_err(|_| INVALID)?;
    exchange(
        &s,
        format!("ia-online:{body}"),
        Fault(StatusCode::BAD_GATEWAY, "在线目录暂时无法访问，请稍后重试"),
    )
    .await
}
async fn data(request: RequestBuilder) -> Checked<Value> {
    tokio::time::timeout(Duration::from_secs(9), fetch(request)).await?
}
fn summary(v: &Value, kind: &str) -> Option<Value> {
    let id = v["id"].as_str()?;
    let name = label(&v["name"]);
    if !imdb(id) || v["type"] != kind || name.trim().is_empty() {
        return None;
    }
    Some(json!({"id":id,"name":name,"year":label(&v["releaseInfo"])}))
}
async fn search(c: &Client, q: &Lookup) -> Checked<Value> {
    let term = q.query.trim();
    if imdb(term) {
        let v = data(c.get(format!("{META}/meta/{}/{term}.json", q.kind))).await?;
        return Ok(
            json!({"items":summary(&v["meta"],&q.kind).filter(|v|v["id"]==term).into_iter().collect::<Vec<_>>() }),
        );
    }
    let mut url = Url::parse(&format!("{META}/catalog/{}/top", q.kind))?;
    url.path_segments_mut()
        .unwrap()
        .push(&format!("search={term}.json"));
    let mut items = Vec::new();
    if q.kind == "movie" {
        for &(id, name, zh, year, _) in OPEN {
            if name.eq_ignore_ascii_case(term)
                || zh == term
                || (term == "大兔子" && name == "Big Buck Bunny")
            {
                items.push(json!({"id":id,"name":name,"year":year}));
            }
        }
    }
    match data(c.get(url)).await {
        Ok(v) => {
            for m in v["metas"].as_array().context("metas")? {
                if let Some(item) = summary(m, &q.kind)
                    && !items.iter().any(|f| f["id"] == item["id"])
                {
                    items.push(item);
                }
                if items.len() >= 20 {
                    break;
                }
            }
        }
        Err(e) if items.is_empty() => return Err(e),
        _ => {}
    }
    Ok(json!({"items":items}))
}

#[derive(Serialize, Debug)]
struct Release {
    name: String,
    source: String,
    provider: String,
    size: u64,
    quality: String,
    seeds: Option<u64>,
}
fn quality(s: &str) -> String {
    for word in s.split(|x: char| !x.is_ascii_alphanumeric()) {
        match word.to_ascii_lowercase().as_str() {
            "2160p" | "2160" | "4k" | "uhd" => return "2160p".into(),
            "1080p" | "1080" | "fhd" => return "1080p".into(),
            "720p" | "720" => return "720p".into(),
            "480p" | "480" => return "480p".into(),
            _ => {}
        }
    }
    "未标注".into()
}
fn torrent(
    hash: &Value,
    name: String,
    provider: &str,
    size: &Value,
    seeds: &Value,
) -> Option<Release> {
    let h = hash.as_str()?;
    let size = number(size)?;
    if h.len() != 40
        || !h.bytes().all(|n| n.is_ascii_hexdigit())
        || h.bytes().all(|x| x == b'0')
        || name.is_empty()
        || !(1..=i64::MAX as u64).contains(&size)
    {
        return None;
    }
    Some(Release {
        source: format!("btih:{}", h.to_ascii_lowercase()),
        provider: provider.to_owned(),
        quality: quality(&name),
        name,
        size,
        seeds: number(seeds),
    })
}
fn movies(v: &Value, id: &str) -> Vec<Release> {
    v["data"]["movies"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| m["imdb_code"] == id)
        .flat_map(movie_versions)
        .collect()
}
fn movie_versions(m: &Value) -> Vec<Release> {
    let mut out = Vec::new();
    for f in m["torrents"].as_array().into_iter().flatten() {
        let name = format!(
            "{} · {} {} {} {}",
            label(m.get("title_long").unwrap_or(&m["title"])),
            label(&f["quality"]),
            label(&f["type"]),
            label(&f["video_codec"]),
            label(&f["audio_channels"])
        );
        if let Some(mut r) = torrent(&f["hash"], name, "YTS", &f["size_bytes"], &f["seeds"]) {
            r.quality = quality(&label(&f["quality"]));
            out.push(r)
        }
    }

    out
}
fn normalize(s: &str) -> String {
    s.split(|ch: char| !ch.is_alphanumeric())
        .filter(|x| !x.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
fn matches_episode(s: &str, season: u16, episode: Option<u16>) -> bool {
    static TAG: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(?:s|season\s*)(\d{1,4})(?:\s*e(?:pisode\s*)?(\d{1,4}))?\b").unwrap()
    });
    static RANGE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)^\s*(?:-|to\s+|&|,|through\s+)\s*(?:s|e)?\d").unwrap());
    let text = normalize(s);
    let mut tags = TAG.captures_iter(&text);
    let Some(tag) = tags.next() else { return false };
    if tags.next().is_some()
        || tag[1].parse::<u16>().ok() != Some(season)
        || tag.get(2).and_then(|n| n.as_str().parse::<u16>().ok()) != episode
    {
        return false;
    }
    if let Some(raw) = TAG.find(&s.replace(['.', '_'], " ")) {
        let tail = &s[raw.end()..];
        if RANGE.is_match(tail) {
            return false;
        }
    }
    true
}
fn indexed(v: &Value, q: &Lookup, title: &str) -> Vec<Release> {
    let prefix = normalize(title) + " ";
    v.as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| {
            let name = f["name"].as_str()?;
            let cat = number(&f["category"])?;
            let id = f["imdb"].as_str().unwrap_or("");
            if let Some(season) = q.season {
                if !matches!(cat, 205 | 208 | 222)
                    || !matches_episode(name, season, q.episode)
                    || (id != q.id && (!id.is_empty() || !normalize(name).starts_with(&prefix)))
                {
                    return None;
                }
            } else if id != q.id || !matches!(cat, 201 | 207 | 211) {
                return None;
            }
            torrent(
                &f["info_hash"],
                label(&f["name"]),
                "BT",
                &f["size"],
                &f["seeders"],
            )
        })
        .collect()
}

fn season_map(meta: &Value) -> BTreeMap<u16, Vec<u16>> {
    let mut map = BTreeMap::<u16, Vec<u16>>::new();
    for ep in meta["videos"].as_array().into_iter().flatten() {
        if let (Some(s @ 1..=9999), Some(e @ 1..=9999)) =
            (number(&ep["season"]), number(&ep["episode"]))
        {
            map.entry(s as u16).or_default().push(e as u16);
        }
    }
    for eps in map.values_mut() {
        eps.sort_unstable();
        eps.dedup();
    }
    map
}
fn directory(title: &str, year: &str, q: &Lookup) -> String {
    let clean = title.replace(
        |ch: char| ch.is_control() || r#"\/:*?"<>|[]"#.contains(ch),
        " ",
    );
    let mut name = clean.trim_matches([' ', '.']).to_owned();
    while name.len() > 175 {
        name.pop();
    }
    if name.is_empty() {
        name = q.id.clone()
    }
    if let Some(y) = year
        .get(..4)
        .filter(|s| s.bytes().all(|b| b.is_ascii_digit()))
    {
        name.push_str(&format!(" ({y})"))
    }
    name.push_str(&format!(" [imdbid-{}]", q.id));
    if let Some(s) = q.season {
        name.push_str(&format!(" S{s:02}"));
        if let Some(e) = q.episode {
            name.push_str(&format!("E{e:02}"))
        }
    }
    name
}

async fn versions_for(c: &Client, q: &Lookup, title: &str) -> (Vec<Release>, bool) {
    let id = &q.id;
    let cat = if q.season.is_some() {
        "205,208,222"
    } else {
        "201,207,211"
    };
    let by_id = data(c.get(RELEASES).query(&[("q", id.as_str()), ("cat", cat)]));
    let secondary = async {
        if let Some(s) = q.season {
            let episode = q.episode.map(|e| format!("E{e:02}")).unwrap_or_default();
            let query = format!("{title} S{s:02}{episode}");
            let rows = data(
                c.get(RELEASES)
                    .query(&[("q", query.as_str()), ("cat", cat)]),
            )
            .await?;
            ensure!(rows.is_array());
            Ok::<_, anyhow::Error>(indexed(&rows, q, title))
        } else {
            let rows = data(c.get(MOVIES).query(&[("query_term", id)])).await?;
            ensure!(rows["data"].is_object());
            Ok(movies(&rows, id))
        }
    };
    let archive = async {
        let mut out = Vec::new();
        if q.kind == "movie"
            && let Some(entry) = OPEN.iter().find(|m| m.0 == id)
        {
            let listing =
                tokio::time::timeout(Duration::from_secs(10), listing(&client()?, entry.4))
                    .await??;
            for f in listing.versions {
                out.push(Release {
                    quality: f
                        .height
                        .filter(|&h| h > 0)
                        .map(|h| format!("{h}p"))
                        .unwrap_or_else(|| quality(&f.name)),
                    provider: format!("Internet Archive · {}", listing.license),
                    size: f.size,
                    source: f.source,
                    name: f.name,
                    seeds: None,
                });
            }
        }
        Ok::<_, anyhow::Error>(out)
    };
    let (a, b, d) = tokio::join!(by_id, secondary, archive);
    let partial = a.as_ref().map_or(true, |v| !v.is_array()) || b.is_err() || d.is_err();
    let mut items = d.unwrap_or_default();
    items.extend(b.unwrap_or_default());
    if let Ok(v) = a {
        items.extend(indexed(&v, q, title))
    }
    let mut seen = HashSet::new();
    items.retain(|r| seen.insert(r.source.clone()));
    items.sort_by_key(|r| std::cmp::Reverse(r.seeds.unwrap_or(u64::MAX)));
    (items, partial)
}

pub(super) mod names;
pub(super) mod wall;
fn catalog_hop(from: &Url, to: &Url) -> bool {
    from.origin().ascii_serialization() == META
        && to.origin().ascii_serialization() == "https://cinemeta-catalogs.strem.io"
        && to.username().is_empty()
        && to.password().is_none()
        && to.query().is_none()
        && to.fragment().is_none()
        && ["top", "year"].iter().any(|s| {
            from.path().starts_with(&format!("/catalog/movie/{s}/"))
                && to.path() == format!("/{s}{}", from.path())
        })
}
fn http() -> Checked<Client> {
    Ok(Client::builder()
        .https_only(true)
        .no_proxy()
        .redirect(Policy::custom(|a| match a.previous() {
            [first] if catalog_hop(first, a.url()) => a.follow(),
            _ => a.stop(),
        }))
        .connect_timeout(Duration::from_secs(5))
        .user_agent("Cinema/1.0 (personal media library)")
        .build()?)
}
pub(super) async fn resolve(raw: &str) -> Checked<Value> {
    let q: Lookup = serde_json::from_str(raw)?;
    ensure!(q.valid());
    let c = http()?;
    if q.id.is_empty() {
        return search(&c, &q).await;
    }
    let response = data(c.get(format!("{META}/meta/{}/{}.json", q.kind, q.id))).await?;
    let m = &response["meta"];
    let mut item = summary(m, &q.kind).context("item")?;
    ensure!(item["id"] == q.id);
    let name = label(&m["name"]);
    let mut seasons = BTreeMap::new();
    if q.kind == "series" {
        seasons = season_map(m);
        if let Some(s) = q.season {
            let episodes = seasons.get(&s).context("season")?;
            if let Some(e) = q.episode {
                ensure!(episodes.contains(&e));
            }
        }
    }
    item["rating"] = json!(label(&m["imdbRating"]));
    item["overview"] = json!(
        m["description"]
            .as_str()
            .unwrap_or("")
            .chars()
            .take(700)
            .collect::<String>()
    );
    let (versions, partial) = if q.kind == "series" && q.season.is_none() {
        (vec![], false)
    } else {
        versions_for(&c, &q, &name).await
    };
    Ok(
        json!({"item":item,"seasons":seasons,"versions":versions,"partial":partial,
        "title":directory(&name,&label(&m["releaseInfo"]),&q)}),
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inputs_and_paths() {
        let mut q = Lookup {
            kind: "movie".into(),
            query: "流浪地球 Ⅱ".into(),
            ..Default::default()
        };
        assert!(q.valid());
        q.query.clear();
        q.id = "tt1234567".into();
        assert!(q.valid());
        assert!(valid_name(&directory(
            &"../a:b\\测试".repeat(60),
            "2008–2011",
            &q
        )));
        q.season = Some(1);
        assert!(!q.valid());
        q.kind = "series".into();
        assert!(q.valid());
        assert_eq!(
            directory("Test", "2008–2011", &q),
            "Test (2008) [imdbid-tt1234567] S01"
        );
        q.id = "tt1234/../malicious".into();
        assert!(!q.valid());
    }
    #[test]
    fn only_cinemeta_chart_redirects() {
        let from =
            Url::parse("https://v3-cinemeta.strem.io/catalog/movie/top/skip=0.json").unwrap();
        let to = Url::parse("https://cinemeta-catalogs.strem.io/top/catalog/movie/top/skip=0.json")
            .unwrap();
        assert!(catalog_hop(&from, &to));
        assert!(!catalog_hop(&to, &to));
        for u in [
            "http://cinemeta-catalogs.strem.io",
            "https://127.0.0.1",
            "https://cinemeta-catalogs.strem.io.other.test",
            "https://example.com@cinemeta-catalogs.strem.io",
        ] {
            assert!(!catalog_hop(
                &from,
                &Url::parse(&format!("{u}{}", to.path())).unwrap()
            ));
        }
        assert!(!catalog_hop(&from, &to.join("/unrelated").unwrap()));
    }
    #[test]
    fn scope_and_identity() {
        for tag in [
            "Show.S01-S03",
            "Show S01E01",
            "Show S01 S02",
            "Show Season 1-4",
            "Show.S02",
            "Show.S01E03-E06",
        ] {
            assert!(!matches_episode(tag, 1, None), "{tag}");
        }
        assert!(matches_episode("Show.S01.1080p", 1, None));
        assert!(matches_episode("Show.S01E02.2160p", 1, Some(2)));
        assert!(!matches_episode("Show.S01E02-03", 1, Some(2)));
        let q = Lookup {
            kind: "series".into(),
            id: "tt1234567".into(),
            season: Some(1),
            ..Default::default()
        };
        let mut item = json!({"name":"Show.S01.4K","info_hash":"a".repeat(40),"size":"99999999999","category":"208","seeders":"24"});
        assert_eq!(indexed(&json!([item]), &q, "Show")[0].quality, "2160p");
        assert!(indexed(&json!([item]), &q, "Other").is_empty());
        item["imdb"] = json!("tt9999999");
        assert!(indexed(&json!([item]), &q, "Show").is_empty());
        assert!(
            torrent(
                &json!("https://example.org/"),
                "x".into(),
                "bt",
                &json!(42),
                &Value::Null
            )
            .is_none()
        );
    }
}
