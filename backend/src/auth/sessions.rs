// Tokens stay with clients. Only digest lookups and session metadata reach SQLite.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, SecondsFormat};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use rusqlite::{OptionalExtension, TransactionBehavior, params};

const WEB: i64 = 12 * 3600;
const IDLE: i64 = 30 * 86400;
const ABSOLUTE: i64 = 90 * 86400;
// Only the device list uses this timestamp. Access and session expiry are checked on every request.
const LAST_USED_INTERVAL: i64 = 60;
const COOKIE: &str = "meco_web_session";

pub(super) fn init(db: &Connection) -> crate::Result<()> {
    db.execute_batch(
        "PRAGMA foreign_keys=ON;
        PRAGMA journal_mode=WAL;
        CREATE TABLE IF NOT EXISTS sessions (
            id TEXT PRIMARY KEY, owner TEXT NOT NULL, user_json TEXT NOT NULL,
            device_id TEXT, device_name TEXT,
            token BLOB NOT NULL UNIQUE, access_until INTEGER NOT NULL,
            created INTEGER NOT NULL, last_used INTEGER NOT NULL, expires INTEGER NOT NULL,
            UNIQUE(owner,device_id)
        );
        CREATE TABLE IF NOT EXISTS refresh_tokens (
            token BLOB PRIMARY KEY, session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
            consumed INTEGER NOT NULL DEFAULT 0
        );
        CREATE INDEX IF NOT EXISTS refresh_session ON refresh_tokens(session);
        CREATE TABLE IF NOT EXISTS preferences(email TEXT PRIMARY KEY, body TEXT NOT NULL);",
    )?;
    Ok(())
}

fn hash(token: &str) -> Vec<u8> {
    digest::digest(&digest::SHA256, token.as_bytes())
        .as_ref()
        .to_vec()
}
fn secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    SystemRandom::new()
        .fill(&mut bytes)
        .map_err(|_| Error::Internal)?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn date(time: i64) -> String {
    DateTime::from_timestamp(time, 0)
        .unwrap_or_default()
        .to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn cookie(value: &str, lifetime: i64, secure: bool) -> String {
    let secure = if secure { "; Secure" } else { "" };
    format!("{COOKIE}={value}; HttpOnly; SameSite=Lax; Path=/api; Max-Age={lifetime}{secure}")
}

pub(super) fn web_cookie(headers: &HeaderMap) -> Option<&str> {
    if headers.contains_key(header::AUTHORIZATION) {
        return None;
    }
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|s| s.split(';'))
        .filter_map(|s| s.trim().split_once('='))
        .find(|(name, _)| *name == COOKIE)
        .map(|(_, v)| v)
}

pub(super) struct Session {
    pub user: Identity,
    pub id: String,
    pub csrf: Option<String>,
    expires: i64,
}

impl Session {
    fn reply(&self) -> Json<Value> {
        Json(json!({"user": self.user,"csrfToken":self.csrf,"expiresAt":date(self.expires)}))
    }
}

