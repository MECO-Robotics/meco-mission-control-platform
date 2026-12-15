use super::*;
use axum::{http::HeaderMap, response::Html};
use std::time::Duration;
use tokio::sync::Mutex;

static TOKEN_UPDATE: Mutex<()> = Mutex::const_new(());
const COOKIE: &str = "meco_onshape_state";

fn config(name: &str) -> Result<String> {
    setting(&format!("ONSHAPE_OAUTH_{name}"))
        .ok_or(ApiError::Conflict("Onshape OAuth is not configured."))
}

fn endpoint(value: &str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| ApiError::bad("Invalid Onshape URL."))?;
    let local = setting("NODE_ENV").as_deref() != Some("production")
        && matches!(url.host_str(), Some("localhost" | "127.0.0.1"));
    if !url.username().is_empty()
        || url.password().is_some()
        || !(url.scheme() == "https" || url.scheme() == "http" && local)
    {
        return Err(ApiError::bad("Onshape credentials require HTTPS."));
    }
    Ok(url)
}

pub(super) fn base() -> String {
    setting("ONSHAPE_BASE_URL")
        .unwrap_or_else(|| "https://cad.onshape.com".to_owned())
        .trim_end_matches('/')
        .to_owned()
}
fn scopes() -> Vec<String> {
    config("SCOPES")
        .unwrap_or_else(|_| "OAuth2Read".into())
        .split([',', ' '])
        .filter(|v| !v.is_empty())
        .map(String::from)
        .collect()
}

fn tokens(d: &Collections) -> Value {
    d["onshapeOAuth"]
        .iter()
        .find(|r| r["id"] == "credentials")
        .cloned()
        .unwrap_or_else(|| {
            json!({
                "access":config("ACCESS_TOKEN").or_else(|_|config("TOKEN")).ok(),
                "refresh":config("REFRESH_TOKEN").ok(),"expires":config("TOKEN_EXPIRES_AT").ok()
            })
        })
}

fn expired(token: &Value, skew: i64) -> bool {
    token["expires"].as_str().is_some_and(|date| {
        chrono::DateTime::parse_from_rfc3339(date)
            .map_or(true, |t| t.timestamp() <= Utc::now().timestamp() + skew)
    })
}

pub(super) fn health(d: &Collections, user: &Identity) -> Value {
    let token = tokens(d);
    let client = config("CLIENT_ID").is_ok() && config("CLIENT_SECRET").is_ok();
    let configured = client && config("REDIRECT_URI").is_ok();
    let refresh = token["refresh"].is_string();
    let state = if token["access"].is_null() && !refresh {
        "disconnected"
    } else if expired(&token, 0) {
        "expired"
    } else {
        "connected"
    };
    let source = if token["id"] == "credentials" {
        "runtime"
    } else if state == "disconnected" {
        "none"
    } else {
        "env"
    };
    json!({"clientConfigured":configured,"connected":state=="connected","connectionState":state,"authorizationUrlAvailable":configured,
        "scopes":scopes(),"tokenExpiresAt":token["expires"],"credentialSource":source,"tokenReceivedAt":token["received"],
        "hasRefreshToken":refresh,"refreshAvailable":refresh&&client,"reconnectAction":{"type":"start_oauth","method":"POST",
        "url":"/api/onshape/oauth/authorization-url","available":user.is_mentor()&&configured}})
}

fn cookie(key: &str, lifetime: u32) -> String {
    let secure = if setting("NODE_ENV").as_deref() == Some("production") {
        "; Secure"
    } else {
        ""
    };
    format!(
        "{COOKIE}={key}; HttpOnly; SameSite=Lax; Path=/api/onshape/oauth; Max-Age={lifetime}{secure}"
    )
}

pub(super) async fn start(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
) -> Result<Response> {
    require_external(&store)?;
    mentor(&user)?;
    let mut url = endpoint(
        &config("AUTHORIZATION_URL")
            .unwrap_or_else(|_| "https://oauth.onshape.com/oauth/authorize".into()),
    )?;
    let client = config("CLIENT_ID")?;
    config("CLIENT_SECRET")?;
    let redirect = endpoint(&config("REDIRECT_URI")?)?;
    let state = id();
    let nonce = id();
    url.query_pairs_mut()
        .append_pair("client_id", &client)
        .append_pair("response_type", "code")
        .append_pair("redirect_uri", redirect.as_str())
        .append_pair("state", &state)
        .append_pair("scope", &scopes().join(" "));
    let time = Utc::now().timestamp();
    let challenge = json!({"id":sha(state.as_bytes()),"owner":user.account_id,"proof":sha(nonce.as_bytes()),"until":time+600});
    blocking(move || {
        store.mutate(|d| {
            let pending = rows(d, "onshapeOAuth");
            pending.retain(|v| {
                v["id"] == "credentials"
                    || (v["owner"] != user.account_id
                        && v["until"].as_i64().unwrap_or_default() > time)
            });
            pending.push(challenge);
            Ok(Value::Null)
        })
    })
    .await?;
    Ok((
        [(header::SET_COOKIE, cookie(&nonce, 600))],
        Json(json!({"authorizationUrl":url.as_str(),"state":state})),
    )
        .into_response())
}

