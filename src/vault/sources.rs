use super::*;
use serde::Serialize;

pub fn valid_hash(hash: &str) -> bool {
    hash.len() == 40 && hash.bytes().all(|b| b.is_ascii_hexdigit())
}
#[derive(Deserialize)]
pub(super) struct Search {
    term: String,
}
#[derive(Serialize, Debug)]
struct Release {
    title: String,
    hash: String,
    size: u64,
    seeds: Option<u64>,
    source: &'static str,
}
async fn knaben(c: &Client, term: &str) -> Result<Vec<Release>> {
    let req = c
        .get("https://api.knaben.org/v2/search?xxx&s=45&o=seeders")
        .query(&[("q", term)]);
    let buf = bounded(req, 3_000_000).await?;
    let data: Value = serde_json::from_slice(&buf).map_err(|_| REMOTE)?;
    Ok(data["hits"]
        .as_array()
        .ok_or(REMOTE)?
        .iter()
        .take(45)
        .map(|v| Release {
            title: clean(&v["title"], 260),
            hash: clean(&v["hash"], 64),
            size: v["bytes"].as_u64().unwrap_or(0),
            seeds: v["seeders"].as_u64(),
            source: "Knaben",
        })
        .collect())
}
#[derive(Deserialize)]
struct Feed {
    channel: Channel,
}
#[derive(Deserialize)]
struct Channel {
    #[serde(default)]
    item: Vec<Item>,
}
#[derive(Deserialize)]
#[serde(default)]
#[derive(Default)]
struct Item {
    title: String,
    #[serde(rename = "infoHash")]
    hash: String,
    size: String,
    seeders: String,
}
fn bytes(size: &str) -> u64 {
    let Some((n, unit)) = size.trim().split_once(' ') else {
        return 0;
    };
    let Some(exp) = ["B", "KiB", "MiB", "GiB", "TiB"]
        .iter()
        .position(|u| *u == unit)
    else {
        return 0;
    };
    (n.parse::<f64>().unwrap_or(0.) * (1u64 << (exp * 10)) as f64) as u64
}
fn parse_feed(buf: &[u8]) -> Result<Vec<Release>> {
    let feed: Feed = quick_xml::de::from_reader(buf).map_err(|_| REMOTE)?;
    Ok(feed
        .channel
        .item
        .into_iter()
        .take(75)
        .map(|v| Release {
            title: v.title.trim().chars().take(260).collect(),
            hash: v.hash,
            size: bytes(&v.size),
            seeds: v.seeders.parse().ok(),
            source: "Sukebei",
        })
        .collect())
}
async fn sukebei(c: &Client, term: &str) -> Result<Vec<Release>> {
    let req = c
        .get("https://sukebei.nyaa.si/?page=rss&c=2_2")
        .query(&[("q", term)]);
    parse_feed(&bounded(req, 2_000_000).await?)
}
fn merge(hits: impl Iterator<Item = Release>) -> Vec<Release> {
    let mut map = HashMap::new();
    for mut v in hits {
        if !valid_hash(&v.hash) || v.title.is_empty() {
            continue;
        }
        v.hash.make_ascii_lowercase();
        let slot = map.entry(v.hash.clone()).or_insert_with(|| Release {
            title: v.title.clone(),
            hash: v.hash,
            size: v.size,
            seeds: v.seeds,
            source: v.source,
        });
        slot.seeds = slot.seeds.max(v.seeds);
        if slot.source != v.source {
            slot.source = "Knaben · Sukebei";
        }
    }
    let mut out: Vec<_> = map.into_values().collect();
    out.sort_by(|a, b| b.seeds.cmp(&a.seeds).then_with(|| a.title.cmp(&b.title)));
    out
}
pub(super) async fn search(State(s): State<App>, h: HeaderMap, Json(input): Json<Search>) -> Api {
    let d = access(&s, &h).await?;
    let _slot = d.searches.try_acquire().map_err(|_| BUSY)?;
    let term = input.term.trim();
    if term.chars().count() < 2 || term.len() > 320 || term.chars().any(char::is_control) {
        return Err(INVALID);
    }
    let (a, b) = tokio::join!(knaben(&d.client, term), sukebei(&d.client, term));
    let mut unavailable = vec![];
    if a.is_err() {
        unavailable.push("Knaben")
    }
    if b.is_err() {
        unavailable.push("Sukebei")
    }
    if unavailable.len() == 2 {
        return Err(Fault(
            StatusCode::BAD_GATEWAY,
            "两个搜索来源均不可用，请稍后重试",
        ));
    }
    let items = merge(
        a.unwrap_or_default()
            .into_iter()
            .chain(b.unwrap_or_default()),
    );
    Ok(Json(json!({"items":items,"unavailable":unavailable})))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn feed_and_duplicates() {
        let feed=br#"<rss xmlns:nyaa="https://example.org/"><channel><title>Test</title>
        <item><title>A &amp; B</title><nyaa:infoHash>ABCDEF0123456789ABCDEF0123456789ABCDEF01</nyaa:infoHash><nyaa:seeders>4</nyaa:seeders><nyaa:size>1.5 GiB</nyaa:size></item>
        <item><title>Bad</title><nyaa:infoHash>bad</nyaa:infoHash></item></channel></rss>"#;
        let mut hits = parse_feed(feed).unwrap();
        assert_eq!(hits[0].title, "A & B");
        assert_eq!(hits[0].size, 1610612736);
        hits.push(Release {
            hash: hits[0].hash.to_lowercase(),
            title: "Demo".into(),
            size: 1,
            seeds: Some(2),
            source: "Knaben",
        });
        let result = merge(hits.into_iter());
        assert_eq!(result.len(), 1);
        assert_eq!(result[0].seeds, Some(4));
        assert!(result[0].source.contains("Knaben"));
        assert!(parse_feed(b"<html/>").is_err());
    }
}
