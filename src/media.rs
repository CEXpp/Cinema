use super::*;
use axum::extract::Query;

#[derive(Deserialize, Default)]
#[serde(default)]
pub struct Filter {
    kind: String,
    q: String,
    parent: String,
    start: u32,
    sort: String,
    genre: String,
    studio: String,
    limit: Option<u32>,
    year: String,
    watched: String,
}

fn card(v: &Value) -> Value {
    let cast: Vec<_> = v["People"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|x| x["Type"] == "Actor")
        .filter_map(|x| x["Name"].as_str())
        .take(8)
        .collect();
    let m = &v["MediaSources"][0];
    let video = m["MediaStreams"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|x| x["Type"] == "Video");
    json!({"cast":cast,"size":m["Size"],"height":video.map(|t|&t["Height"]),"codec":video.map(|t|&t["Codec"]),"created":v["DateCreated"],"lastPlayed":v["UserData"]["LastPlayedDate"],"tags":v["Tags"],"id":v["Id"],"title":v["Name"],"original":v["OriginalTitle"],"year":v["ProductionYear"],"rating":v["CommunityRating"],
 "type":v["Type"],"series":v["SeriesName"],"season":v["ParentIndexNumber"],"episode":v["IndexNumber"],
 "poster":v["ImageTags"]["Primary"].is_string(),"backdrop":v["BackdropImageTags"][0].is_string(),
 "overview":v["Overview"],"genres":v["Genres"],"duration":v["RunTimeTicks"].as_u64().unwrap_or(0)/10_000_000,
 "position":v["UserData"]["PlaybackPositionTicks"].as_u64().unwrap_or(0)/10_000_000,"favorite":v["UserData"]["IsFavorite"]==true,
 "played":v["UserData"]["Played"]==true})
}
pub async fn items(State(s): State<App>, h: HeaderMap, Query(f): Query<Filter>) -> Api {
    let u = s.user(&h).await?;
    if f.q.len() > 240 || f.genre.len() > 100 || f.genre.contains(['|', ',']) {
        return Err(INVALID);
    }
    let limit = f.limit.unwrap_or(if f.kind == "next" { 12 } else { 48 });
    if !(1..=48).contains(&limit) {
        return Err(INVALID);
    }
    let limit = limit.to_string();
    let path = match f.kind.as_str() {
        "resume" => "/UserItems/Resume",
        "next" => "/Shows/NextUp",
        _ => "/Items",
    };
    let mut q = s
        .request(&u, Method::GET, path)
        .query(&[("UserId", &u.id), ("StartIndex", &f.start.to_string())])
        .query(&[
            (
                "Fields",
                "Overview,Genres,OriginalTitle,People,DateCreated,MediaSources,Tags",
            ),
            ("Limit", limit.as_str()),
            ("EnableUserData", "true"),
        ]);
    if !f.q.is_empty() {
        q = q.query(&[("SearchTerm", f.q.as_str())])
    }
    if !matches!(f.kind.as_str(), "resume" | "next") {
        let types = match f.kind.as_str() {
            "movies" => "Movie",
            "series" => "Series",
            "episodes" => "Episode",
            "favorites" => "Movie,Series,Episode",
            "history" => "Movie,Episode",
            "" | "home" => "Movie,Series",
            _ => return Err(INVALID),
        };
        q = q.query(&[("Recursive", "true"), ("IncludeItemTypes", types)]);
        if f.kind == "favorites" {
            q = q.query(&[("IsFavorite", "true")])
        }
        if !f.studio.is_empty() {
            q = q.query(&[("StudioIds", key(&f.studio)?)]);
        }
        if !f.genre.is_empty() {
            q = q.query(&[("Genres", &f.genre)]);
        }
        if !f.year.is_empty() {
            if !(1880..=2200).contains(&f.year.parse::<u16>().map_err(|_| INVALID)?) {
                return Err(INVALID);
            }
            q = q.query(&[("Years", &f.year)]);
        }
        if f.kind == "history" {
            q = q.query(&[("Filters", "IsPlayed")])
        } else if !f.watched.is_empty() {
            q = q.query(&[(
                "IsPlayed",
                match f.watched.as_str() {
                    "yes" => "true",
                    "no" => "false",
                    _ => return Err(INVALID),
                },
            )])
        }
        if f.kind == "episodes" {
            q = q.query(&[
                ("ParentId", key(&f.parent)?),
                ("SortBy", "ParentIndexNumber,IndexNumber"),
                ("SortOrder", "Ascending"),
            ])
        } else {
            let by = if f.kind == "history" {
                "DatePlayed"
            } else {
                match f.sort.as_str() {
                    "" | "recent" => "DateCreated",
                    "year" => "ProductionYear",
                    "rating" => "CommunityRating",
                    "title" => "SortName",
                    "duration" => "Runtime",
                    "popular" => "PlayCount",
                    _ => return Err(INVALID),
                }
            };
            q = q.query(&[
                ("SortBy", by),
                (
                    "SortOrder",
                    if by == "SortName" {
                        "Ascending"
                    } else {
                        "Descending"
                    },
                ),
            ])
        }
    }
    let data = read(q).await?;
    let list: Vec<_> = data["Items"]
        .as_array()
        .ok_or(UPSTREAM)?
        .iter()
        .filter(|v| matches!(v["Type"].as_str(), Some("Episode" | "Series" | "Movie")))
        .filter(|v| {
            f.kind != "next"
                || (v["Type"] == "Episode"
                    && v["PlayAccess"] != "None"
                    && v["UserData"]["Played"] != true)
        })
        .map(card)
        .collect();
    Ok(Json(json!({"items":list,"total":data["TotalRecordCount"]})))
}
pub(crate) async fn item(s: &Server, u: &User, i: &str) -> Result<Value> {
    let v = read(
        s.request(u, Method::GET, &format!("/Items/{}", key(i)?))
            .query(&[("UserId", &u.id)]),
    )
    .await?;
    if v["Id"] != i
        || v["PlayAccess"] == "None"
        || !matches!(v["Type"].as_str(), Some("Episode" | "Series" | "Movie"))
    {
        return Err(DENIED);
    }
    Ok(v)
}
pub async fn art(
    State(s): State<App>,
    h: HeaderMap,
    Path((i, kind)): Path<(String, String)>,
) -> Result<Response> {
    let u = s.user(&h).await?;
    let width = match kind.as_str() {
        "Primary" => "480",
        "Backdrop" => "1920",
        _ => return Err(INVALID),
    };
    item(&s, &u, &i).await?;
    let res = checked(
        s.request(&u, Method::GET, &format!("/Items/{i}/Images/{kind}"))
            .query(&[("maxWidth", width), ("quality", "88")]),
    )
    .await?;
    if !res.headers().get(header::CONTENT_TYPE).is_some_and(|v| {
        matches!(
            v.to_str().unwrap_or(""),
            "image/webp" | "image/jpeg" | "image/png" | "image/avif"
        )
    }) {
        return Err(UPSTREAM);
    }
    Ok(pipe(res))
}
pub async fn favorite(
    State(s): State<App>,
    h: HeaderMap,
    Path(i): Path<String>,
    Json(body): Json<bool>,
) -> Api {
    let u = s.user(&h).await?;
    item(&s, &u, &i).await?;
    checked(s.request(
        &u,
        if body { Method::POST } else { Method::DELETE },
        &format!("/UserFavoriteItems/{i}"),
    ))
    .await?;
    Ok(Json(json!(body)))
}
fn direct(v: &Value) -> bool {
    v["Protocol"] == "File"
        && v["IsRemote"] != true
        && v["IsInfiniteStream"] != true
        && v["RequiresOpening"] != true
        && v["SupportsDirectPlay"] != false
        && !matches!(v["VideoType"].as_str(), Some("BluRay" | "Dvd" | "Iso"))
        && v["Id"].as_str().is_some_and(|k| key(k).is_ok())
}
fn sources(v: &Value) -> impl Iterator<Item = &Value> {
    v["MediaSources"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| direct(m))
}
fn tracks(m: &Value) -> impl Iterator<Item = &Value> {
    m["MediaStreams"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|t| {
            t["Type"] == "Subtitle"
                && t["IsExternal"] == true
                && matches!(
                    t["Codec"].as_str(),
                    Some("srt" | "subrip" | "vtt" | "webvtt" | "ass" | "ssa")
                )
        })
}
pub async fn start(State(s): State<App>, h: HeaderMap, Path(i): Path<String>) -> Api {
    let u = s.user(&h).await?;
    let info = item(&s, &u, &i).await?;
    if info["Type"] == "Series" {
        return Err(INVALID);
    }
    let v=read(s.request(&u,Method::POST,&format!("/Items/{i}/PlaybackInfo")).json(&json!({"UserId":u.id,"EnableDirectPlay":true,"EnableDirectStream":false,"EnableTranscoding":false,"AutoOpenLiveStream":false}))).await?;
    let list: Vec<_> = sources(&v).map(|m| {
        let sub: Vec<_> = tracks(m).map(|t| json!({"index":t["Index"],"title":t["DisplayTitle"]})).collect();
        let streams = m["MediaStreams"].as_array().into_iter().flatten();
        let video = streams.clone().find(|t| t["Type"] == "Video");
        // Embedded audio only. Do not expose Jellyfin paths or URLs to the player.
        let audio: Vec<_> = streams.filter(|t| t["Type"] == "Audio" && t["IsExternal"] != true)
            .map(|t| json!({"codec":t["Codec"], "channels":t["Channels"], "label":t["DisplayTitle"],
                "language":t["Language"], "default":t["IsDefault"] == true})).collect();
        json!({"id":m["Id"],"container":m["Container"],"name":m["Name"],"size":m["Size"],
            "codec":video.map(|t|&t["Codec"]),"height":video.map(|t|&t["Height"]),"subs":sub,"audio":audio})
    }).collect();
    if list.is_empty() {
        return Err(Fault(
            StatusCode::UNPROCESSABLE_ENTITY,
            "没有可直放的本地版本，已禁止服务端转码",
        ));
    }
    Ok(Json(
        json!({"sid":v["PlaySessionId"].as_str().ok_or(UPSTREAM)?,"sources":list,"item":card(&info)}),
    ))
}
fn pipe(r: reqwest::Response) -> Response {
    let mut out = Response::builder().status(r.status());
    for name in [
        header::CONTENT_TYPE,
        header::CONTENT_LENGTH,
        header::CONTENT_RANGE,
        header::ACCEPT_RANGES,
        header::ETAG,
        header::LAST_MODIFIED,
    ] {
        if let Some(v) = r.headers().get(&name) {
            out = out.header(name, v)
        }
    }
    out.body(Body::from_stream(r.bytes_stream())).unwrap()
}
pub async fn stream(
    State(s): State<App>,
    method: Method,
    h: HeaderMap,
    Path((i, src)): Path<(String, String)>,
) -> Result<Response> {
    let u = s.user(&h).await?;
    let info = item(&s, &u, &i).await?;
    let source = sources(&info).find(|m| m["Id"] == src).ok_or(DENIED)?;
    if source["VideoType"] != "VideoFile"
        && source["VideoType"] != "File"
        && !source["VideoType"].is_null()
    {
        return Err(DENIED);
    }
    let mut request = s
        .request(&u, method, &format!("/Videos/{i}/stream"))
        .query(&[("static", "true"), ("mediaSourceId", key(&src)?)]);
    for k in [header::RANGE, header::IF_RANGE] {
        if let Some(v) = h.get(&k) {
            request = request.header(k, v)
        }
    }
    let res = request.send().await?;
    match res.status().as_u16() {
        200 | 206 | 416 => Ok(pipe(res)),
        401 => Err(LOGIN),
        403 => Err(DENIED),
        _ => Err(UPSTREAM),
    }
}
pub async fn subtitle(
    State(s): State<App>,
    h: HeaderMap,
    Path((i, src, index)): Path<(String, String, u32)>,
) -> Result<Response> {
    let u = s.user(&h).await?;
    let info = item(&s, &u, &i).await?;
    let m = sources(&info).find(|m| m["Id"] == src).ok_or(DENIED)?;
    let t = tracks(m).find(|t| t["Index"] == index).ok_or(DENIED)?;
    let path = std::path::Path::new(t["Path"].as_str().ok_or(DENIED)?);
    let root = s.media.join("library");
    if !path.starts_with(&root)
        || path.parent() != std::path::Path::new(m["Path"].as_str().ok_or(DENIED)?).parent()
        || !matches!(
            path.extension()
                .and_then(|v| v.to_str())
                .map(str::to_ascii_lowercase)
                .as_deref(),
            Some("srt" | "vtt" | "ass" | "ssa")
        )
    {
        return Err(DENIED);
    }
    let real = tokio::fs::canonicalize(path).await.map_err(|_| DENIED)?;
    use std::os::unix::fs::MetadataExt;
    use tokio::io::AsyncReadExt;
    if real != path {
        return Err(DENIED);
    }
    let file = tokio::fs::OpenOptions::new()
        .read(true)
        .custom_flags((rustix::fs::OFlags::NOFOLLOW | rustix::fs::OFlags::NONBLOCK).bits() as i32)
        .open(real)
        .await
        .map_err(|_| DENIED)?;
    let meta = file.metadata().await.map_err(|_| DENIED)?;
    if !meta.is_file() || meta.nlink() != 1 || meta.len() > 4_000_000 {
        return Err(DENIED);
    }
    let mut bytes = Vec::new();
    file.take(4_000_001)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| DENIED)?;
    if bytes.len() > 4_000_000 {
        return Err(DENIED);
    }
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], bytes).into_response())
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Event {
    event: String,
    sid: String,
    source: String,
    position: f64,
    paused: bool,
}
pub async fn report(
    State(s): State<App>,
    h: HeaderMap,
    Path(i): Path<String>,
    Json(e): Json<Event>,
) -> Result<StatusCode> {
    let u = s.user(&h).await?;
    let path = match e.event.as_str() {
        "start" => "/Sessions/Playing",
        "progress" => "/Sessions/Playing/Progress",
        "stop" => "/Sessions/Playing/Stopped",
        _ => return Err(INVALID),
    };
    if e.sid.len() > 128 || e.sid.is_empty() || !(0.0..=1e9).contains(&e.position) {
        return Err(INVALID);
    }
    let info = item(&s, &u, &i).await?;
    if !sources(&info).any(|m| m["Id"] == e.source) {
        return Err(DENIED);
    }
    checked(s.request(&u,Method::POST,path).json(&json!({"ItemId":key(&i)?,"MediaSourceId":key(&e.source)?,"PlaySessionId":e.sid,"PositionTicks":(e.position*10_000_000.) as u64,"PlayMethod":"DirectPlay","IsPaused":e.paused,"CanSeek":true}))).await?;
    let mut playing = s.playing.lock().await;
    let session = (u.device, e.sid);
    playing.retain(|_, last| last.elapsed() < Duration::from_secs(120));
    if e.event == "stop" {
        playing.remove(&session);
    } else {
        playing.insert(session, Instant::now());
    }
    Ok(StatusCode::NO_CONTENT)
}