pub(super) async fn callback(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    headers: HeaderMap,
    Query(q): Query<Params>,
) -> Result<Response> {
    require_external(&store)?;
    mentor(&user)?;
    let invalid = || ApiError::bad("Invalid or expired Onshape state.");
    let nonce = headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .find_map(|s| {
            s.trim()
                .split_once('=')
                .filter(|(k, _)| *k == COOKIE)
                .map(|(_, v)| v)
        })
        .ok_or_else(invalid)?;
    let code = q
        .get("code")
        .filter(|s| !s.is_empty())
        .ok_or_else(invalid)?;
    let key = sha(q.get("state").ok_or_else(invalid)?.as_bytes());
    let proof = sha(nonce.as_bytes());
    let db = store.clone();
    blocking(move || {
        db.mutate(|d| {
            let records = rows(d, "onshapeOAuth");
            let i = records
                .iter()
                .position(|r| {
                    r["id"] == key
                        && r["owner"] == user.account_id
                        && r["proof"] == proof
                        && r["until"].as_i64().unwrap_or_default() > Utc::now().timestamp()
                })
                .ok_or_else(invalid)?;
            records.remove(i);
            Ok(Value::Null)
        })
    })
    .await?;
    let _guard = TOKEN_UPDATE.lock().await;
    exchange(store, Some(code)).await?;
    Ok(([(header::SET_COOKIE,cookie("",0))],Html("<!doctype html><title>Onshape connected</title><p>Onshape connected. Close this tab to return to Mission Control.</p>")).into_response())
}

fn client() -> Result<reqwest::Client> {
    reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|_| ApiError::Internal)
}

async fn json_response(request: reqwest::RequestBuilder) -> Result<Value> {
    let fail = || ApiError::Conflict("Onshape API request failed.");
    let mut response = request
        .send()
        .await
        .and_then(reqwest::Response::error_for_status)
        .map_err(|_| fail())?;
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| fail())? {
        if bytes.len() + chunk.len() > 16 << 20 {
            return Err(ApiError::bad("Onshape response too large."));
        }
        bytes.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&bytes).map_err(|_| fail())
}

async fn exchange(store: Arc<Store>, code: Option<&str>) -> Result<Value> {
    let url = endpoint(
        &config("TOKEN_URL").unwrap_or_else(|_| "https://oauth.onshape.com/oauth/token".into()),
    )?;
    let mut form = vec![
        ("client_id", config("CLIENT_ID")?),
        ("client_secret", config("CLIENT_SECRET")?),
    ];
    let old = if let Some(code) = code {
        form.extend([
            ("grant_type", "authorization_code".into()),
            ("code", code.to_owned()),
            ("redirect_uri", config("REDIRECT_URI")?),
        ]);
        None
    } else {
        let token = tokens(&store.read()?.data);
        let old = token["refresh"]
            .as_str()
            .ok_or(ApiError::Conflict("Connect Onshape before refreshing."))?;
        form.extend([
            ("grant_type", "refresh_token".into()),
            ("refresh_token", old.to_owned()),
        ]);
        Some(old.to_owned())
    };
    let data = json_response(client()?.post(url).form(&form)).await?;
    let access = required(&data, "access_token")?;
    let expires = data["expires_in"]
        .as_i64()
        .and_then(|n| Utc::now().checked_add_signed(chrono::Duration::try_seconds(n)?))
        .map(|t| t.to_rfc3339());
    let next = json!({"id":"credentials","access":access,"refresh":data["refresh_token"].as_str().or(old.as_deref()),"expires":expires,"received":now()});
    blocking(move || {
        store.mutate(|d| {
            let entries = rows(d, "onshapeOAuth");
            entries.retain(|v| v["id"] != "credentials");
            entries.push(next.clone());
            Ok(next)
        })
    })
    .await
}

pub(super) async fn refresh(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
) -> Result<Json<Value>> {
    require_external(&store)?;
    mentor(&user)?;
    let _guard = TOKEN_UPDATE.lock().await;
    let token = exchange(store, None).await?;
    Ok(Json(
        json!({"item":{"connected":true,"tokenExpiresAt":token["expires"]}}),
    ))
}

pub(super) async fn fetch(store: Arc<Store>, path: &str) -> Result<Value> {
    require_external(&store)?;
    let token = {
        let _guard = TOKEN_UPDATE.lock().await;
        let token = tokens(&store.read()?.data);
        if expired(&token, 60) || token["access"].is_null() {
            exchange(store, None).await?
        } else {
            token
        }
    };
    let url = endpoint(&format!("{}{path}", base()))?;
    json_response(client()?.get(url).bearer_auth(required(&token, "access")?)).await
}
