//! Intersect a current editorial list with actual releases by IMDb identity.
// Index ordering is independent of the age of the files in the release feed.
use super::*;
use chrono::{Datelike, NaiveDate, Utc};
use std::{collections::VecDeque, sync::Arc};
use tokio::{sync::Semaphore, task::JoinSet};

fn now() -> NaiveDate {
    chrono::DateTime::<Utc>::from(std::time::SystemTime::now()).date_naive()
}
pub(super) fn current_year() -> u64 {
    now().year() as u64
}
const LIMIT: usize = 20;
const SHELVES: &[&str] = &["hot", "fresh", "rated"];
const GENRES: &[(&str, &str)] = &[
    ("action", "Action"),
    ("adventure", "Adventure"),
    ("animation", "Animation"),
    ("comedy", "Comedy"),
    ("crime", "Crime"),
    ("documentary", "Documentary"),
    ("drama", "Drama"),
    ("family", "Family"),
    ("horror", "Horror"),
    ("romance", "Romance"),
    ("sci-fi", "Sci-Fi"),
    ("thriller", "Thriller"),
];

pub(super) fn curated(name: &str) -> bool {
    SHELVES.contains(&name)
}
pub(super) fn genre_allowed(name: &str) -> bool {
    name.is_empty() || GENRES.iter().any(|(k, _)| *k == name)
}

fn year(m: &Value) -> Option<i32> {
    number(&m["year"])
        .and_then(|n| i32::try_from(n).ok())
        .or_else(|| m["releaseInfo"].as_str()?.get(..4)?.parse().ok())
}
fn released(m: &Value, today: NaiveDate) -> bool {
    let date = m["released"]
        .as_str()
        .and_then(|s| s.get(..10))
        .and_then(|s| s.parse::<NaiveDate>().ok());
    date.is_none_or(|d| d <= today) && year(m).is_some_and(|y| y <= today.year())
}
fn score(v: &Value) -> f64 {
    v.as_f64()
        .or_else(|| v.as_str()?.parse().ok())
        .filter(|n| *n > 0.0 && *n <= 10.0)
        .unwrap_or(0.0)
}
fn relevant(m: &Value, sort: &str, today: NaiveDate) -> bool {
    if !released(m, today) {
        return false;
    }
    let y = year(m).unwrap_or_default();
    match sort {
        "fresh" => y == today.year(),
        "hot" => y >= today.year() - 1,
        "rated" => score(&m["imdbRating"]).max(score(&m["rating"])) >= 7.0,
        _ => true,
    }
}

fn select(v: &Value, b: &Browse, today: NaiveDate) -> Checked<Vec<Value>> {
    let mut seen = HashSet::new();
    let mut list: Vec<_> = v["metas"]
        .as_array()
        .context("catalog")?
        .iter()
        .filter(|m| {
            m["type"] == "movie"
                && relevant(m, &b.sort, today)
                && m["id"]
                    .as_str()
                    .is_some_and(|id| imdb(id) && seen.insert(id))
        })
        .cloned()
        .collect();
    if b.sort == "fresh" {
        list.sort_by(|a, b| b["released"].as_str().cmp(&a["released"].as_str()));
    } else if b.sort == "rated" {
        list.sort_by(|a, b| score(&b["imdbRating"]).total_cmp(&score(&a["imdbRating"])));
    }
    list.truncate(LIMIT);
    Ok(list)
}

