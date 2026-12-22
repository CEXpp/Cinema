//! Resolve Chinese display text separately. It never changes the release ID,
// local filename, order or selected version.
use super::*;
use std::collections::VecDeque;
use tokio::{sync::Semaphore, task::JoinSet};

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(in crate::downloads::catalog) struct Names {
    kind: String,
    ids: Vec<String>,
}
fn allowed_ids(ids: &[String]) -> bool {
    (1..=32).contains(&ids.len()) && ids.iter().all(|v| imdb(v))
}
fn han(v: &str) -> bool {
    v.chars().any(|c| ('\u{3400}'..='\u{9fff}').contains(&c))
}
fn translated(rows: &Value, id: &str) -> Option<Value> {
    let rows = rows.as_array()?;
    let m = rows
        .iter()
        .find(|r| r["ProviderIds"]["Imdb"] == id)
        .or_else(|| {
            let [only] = rows.as_slice() else { return None };
            (only["ProviderIds"]["Imdb"].is_null() && number(&only["ProviderIds"]["Tmdb"])? > 0)
                .then_some(only)
        })?;
    if m["SearchProviderName"] != "TheMovieDb" {
        return None;
    }
    let name = label(&m["Name"]);
    let description = m["Overview"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(650)
        .collect::<String>();
    if !han(&name) && !han(&description) {
        return None;
    }
    Some(
        json!({"name":han(&name).then_some(name),"overview":han(&description).then_some(description),
        "tmdb":number(&m["ProviderIds"]["Tmdb"]),"year":number(&m["ProductionYear"]),"source":"TMDB"}),
    )
}

type Labels = VecDeque<(String, Instant, Value)>;
static CACHE: LazyLock<Mutex<Labels>> = LazyLock::new(Mutex::default);
static LANES: Semaphore = Semaphore::const_new(3);
async fn from_jellyfin(s: App, u: User, kind: &'static str, id: String) -> (String, Option<Value>) {
    let Ok(_permit) = LANES.acquire().await else {
        return (id, None);
    };
    let req=s.request(&u,Method::POST,&format!("/Items/RemoteSearch/{kind}")).json(&json!({
        "SearchInfo":{"ProviderIds":{"Imdb":id},"MetadataLanguage":"zh-CN","MetadataCountryCode":"CN"},
        "SearchProviderName":"TheMovieDb","IncludeDisabledProviders":false
    }));
    let text = match tokio::time::timeout(Duration::from_secs(3), read(req)).await {
        Ok(Ok(data)) => translated(&data, &id),
        _ => None,
    };
    (id, text)
}
pub(in crate::downloads::catalog) async fn endpoint(
    State(s): State<App>,
    h: HeaderMap,
    Json(n): Json<Names>,
) -> Api {
    let (u, _) = requester(&s, &h).await?;
    let kind = match n.kind.as_str() {
        "movie" => "Movie",
        "series" => "Series",
        _ => return Err(INVALID),
    };
    if !allowed_ids(&n.ids) {
        return Err(INVALID);
    }
    let mut out = json!({});
    let mut waiting = HashSet::new();
    let mut work = JoinSet::new();
    {
        let cache = CACHE.lock().await;
        for id in n.ids {
            let key = format!("{kind}/{id}");
            if let Some((_, _, v)) = cache
                .iter()
                .rev()
                .find(|e| e.0 == key && e.1.elapsed() < Duration::from_secs(21600))
            {
                out[&id] = v.clone();
            } else if waiting.insert(id.clone()) {
                work.spawn(from_jellyfin(s.clone(), u.clone(), kind, id));
            }
        }
    }
    if waiting.is_empty() {
        return Ok(Json(out));
    }
    let _ = tokio::time::timeout(Duration::from_secs(7), async {
        while let Some(result) = work.join_next().await {
            if let Ok((id, Some(text))) = result {
                out[&id] = text;
            }
        }
    })
    .await;
    work.abort_all();
    let mut missing: Vec<_> = waiting
        .iter()
        .filter(|id| out[*id]["name"].is_null())
        .cloned()
        .collect();
    missing.sort();
    if !missing.is_empty() {
        let body = serde_json::to_string(&missing).map_err(|_| INVALID)?;
        if let Ok(Ok(Json(fallback))) = tokio::time::timeout(
            Duration::from_secs(4),
            exchange(&s, format!("ia-labels:{body}"), UPSTREAM),
        )
        .await
        {
            for id in missing {
                if let Some(name) = fallback[&id].as_str().filter(|n| han(n)) {
                    if out[&id].is_null() {
                        out[&id] = json!({"source":"Wikidata"})
                    }
                    out[&id]["name"] = json!(name);
                }
            }
        }
    }
    let mut cache = CACHE.lock().await;
    for id in waiting {
        if !out[&id].is_null() {
            while cache.len() >= 512 {
                cache.pop_front();
            }
            cache.push_back((format!("{kind}/{id}"), Instant::now(), out[&id].clone()));
        }
    }
    Ok(Json(out))
}

pub(in crate::downloads::catalog) async fn wikidata(raw: &str) -> Checked<Value> {
    let ids: Vec<String> = serde_json::from_str(raw)?;
    ensure!(allowed_ids(&ids));
    let keys = ids
        .iter()
        .map(|s| format!("\"{s}\""))
        .collect::<Vec<_>>()
        .join(" ");
    let query = format!(
        r#"SELECT ?i ?mLabel WHERE {{ VALUES ?i {{ {keys} }}
     ?m wdt:P345 ?i . SERVICE wikibase:label {{ bd:serviceParam wikibase:language "zh-cn,zh-hans,zh" }} }}"#
    );
    let v = data(
        http()?
            .get("https://query.wikidata.org/sparql")
            .header(
                header::USER_AGENT,
                "Cinema/1.1 (personal media library; IMDb label lookup)",
            )
            .query(&[("format", "json"), ("query", query.as_str())]),
    )
    .await?;
    let mut out = json!({});
    for r in v["results"]["bindings"].as_array().context("bindings")? {
        if let Some(id) = r["i"]["value"].as_str().filter(|v| imdb(v)) {
            let name = label(&r["mLabel"]["value"]);
            if han(&name) {
                out[id] = json!(name);
            }
        }
    }
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn locale_is_not_an_identity() {
        assert!(!allowed_ids(&["tt1234567\" }".into()]));
        assert!(!allowed_ids(&vec!["tt1234567".into(); 33]));
        let mut v =
            json!({"Name":"示例","ProviderIds":{"Tmdb":"55"},"SearchProviderName":"TheMovieDb"});
        assert_eq!(
            translated(&json!([v]), "tt1234567").unwrap()["name"],
            "示例"
        );
        assert!(translated(&json!([v, v]), "tt1234567").is_none());
        v["ProviderIds"]["Imdb"] = json!("tt5555555");
        assert!(translated(&json!([v]), "tt1234567").is_none());
    }
}
