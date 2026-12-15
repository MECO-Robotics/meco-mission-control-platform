use super::*;
use axum::body::{Body, to_bytes};
use tower::ServiceExt;

fn auth(path: &Path) -> Arc<Auth> {
    let mut config = Config::base();
    config.dev_bypass = true;
    let store = Arc::new(Store::open(&path.join("workspace.sqlite"), None).unwrap());
    Auth::new(
        config,
        Connection::open(path.join("auth.sqlite")).unwrap(),
        store,
    )
    .unwrap()
}

async fn call(
    app: &Router,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
    body: Value,
) -> (StatusCode, String, Value) {
    let mut request = Request::builder().method(method).uri(path);
    for &(name, value) in headers {
        request = request.header(name, value)
    }
    let request = if body.is_null() {
        request.body(Body::empty())
    } else {
        request
            .header("Content-Type", "application/json")
            .body(Body::from(body.to_string()))
    }
    .unwrap();
    let response = app.clone().oneshot(request).await.unwrap();
    let status = response.status();
    let cookie = response
        .headers()
        .get(header::SET_COOKIE)
        .map(|v| v.to_str().unwrap().to_string())
        .unwrap_or_default();
    let result =
        serde_json::from_slice(&to_bytes(response.into_body(), 65536).await.unwrap()).unwrap();
    (status, cookie, result)
}