async fn one(c: Client, m: Value, b: Arc<Browse>, today: NaiveDate) -> Option<Value> {
    let id = m["id"].as_str()?;
    let lookup = data(c.get(MOVIES).query(&[("query_term", id)]));
    let r = tokio::time::timeout(Duration::from_secs(4), lookup)
        .await
        .ok()?
        .ok()?;
    let movie = r["data"]["movies"]
        .as_array()?
        .iter()
        .find(|f| f["imdb_code"] == id)?;
    if !released(movie, today)
        || year(movie)?.abs_diff(year(&m)?) > 1
        || (b.sort != "rated" && !relevant(movie, &b.sort, today))
    {
        return None;
    }
    let mut card = movie_card(movie, &b)?;
    for field in ["runtime", "country", "genres", "released", "moviedb_id"] {
        card[field] = m[field].clone();
    }
    if score(&m["imdbRating"]) > 0.0 {
        card["rating"] = json!(format!("{:.1}", score(&m["imdbRating"])))
    }
    card["year"] = json!(year(&m)?.to_string());
    Some(card)
}
async fn chart(b: Arc<Browse>, c: &Client, today: NaiveDate) -> Checked<Value> {
    let genre = GENRES.iter().find(|(key, _)| *key == b.genre).map(|v| v.1);
    let skip = u64::from(b.page - 1) * 50;
    let route = if b.sort == "fresh" && genre.is_none() {
        format!("year/genre={}&skip={skip}", today.year())
    } else if let Some(g) = genre {
        format!("top/genre={g}&skip={skip}")
    } else {
        format!("top/skip={skip}")
    };
    let source = data(c.get(format!("{META}/catalog/movie/{route}.json"))).await?;
    let more = source["metas"].as_array().is_some_and(|a| a.len() >= 50);
    let list = select(&source, &b, today)?;
    ensure!(!list.is_empty());
    // Bound both concurrent and total requests across household users.
    static LANES: Semaphore = Semaphore::const_new(4);
    let mut work = JoinSet::new();
    for (idx, m) in list.into_iter().enumerate() {
        let c = c.clone();
        let b = b.clone();
        work.spawn(async move {
            let _slot = LANES.acquire().await.ok()?;
            one(c, m, b, today).await.map(|row| (idx, row))
        });
    }
    let mut out = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(10), async {
        while let Some(result) = work.join_next().await {
            if let Ok(Some(pair)) = result {
                out.push(pair)
            }
        }
    })
    .await;
    out.sort_by_key(|r| r.0);
    ensure!(!out.is_empty());
    let items: Vec<_> = out.into_iter().map(|v| v.1).collect();
    Ok(json!({"items":items,"more":more,"total":null,"origin":"cinemeta","year":today.year()}))
}
struct Cached {
    key: String,
    value: Value,
    created: Instant,
}
static CACHE: LazyLock<Mutex<VecDeque<Cached>>> = LazyLock::new(Mutex::default);
static LOCKS: LazyLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = LazyLock::new(Mutex::default);

pub(super) async fn feed(b: Browse, c: &Client) -> Checked<Value> {
    let today = now();
    let key = format!("{}:{}", today, serde_json::to_string(&b)?);
    let gate = {
        let mut gates = LOCKS.lock().await;
        gates.retain(|_, v| Arc::strong_count(v) > 1);
        gates.entry(key.clone()).or_default().clone()
    };
    let _guard = gate.lock().await;
    if let Some(hit) = CACHE
        .lock()
        .await
        .iter()
        .find(|r| r.key == key && r.created.elapsed() < Duration::from_secs(900))
    {
        return Ok(hit.value.clone());
    }
    let b = Arc::new(b);
    let result = tokio::time::timeout(Duration::from_secs(14), chart(b.clone(), c, today)).await;
    if let Ok(Ok(value)) = result {
        let mut cache = CACHE.lock().await;
        cache.retain(|r| r.key != key);
        while cache.len() >= 32 {
            cache.pop_front();
        }
        cache.push_back(Cached {
            key,
            created: Instant::now(),
            value: value.clone(),
        });
        return Ok(value);
    }
    if let Some(cached) = CACHE
        .lock()
        .await
        .iter()
        .find(|r| r.key == key && r.created.elapsed() < Duration::from_secs(21600))
    {
        let mut value = cached.value.clone();
        value["stale"] = json!(true);
        return Ok(value);
    }
    // Never substitute the historical chart for a recent one.
    let fallback = if b.sort == "rated" { "rating" } else { "year" };
    let mut value =
        tokio::time::timeout(Duration::from_secs(5), all_movies(c, &b, fallback)).await??;
    if let Some(items) = value["items"].as_array_mut() {
        items.retain(|i| relevant(i, &b.sort, today));
    }
    value["origin"] = json!("fallback");
    value["total"] = Value::Null;
    value["year"] = json!(today.year());
    Ok(value)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn current_chart_excludes_historical_future_and_duplicate_ids() {
        let d = NaiveDate::from_ymd_opt(2026, 6, 1).unwrap();
        let b: Browse =
            serde_json::from_value(json!({"kind":"movie","sort":"hot","page":1})).unwrap();
        let row = |id: &str, year: i32, day: &str| json!({"id":id,"year":year,"type":"movie","released":day});
        let v = json!({"metas":[row("tt1111111",2018,""),row("tt2222222",2026,"2026-06-02"),row("tt3333333",2025,""),row("tt3333333",2025,""),row("tt4444444",2027,""),row("tt5555555",2026,"2026-06-01")]});
        let out = select(&v, &b, d).unwrap();
        assert_eq!(out.len(), 2);
        assert_eq!(out[0]["id"], "tt3333333");
        assert!(!relevant(&out[0], "fresh", d));
        assert!(relevant(&out[1], "fresh", d));
        assert!(relevant(&json!({"year":"2020","rating":"8.3"}), "rated", d));
        assert!(!relevant(&json!({"year":"2026","rating":"--"}), "rated", d));
    }
}