pub async fn studios(State(s): State<App>, h: HeaderMap) -> Api {
    let u = s.user(&h).await?;
    let data = read(s.request(&u, Method::GET, "/Studios").query(&[
        ("UserId", u.id.as_str()),
        ("IncludeItemTypes", "Movie,Series"),
        ("Limit", "40"),
    ]))
    .await?;
    let list: Vec<_> = data["Items"]
        .as_array()
        .ok_or(UPSTREAM)?
        .iter()
        .filter_map(|v| {
            let id = key(v["Id"].as_str()?).ok()?;
            let name = v["Name"].as_str()?.trim();
            (!name.is_empty()).then(|| json!({"id":id,"name":name}))
        })
        .collect();
    Ok(Json(json!(list)))
}

pub async fn genres(State(s): State<App>, h: HeaderMap) -> Api {
    let u = s.user(&h).await?;
    let data = read(s.request(&u, Method::GET, "/Genres").query(&[
        ("UserId", u.id.as_str()),
        ("Recursive", "true"),
        ("IncludeItemTypes", "Movie,Series"),
        ("Limit", "200"),
    ]))
    .await?;
    let names: Vec<_> = data["Items"]
        .as_array()
        .ok_or(UPSTREAM)?
        .iter()
        .filter_map(|x| x["Name"].as_str())
        .collect();
    Ok(Json(json!(names)))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_files_only() {
        let mut v = json!({"Id":id(),"Protocol":"File","VideoType":"VideoFile"});
        assert!(direct(&v));
        for (k, bad) in [
            ("Protocol", json!("Http")),
            ("VideoType", json!("Dvd")),
            ("RequiresOpening", json!(true)),
            ("SupportsDirectPlay", json!(false)),
            ("Id", json!("../secret")),
        ] {
            let mut x = v.clone();
            x[k] = bad;
            assert!(!direct(&x));
        }
        v["IsRemote"] = json!(true);
        assert!(!direct(&v));
    }
    #[test]
    fn no_private_fields() {
        let c = card(
            &json!({"Path":"/private/file","UserData":{"PlaybackPositionTicks":145000000},"MediaSources":[{"Path":"secret"}]}),
        );
        assert_eq!(c["position"], 14);
        assert!(!c.to_string().contains("secret"));
        assert!(c.get("Path").is_none())
    }
}
