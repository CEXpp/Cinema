use super::*;

fn summary(user: &Value) -> Value {
    json!({"id":user["Id"],"name":user["Name"],"admin":user["Policy"]["IsAdministrator"]==true,
 "tv":user["Policy"]["EnableUserPreferenceAccess"]==false,"disabled":user["Policy"]["IsDisabled"]==true,"last":user["LastActivityDate"]})
}
fn family_policy(mut p: Value, television: bool) -> Result<Value> {
    if !p.is_object() || p["IsAdministrator"] == true {
        return Err(DENIED);
    }
    for key in [
        "IsAdministrator",
        "EnableRemoteControlOfOtherUsers",
        "EnableSharedDeviceControl",
        "EnableVideoPlaybackTranscoding",
        "EnableAudioPlaybackTranscoding",
        "EnablePlaybackRemuxing",
        "ForceRemoteSourceTranscoding",
        "EnableSyncTranscoding",
        "EnableContentDeletion",
        "EnableContentDownloading",
        "EnablePublicSharing",
        "EnableMediaConversion",
        "EnableCollectionManagement",
        "EnableSubtitleManagement",
        "EnableLyricManagement",
        "EnableLiveTvManagement",
        "EnableLiveTvAccess",
    ] {
        p[key] = json!(false);
    }
    p["EnableContentDeletionFromFolders"] = json!([]);
    p["IsHidden"] = json!(true);
    p["EnableMediaPlayback"] = json!(true);
    p["EnableUserPreferenceAccess"] = json!(!television);
    p["EnableRemoteAccess"] = json!(true);
    p["EnableAllFolders"] = json!(true);
    Ok(p)
}
async fn members(State(s): State<App>, h: HeaderMap) -> Api {
    let u = s.admin(&h).await?;
    let users = read(s.request(&u, Method::GET, "/Users")).await?;
    let mut members = Vec::new();
    for info in users.as_array().ok_or(UPSTREAM)? {
        let mut m = summary(info);
        m["request"] = json!(downloads::allowed(&s, info).await?);
        members.push(m)
    }
    Ok(Json(json!(members)))
}
#[derive(Deserialize)]
struct Member {
    name: String,
    password: String,
    tv: bool,
}
fn valid_password(p: &str) -> bool {
    p.chars().count() >= 12 && p.len() <= 256 && !p.trim().is_empty()
}
async fn create(State(s): State<App>, h: HeaderMap, Json(m): Json<Member>) -> Api {
    let u = s.admin(&h).await?;
    let name = m.name.trim();
    if name.is_empty()
        || name.len() > 96
        || !name
            .chars()
            .all(|x| x.is_alphanumeric() || "-_ ".contains(x))
        || !valid_password(&m.password)
    {
        return Err(INVALID);
    }
    let initial = id() + &id();
    let mut user = read(
        s.request(&u, Method::POST, "/Users/New")
            .json(&json!({"Name":name,"Password":initial})),
    )
    .await
    .map_err(|_| Fault(StatusCode::CONFLICT, "创建失败，请检查账号名是否已被使用"))?;
    let uid = key(user["Id"].as_str().ok_or(UPSTREAM)?)?.to_string();
    if uid == u.id || user["Name"] != name || user["Policy"]["IsAdministrator"] != false {
        return Err(DENIED);
    }
    let policy = family_policy(user["Policy"].take(), m.tv)?;
    checked(
        s.request(&u, Method::POST, &format!("/Users/{uid}/Policy"))
            .json(&policy),
    )
    .await?;
    let configured = read(s.request(&u, Method::GET, &format!("/Users/{uid}"))).await?;
    for name in [
        "IsAdministrator",
        "EnableVideoPlaybackTranscoding",
        "EnableAudioPlaybackTranscoding",
        "EnablePlaybackRemuxing",
        "EnableContentDeletion",
        "EnableContentDownloading",
    ] {
        if configured["Policy"][name] != false {
            return Err(DENIED);
        }
    }
    checked(
        s.request(&u, Method::POST, "/Users/Password")
            .query(&[("userId", uid)])
            .json(&json!({"CurrentPw":initial,"NewPw":m.password,"ResetPassword":false})),
    )
    .await?;
    Ok(Json(summary(&configured)))
}