pub(super) fn resolve(auth: &Auth, db: &Connection, token: &str, mobile: bool) -> Result<Session> {
    let csrf = if mobile {
        if !token.starts_with("meco_ma.") {
            return Err(Error::Unauthorized);
        }
        None
    } else {
        let (session, csrf) = token.split_once('.').ok_or(Error::Unauthorized)?;
        if session.len() != 43 || csrf.len() != 43 {
            return Err(Error::Unauthorized);
        }
        Some(csrf.to_owned())
    };
    let timestamp = now();
    let (id, profile, expires, last_used): (String, String, i64, i64) = db
        .query_row(
            "SELECT id,user_json,expires,last_used FROM sessions
             WHERE token=?1 AND access_until>?2 AND expires>?2 AND (device_id IS NOT NULL)=?3",
            params![hash(token), timestamp, mobile],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .optional()?
        .ok_or(Error::Unauthorized)?;
    let user = match auth.current(db, serde_json::from_str(&profile)?) {
        Ok(user) => user,
        Err(Error::Forbidden(_)) => {
            db.execute("DELETE FROM sessions WHERE id=?1", [&id])?;
            return Err(Error::Unauthorized);
        }
        Err(e) => return Err(e),
    };
    if mobile && last_used <= timestamp - LAST_USED_INTERVAL {
        db.execute(
            "UPDATE sessions SET last_used=?1 WHERE id=?2 AND last_used<?1",
            params![timestamp, id],
        )?;
    }
    Ok(Session {
        id,
        csrf,
        user,
        expires,
    })
}

pub(super) async fn create_web(auth: Arc<Auth>, user: Identity) -> Result<Response> {
    let csrf = secret()?;
    let token = format!("{}.{}", secret()?, csrf);
    let timestamp = now();
    let expires = timestamp + WEB;
    let header = cookie(&token, WEB, auth.config.production);
    let session=auth.database(move |auth,db|{
        let user=auth.current(db,user)?;
        let id=uuid::Uuid::new_v4().to_string();
        db.execute("DELETE FROM sessions WHERE expires<=?1",[timestamp])?;
        db.execute("INSERT INTO sessions(id,owner,user_json,token,access_until,created,last_used,expires)
            VALUES(?1,?2,?3,?4,?5,?6,?6,?5)",params![id,user.account_id,serde_json::to_string(&user)?,hash(&token),expires,timestamp])?;
        Ok(Session{id,csrf:Some(csrf),user,expires})
    }).await?;
    Ok(([(header::SET_COOKIE, header)], session.reply()).into_response())
}

pub(super) async fn web_session(
    Extension(session): Extension<Arc<Session>>,
) -> Result<Json<Value>> {
    if session.csrf.is_none() {
        return Err(Error::Unauthorized);
    }
    Ok(session.reply())
}

pub(super) async fn web_logout(
    State(auth): State<Arc<Auth>>,
    Extension(session): Extension<Arc<Session>>,
) -> Result<Response> {
    if session.csrf.is_none() {
        return Err(Error::Unauthorized);
    }
    auth.database(move |_, db| {
        db.execute("DELETE FROM sessions WHERE id=?1", [&session.id])?;
        Ok(())
    })
    .await?;
    Ok((
        [(header::SET_COOKIE, cookie("", 0, auth.config.production))],
        Json(json!({"ok":true})),
    )
        .into_response())
}

pub(super) struct Device {
    pub id: String,
    pub name: Option<String>,
}
pub(super) enum Login {
    New(Identity, Device),
    Refresh(String),
}

pub(super) async fn issue_mobile(auth: Arc<Auth>, login: Login) -> Result<Json<Value>> {
    auth.database(move |auth,db|{
        let timestamp=now();
        let tx=db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute("DELETE FROM sessions WHERE expires<=?1",[timestamp])?;
        let (user,device,id,created)=match login {
            Login::New(user,device)=>{
                let user=auth.current(&tx,user)?;
                tx.execute("DELETE FROM sessions WHERE owner=?1 AND device_id=?2",params![user.account_id,device.id])?;
                (user,device,uuid::Uuid::new_v4().to_string(),timestamp)
            },
            Login::Refresh(refresh)=>{
                if !refresh.starts_with("meco_mr.")||refresh.len()!=51{return Err(Error::Unauthorized)}
                let digest=hash(&refresh);
                let (id,profile,device,created,consumed):(String,String,Device,i64,bool)=tx.query_row(
                    "SELECT s.id,s.user_json,s.device_id,s.device_name,s.created,t.consumed FROM refresh_tokens t JOIN sessions s ON t.session=s.id WHERE t.token=?1",
                    [&digest],|r|Ok((r.get(0)?,r.get(1)?,Device{id:r.get(2)?,name:r.get(3)?},r.get(4)?,r.get(5)?))).optional()?.ok_or(Error::Unauthorized)?;
                let user=if consumed{Err(Error::Reuse)}else{auth.current(&tx,serde_json::from_str(&profile)?)};
                let user=match user{
                    Ok(user)=>user,
                    Err(e @ (Error::Reuse | Error::Forbidden(_)))=>{
                        // Commit revocation even though this request returns an error.
                        tx.execute("DELETE FROM sessions WHERE id=?1",[id])?;
                        tx.commit()?;
                        return Err(e);
                    }
                    Err(e)=>return Err(e),
                };
                tx.execute("UPDATE refresh_tokens SET consumed=1 WHERE token=?1",[digest])?;
                (user,device,id,created)
            }
        };
        let token=format!("meco_ma.{}",secret()?);
        let next=format!("meco_mr.{}",secret()?);
        let expires=(timestamp+IDLE).min(created+ABSOLUTE);
        let access=(timestamp+3600).min(expires);
        tx.execute("INSERT INTO sessions(id,owner,user_json,device_id,device_name,token,access_until,created,last_used,expires)
            VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9,?10)
            ON CONFLICT(id) DO UPDATE SET token=excluded.token,access_until=excluded.access_until,
            last_used=excluded.last_used,expires=excluded.expires",
            params![id,user.account_id,serde_json::to_string(&user)?,device.id,device.name,hash(&token),access,created,timestamp,expires])?;
        tx.execute("INSERT INTO refresh_tokens(token,session) VALUES(?1,?2)",params![hash(&next),id])?;
        tx.commit()?;
        Ok(Json(json!({"token":token,"refreshToken":next,"accessTokenExpiresAt":date(access),
            "sessionExpiresAt":date(expires),"session":{"id":id,"createdAt":date(created),"lastUsedAt":date(timestamp)},"user":user})))
    }).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Refresh {
    refresh_token: String,
}

pub(super) async fn refresh(
    State(auth): State<Arc<Auth>>,
    Json(input): Json<Refresh>,
) -> Result<Json<Value>> {
    issue_mobile(auth, Login::Refresh(input.refresh_token.trim().into())).await
}

pub(super) async fn mobile_logout(
    State(auth): State<Arc<Auth>>,
    headers: HeaderMap,
    body: Option<Json<Value>>,
) -> Result<Json<Value>> {
    let access = bearer(&headers)
        .filter(|v| v.starts_with("meco_ma."))
        .map(hash);
    let refresh = body
        .as_ref()
        .and_then(|b| b["refreshToken"].as_str())
        .map(hash);
    auth.database(move |_, db| {
        if db.execute(
            "DELETE FROM sessions WHERE token=?1 AND device_id IS NOT NULL AND access_until>?2",
            params![access, now()],
        )? == 0
        {
            db.execute(
                "DELETE FROM sessions WHERE id=(SELECT session FROM refresh_tokens WHERE token=?1)",
                [refresh],
            )?;
        }
        Ok(Json(json!({"ok":true})))
    })
    .await
}

pub(super) async fn list(
    State(auth): State<Arc<Auth>>,
    Extension(session): Extension<Arc<Session>>,
) -> Result<Json<Value>> {
    if session.csrf.is_some() {
        return Err(Error::Unauthorized);
    }
    auth.database(move|_,db|{
        let mut q=db.prepare("SELECT id,device_name,created,last_used,expires FROM sessions WHERE owner=?1 AND device_id IS NOT NULL AND expires>?2 ORDER BY last_used DESC")?;
        let rows=q.query_map(params![session.user.account_id,now()],|r|{
            let id:String=r.get(0)?;
            Ok(json!({"id":id,"deviceName":r.get::<_,Option<String>>(1)?,"createdAt":date(r.get(2)?),
              "lastUsedAt":date(r.get(3)?),"expiresAt":date(r.get(4)?),"current":id==session.id}))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Json(json!({"sessions":rows})))
    }).await
}

pub(super) async fn revoke(
    State(auth): State<Arc<Auth>>,
    Extension(session): Extension<Arc<Session>>,
    id: Option<axum::extract::Path<String>>,
) -> Result<Json<Value>> {
    if session.csrf.is_some() {
        return Err(Error::Unauthorized);
    }
    auth.database(move|_,db|{
        db.execute("DELETE FROM sessions WHERE owner=?1 AND device_id IS NOT NULL AND (?2 IS NULL OR id=?2)",params![session.user.account_id,id.map(|x|x.0)])?;
        Ok(Json(json!({"ok":true})))
    }).await
}

pub(super) fn preferences(db: &Connection, email: &str, defaults: &[String]) -> Result<Value> {
    let stored = db
        .query_row(
            "SELECT body FROM preferences WHERE email=?1",
            [email],
            |r| r.get::<_, String>(0),
        )
        .optional()?;
    let mut result = json!({"taskSubteamIds":defaults,"themeMode":null});
    if let Some(raw) = stored {
        let row: Value = serde_json::from_str(&raw)?;
        for key in ["taskSubteamIds", "themeMode"] {
            if let Some(v) = row.get(key) {
                result[key] = v.clone()
            }
        }
    }
    Ok(result)
}

pub(super) async fn get_preferences(
    State(auth): State<Arc<Auth>>,
    Extension(user): Extension<Identity>,
) -> Result<Json<Value>> {
    auth.database(move |_, db| preferences(db, &user.email, &user.task_subteam_ids).map(Json))
        .await
}
pub(super) async fn update_preferences(
    State(auth): State<Arc<Auth>>,
    Extension(user): Extension<Identity>,
    Json(body): Json<Value>,
) -> Result<Json<Value>> {
    auth.database(move|_,db|{
        let mut value=preferences(db,&user.email,&user.task_subteam_ids)?;
        let map=body.as_object().ok_or(Error::Bad("Expected preferences."))?;
        for (k,v) in map{
            match k.as_str(){
                "themeMode" if v.is_null()||v=="light"||v=="dark"=>value[k]=v.clone(),
                "taskSubteamIds"=> {
                    let mut ids=Vec::new();
                    for id in v.as_array().ok_or(Error::Bad("Expected subteam IDs."))? {
                        let id=id.as_str().filter(|id|SUBTEAMS.contains(id)).ok_or(Error::Bad("Invalid subteam."))?;
                        if !ids.contains(&id){ids.push(id)}
                    }
                    value[k]=json!(ids)
                },
                _=>return Err(Error::Bad("Invalid preferences.")),
            }
        }
        db.execute("INSERT INTO preferences VALUES(?1,?2) ON CONFLICT(email) DO UPDATE SET body=excluded.body",params![user.email,value.to_string()])?;
        Ok(Json(value))
    }).await
}

pub(super) fn clear_cookie(response: &mut Response, secure: bool) {
    if let Ok(value) = cookie("", 0, secure).parse() {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
}