#[tokio::test]
async fn browser_session_survives_restart_and_requires_matching_origin_and_csrf() {
    let temp = tempfile::tempdir().unwrap();
    let app = routes(auth(temp.path()));
    let origin = ("origin", "http://127.0.0.1:5173");
    let (status, cookie, session) = call(
        &app,
        "POST",
        "/api/auth/web/dev-bypass",
        &[origin],
        json!({"role":"mentor"}),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        cookie.contains("HttpOnly")
            && cookie.contains("Path=/api")
            && cookie.contains("SameSite=Lax")
    );
    let cookie = ("cookie", cookie.split(';').next().unwrap());
    let csrf = ("x-csrf-token", session["csrfToken"].as_str().unwrap());
    drop(app);
    let app = routes(auth(temp.path()));
    let session_path = "/api/auth/web/session";
    assert_eq!(
        call(&app, "GET", session_path, &[cookie], Value::Null)
            .await
            .2,
        session
    );
    assert_eq!(
        call(
            &app,
            "GET",
            session_path,
            &[cookie, ("authorization", "Bearer invalid")],
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let prefs = "/api/users/me/preferences";
    for headers in [
        vec![cookie, origin],
        vec![cookie, csrf, ("origin", "https://untrusted.test")],
    ] {
        assert_eq!(
            call(&app, "PATCH", prefs, &headers, json!({"themeMode":"dark"}))
                .await
                .0,
            StatusCode::FORBIDDEN
        );
    }
    let verified = [cookie, csrf, origin];
    assert_eq!(
        call(&app, "PATCH", prefs, &verified, json!({"themeMode":"dark"}))
            .await
            .2["themeMode"],
        "dark"
    );
    assert_eq!(
        call(&app, "POST", "/api/auth/web/logout", &verified, Value::Null)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        call(&app, "GET", session_path, &[cookie], Value::Null)
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
}

async fn issue_mobile(state: &Arc<Auth>, device: &str) -> Value {
    sessions::issue_mobile(
        state.clone(),
        sessions::Login::New(
            Identity::email("test@mecorobotics.org".into(), "mecorobotics.org"),
            sessions::Device {
                id: device.into(),
                name: None,
            },
        ),
    )
    .await
    .unwrap()
    .0
}

#[tokio::test]
async fn mobile_activity_coalesces_writes_without_extending_access() {
    let temp = tempfile::tempdir().unwrap();
    let state = auth(temp.path());
    let login = issue_mobile(&state, "phone").await;
    let token = login["token"].as_str().unwrap();
    let db = state.db.lock().unwrap();
    let resolve = || sessions::resolve(&state, &db, token, true);
    let set_age = |seconds: i64| {
        db.execute("UPDATE sessions SET last_used=?1", [now() - seconds])
            .unwrap();
        db.total_changes()
    };

    let before = set_age(5);
    resolve().unwrap();
    assert_eq!(db.total_changes(), before);

    let before = set_age(60);
    resolve().unwrap();
    resolve().unwrap();
    assert_eq!(db.total_changes(), before + 1);

    db.execute("UPDATE sessions SET access_until=?1", [now()])
        .unwrap();
    let before = set_age(60);
    assert!(matches!(resolve(), Err(Error::Unauthorized)));
    assert_eq!(db.total_changes(), before);
}

#[tokio::test]
async fn rotated_refresh_replay_revokes_only_the_reused_device() {
    let temp = tempfile::tempdir().unwrap();
    let state = auth(temp.path());
    let app = routes(state.clone());
    let one = issue_mobile(&state, "one").await;
    let two = issue_mobile(&state, "two").await;
    let refresh = json!({"refreshToken":one["refreshToken"]});
    let route = "/api/auth/mobile/refresh";
    let (status, _, next) = call(&app, "POST", route, &[], refresh.clone()).await;
    assert_eq!(status, StatusCode::OK);
    let headers = |v: &Value| format!("Bearer {}", v["token"].as_str().unwrap());
    let sessions = "/api/auth/mobile/sessions";
    assert_eq!(
        call(
            &app,
            "GET",
            sessions,
            &[("authorization", &headers(&one))],
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        call(
            &app,
            "GET",
            sessions,
            &[("authorization", &headers(&next))],
            Value::Null
        )
        .await
        .2["sessions"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let (status, _, body) = call(&app, "POST", route, &[], refresh).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    assert_eq!(body["code"], "mobile_refresh_reuse");
    assert_eq!(
        call(
            &app,
            "GET",
            sessions,
            &[("authorization", &headers(&next))],
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
    let records = call(
        &app,
        "GET",
        sessions,
        &[("authorization", &headers(&two))],
        Value::Null,
    )
    .await
    .2;
    assert_eq!(records["sessions"].as_array().unwrap().len(), 1);
    assert_eq!(records["sessions"][0]["current"], true);
    assert_eq!(
        call(
            &app,
            "POST",
            "/api/auth/mobile/logout-all",
            &[("authorization", &headers(&two))],
            Value::Null
        )
        .await
        .0,
        StatusCode::OK
    );
    assert_eq!(
        call(
            &app,
            "GET",
            sessions,
            &[("authorization", &headers(&two))],
            Value::Null
        )
        .await
        .0,
        StatusCode::UNAUTHORIZED
    );
}

#[test]
fn bootstrap_admin_yields_to_current_roster_and_clears_stale_roles() {
    let dir = tempfile::tempdir().unwrap();
    let mut auth = auth(dir.path());
    let email = "owner@mecorobotics.org";
    Arc::get_mut(&mut auth).unwrap().config.bootstrap_admin = Some(email.into());
    let resolve = |user| auth.current(&auth.db.lock().unwrap(), user).unwrap();
    let roster = |members: Vec<Value>| {
        auth.store
            .mutate(|d| {
                *crate::store::rows(d, "members") = members.into();
                Ok(Value::Null)
            })
            .unwrap();
    };
    roster(vec![]);
    let user = resolve(Identity::email(email.into(), &auth.config.domain));
    assert!(user.is_admin());
    assert_eq!(user.member_id, None);
    let admin = json!({"seasonId":"default-season","id":"admin","email":"leader@mecorobotics.org","name":"Leader","role":"admin"});
    roster(vec![admin.clone()]);
    let user = resolve(user);
    assert!(!user.is_mentor());
    roster(vec![
        json!({"seasonId":"default-season","id":"other","name":"Owner","email":email,"role":"lead"}),
    ]);
    let user = resolve(user);
    assert_eq!(user.role, "lead");
    assert_eq!(user.member_id.as_deref(), Some("other"));
    roster(vec![admin]);
    let user = resolve(user);
    assert_eq!(user.role, "student");
    assert_eq!(user.member_id, None);
    assert!(auth.verify_member_access("owner@other.example").is_err());
}