#[derive(Deserialize)]
pub(super) struct Password {
    current: String,
    new: String,
}
pub(super) async fn password(
    State(s): State<App>,
    h: HeaderMap,
    Json(p): Json<Password>,
) -> Result<StatusCode> {
    let u = s.user(&h).await?;
    let info = s.verify(&u).await?;
    if info["Policy"]["EnableUserPreferenceAccess"] == false
        && info["Policy"]["IsAdministrator"] != true
    {
        return Err(DENIED);
    }
    if !valid_password(&p.new) || p.current.is_empty() || p.current == p.new {
        return Err(INVALID);
    }
    // Authenticate the supplied current password even when the user is an administrator.
    let device = id();
    let proof = read(
        s.client
            .post(format!("{}/Users/AuthenticateByName", s.base))
            .header(header::AUTHORIZATION, auth(&device, ""))
            .json(&json!({"Username":u.name,"Pw":p.current})),
    )
    .await
    .map_err(|_| Fault(StatusCode::BAD_REQUEST, "当前密码验证失败"))?;
    let token = proof["AccessToken"].as_str().ok_or(UPSTREAM)?.to_string();
    let check = User {
        token,
        device,
        ..u.clone()
    };
    let _ = checked(s.request(&check, Method::POST, "/Sessions/Logout")).await;
    if proof["User"]["Id"] != u.id {
        return Err(DENIED);
    }
    checked(
        s.request(&u, Method::POST, "/Users/Password")
            .query(&[("userId", &u.id)])
            .json(&json!({"CurrentPw":p.current,"NewPw":p.new,"ResetPassword":false})),
    )
    .await?;
    s.sessions
        .lock()
        .await
        .retain(|_, session| session.id != u.id);
    let _ = checked(s.request(&u, Method::POST, "/Sessions/Logout")).await;
    Ok(StatusCode::NO_CONTENT)
}
#[derive(Deserialize)]
struct Change {
    disabled: bool,
}
async fn access(
    State(s): State<App>,
    h: HeaderMap,
    Path(uid): Path<String>,
    Json(c): Json<Change>,
) -> Api {
    let u = s.admin(&h).await?;
    if key(&uid)? == u.id {
        return Err(DENIED);
    }
    let mut other = read(s.request(&u, Method::GET, &format!("/Users/{uid}"))).await?;
    if other["Id"] != uid || other["Policy"]["IsAdministrator"] != false {
        return Err(DENIED);
    }
    let policy = &mut other["Policy"];
    policy["IsDisabled"] = json!(c.disabled);
    if !c.disabled {
        policy["InvalidLoginAttemptCount"] = json!(0);
        for k in [
            "EnableAudioPlaybackTranscoding",
            "EnablePlaybackRemuxing",
            "EnableVideoPlaybackTranscoding",
            "EnableSyncTranscoding",
        ] {
            policy[k] = json!(false)
        }
    }
    checked(
        s.request(&u, Method::POST, &format!("/Users/{uid}/Policy"))
            .json(policy),
    )
    .await?;
    if c.disabled {
        downloads::revoke(&s, &uid).await?;
        s.sessions
            .lock()
            .await
            .retain(|_, session| session.id != uid)
    }
    Ok(Json(summary(&other)))
}
pub(super) async fn scan(State(s): State<App>, h: HeaderMap) -> Result<StatusCode> {
    let u = s.admin(&h).await?;
    checked(s.request(&u, Method::POST, "/Library/Refresh")).await?;
    Ok(StatusCode::NO_CONTENT)
}
pub fn routes() -> Router<App> {
    Router::new()
        .route("/api/family", get(members).post(create))
        .route("/api/family/{uid}", post(access))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn viewer_defaults() {
        let p=family_policy(json!({"EnableVideoPlaybackTranscoding":true,"EnableContentDeletion":true,"EnableContentDeletionFromFolders":["x"]}),true).unwrap();
        assert_eq!(p["EnableVideoPlaybackTranscoding"], false);
        assert_eq!(p["EnableUserPreferenceAccess"], false);
        assert_eq!(p["EnableContentDeletion"], false);
        assert_eq!(p["EnableContentDeletionFromFolders"], json!([]));
        assert!(family_policy(json!({"IsAdministrator":true}), false).is_err());
        assert!(!valid_password("            "));
    }
}
