// Tokens stay with clients. Only digest lookups and session metadata reach disk.
use super::*;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, SecondsFormat};
use redb::{ReadableDatabase, ReadableTable, TableDefinition, TableHandle, WriteTransaction};
use ring::{
    digest,
    rand::{SecureRandom, SystemRandom},
};
use serde::Serialize;

const WEB: i64 = 12 * 3600;
const IDLE: i64 = 30 * 86400;
const ABSOLUTE: i64 = 90 * 86400;
// Only the device list uses this timestamp. Access and session expiry are checked on every request.
const LAST_USED_INTERVAL: i64 = 60;
const COOKIE: &str = "meco_web_session";

const SESSIONS: TableDefinition<&str, &[u8]> = TableDefinition::new("sessions");
const ACCESS: TableDefinition<&[u8], &str> = TableDefinition::new("access");
const REFRESH: TableDefinition<&[u8], &str> = TableDefinition::new("refresh");
const PREFS: TableDefinition<&str, &[u8]> = TableDefinition::new("preferences");

pub(super) fn init(db: &Database) -> crate::Result<()> {
    let tx = db.begin_write().map_err(crate::db_error)?;
    let tables = tx
        .list_tables()
        .map_err(crate::db_error)?
        .map(|t| t.name().to_owned())
        .collect::<Vec<_>>();
    if !tables.is_empty() {
        let expected = [SESSIONS.name(), ACCESS.name(), REFRESH.name(), PREFS.name()];
        if tables.len() != expected.len()
            || !expected.iter().all(|name| tables.iter().any(|t| t == name))
        {
            return Err(crate::ApiError::bad(
                "Unexpected authentication database tables.",
            ));
        }
        return tx.abort().map_err(crate::db_error);
    }
    tx.open_table(SESSIONS).map_err(crate::db_error)?;
    tx.open_table(ACCESS).map_err(crate::db_error)?;
    tx.open_table(REFRESH).map_err(crate::db_error)?;
    tx.open_table(PREFS).map_err(crate::db_error)?;
    tx.commit().map_err(crate::db_error)
}

fn failed(e: impl std::fmt::Display) -> Error {
    crate::db_error(e);
    Error::Internal
}

#[derive(Serialize, Deserialize)]
struct Record {
    user: Identity,
    device: Option<Device>,
    access: Vec<u8>,
    refresh: Option<Vec<u8>>,
    access_until: i64,
    created: i64,
    last_used: i64,
    expires: i64,
}

fn record(db: &Database, id: &str) -> Result<Record> {
    let read = db.begin_read().map_err(failed)?;
    let table = read.open_table(SESSIONS).map_err(failed)?;
    let raw = table.get(id).map_err(failed)?.ok_or(Error::Unauthorized)?;
    Ok(serde_json::from_slice(raw.value())?)
}

fn lookup(
    db: &Database,
    table: TableDefinition<&[u8], &str>,
    key: &[u8],
) -> Result<Option<String>> {
    let read = db.begin_read().map_err(failed)?;
    Ok(read
        .open_table(table)
        .map_err(failed)?
        .get(key)
        .map_err(failed)?
        .map(|id| id.value().to_owned()))
}

fn save(tx: &WriteTransaction, id: &str, row: &Record) -> Result<()> {
    tx.open_table(SESSIONS)
        .map_err(failed)?
        .insert(id, serde_json::to_vec(row)?.as_slice())
        .map_err(failed)?;
    Ok(())
}

fn issue(tx: WriteTransaction, id: &str, row: &Record) -> Result<()> {
    save(&tx, id, row)?;
    if tx
        .open_table(ACCESS)
        .map_err(failed)?
        .insert(row.access.as_slice(), id)
        .map_err(failed)?
        .is_some()
    {
        return Err(Error::Internal);
    }
    if let Some(digest) = &row.refresh
        && tx
            .open_table(REFRESH)
            .map_err(failed)?
            .insert(digest.as_slice(), id)
            .map_err(failed)?
            .is_some()
    {
        return Err(Error::Internal);
    }
    tx.commit().map_err(failed)
}

fn matching(db: &Database, keep: impl Fn(&str, &Record) -> bool) -> Result<Vec<(String, Record)>> {
    let read = db.begin_read().map_err(failed)?;
    let mut rows = vec![];
    for item in read
        .open_table(SESSIONS)
        .map_err(failed)?
        .iter()
        .map_err(failed)?
    {
        let (id, v) = item.map_err(failed)?;
        let row = serde_json::from_slice(v.value())?;
        if keep(id.value(), &row) {
            rows.push((id.value().to_owned(), row))
        }
    }
    Ok(rows)
}

// Remove all historical refresh digests with the session, including rotated tokens.
fn remove(tx: &WriteTransaction, ids: impl IntoIterator<Item = String>) -> Result<()> {
    let ids = ids.into_iter().collect::<std::collections::HashSet<_>>();
    if ids.is_empty() {
        return Ok(());
    }
    let mut sessions = tx.open_table(SESSIONS).map_err(failed)?;
    let mut access = tx.open_table(ACCESS).map_err(failed)?;
    let mut mobile = false;
    for id in &ids {
        if let Some(v) = sessions.remove(id.as_str()).map_err(failed)? {
            let row: Record = serde_json::from_slice(v.value())?;
            mobile |= row.device.is_some();
            access.remove(row.access.as_slice()).map_err(failed)?;
        }
    }
    if mobile {
        tx.open_table(REFRESH)
            .map_err(failed)?
            .retain(|_, id| !ids.contains(id))
            .map_err(failed)?;
    }
    Ok(())
}

fn revoke_ids(db: &Database, ids: impl IntoIterator<Item = String>) -> Result<()> {
    let tx = db.begin_write().map_err(failed)?;
    remove(&tx, ids)?;
    tx.commit().map_err(failed)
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

pub(super) fn resolve(auth: &Auth, db: &Database, token: &str, mobile: bool) -> Result<Session> {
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
    let digest = hash(token);
    let id = lookup(db, ACCESS, &digest)?.ok_or(Error::Unauthorized)?;
    let mut row = record(db, &id)?;
    if row.access != digest
        || row.access_until <= timestamp
        || row.expires <= timestamp
        || row.device.is_some() != mobile
    {
        return Err(Error::Unauthorized);
    }
    let expires = row.expires;
    let user = match auth.current(db, row.user.clone()) {
        Ok(u) => u,
        Err(Error::Forbidden(_)) => {
            revoke_ids(db, [id])?;
            return Err(Error::Unauthorized);
        }
        Err(e) => return Err(e),
    };
    if mobile && row.last_used <= timestamp - LAST_USED_INTERVAL {
        row.last_used = timestamp;
        let tx = db.begin_write().map_err(failed)?;
        save(&tx, &id, &row)?;
        tx.commit().map_err(failed)?;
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
    let session = auth
        .database(move |auth, db| {
            let user = auth.current(db, user)?;
            let id = uuid::Uuid::new_v4().to_string();
            let stale = matching(db, |_, s| s.expires <= timestamp)?;
            let tx = db.begin_write().map_err(failed)?;
            remove(&tx, stale.into_iter().map(|(id, _)| id))?;
            issue(
                tx,
                &id,
                &Record {
                    user: user.clone(),
                    device: None,
                    access: hash(&token),
                    refresh: None,
                    access_until: expires,
                    created: timestamp,
                    last_used: timestamp,
                    expires,
                },
            )?;
            Ok(Session {
                id,
                csrf: Some(csrf),
                user,
                expires,
            })
        })
        .await?;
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
    auth.database(move |_, db| revoke_ids(db, [session.id.clone()]))
        .await?;
    Ok((
        [(header::SET_COOKIE, cookie("", 0, auth.config.production))],
        Json(json!({"ok":true})),
    )
        .into_response())
}

#[derive(Serialize, Deserialize)]
pub(super) struct Device {
    pub id: String,
    pub name: Option<String>,
}
pub(super) enum Login {
    New(Identity, Device),
    Refresh(String),
}

pub(super) async fn issue_mobile(auth: Arc<Auth>, login: Login) -> Result<Json<Value>> {
    auth.database(move |auth, db| rotate(auth, db, login)).await
}

fn rotate(auth: &Auth, db: &Database, login: Login) -> Result<Json<Value>> {
    let timestamp = now();
    let tx = db.begin_write().map_err(failed)?;
    let (user, device, id, created) = match login {
        Login::New(user, device) => {
            let user = auth.current(db, user)?;
            let stale = matching(db, |_, s| {
                s.expires <= timestamp
                    || (s.user.account_id == user.account_id
                        && s.device.as_ref().is_some_and(|d| d.id == device.id))
            })?;
            remove(&tx, stale.into_iter().map(|(id, _)| id))?;
            (user, device, uuid::Uuid::new_v4().to_string(), timestamp)
        }
        Login::Refresh(refresh) => {
            if !refresh.starts_with("meco_mr.") || refresh.len() != 51 {
                return Err(Error::Unauthorized);
            }
            let digest = hash(&refresh);
            let id = lookup(db, REFRESH, &digest)?.ok_or(Error::Unauthorized)?;
            let row = record(db, &id)?;
            if row.expires <= timestamp {
                return Err(Error::Unauthorized);
            }
            let device = row.device.ok_or(Error::Unauthorized)?;
            // Prior digests remain indexed until the entire session is revoked.
            let current = if row.refresh.as_ref() == Some(&digest) {
                auth.current(db, row.user)
            } else {
                Err(Error::Reuse)
            };
            let user = match current {
                Ok(u) => u,
                Err(e @ (Error::Reuse | Error::Forbidden(_))) => {
                    remove(&tx, [id])?;
                    tx.commit().map_err(failed)?;
                    return Err(e);
                }
                Err(e) => return Err(e),
            };
            tx.open_table(ACCESS)
                .map_err(failed)?
                .remove(row.access.as_slice())
                .map_err(failed)?;
            (user, device, id, row.created)
        }
    };
    let token = format!("meco_ma.{}", secret()?);
    let next = format!("meco_mr.{}", secret()?);
    let expires = (timestamp + IDLE).min(created + ABSOLUTE);
    let access = (timestamp + 3600).min(expires);
    issue(
        tx,
        &id,
        &Record {
            user: user.clone(),
            device: Some(device),
            access: hash(&token),
            refresh: Some(hash(&next)),
            access_until: access,
            created,
            last_used: timestamp,
            expires,
        },
    )?;
    Ok(Json(json!({
        "token": token, "refreshToken": next, "accessTokenExpiresAt": date(access),
        "sessionExpiresAt": date(expires), "user": user,
        "session": {"id": id, "createdAt": date(created), "lastUsedAt": date(timestamp)}
    })))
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
        let mut target = None;
        if let Some(digest) = access
            && let Some(id) = lookup(db, ACCESS, &digest)?
        {
            let row = record(db, &id)?;
            if row.device.is_some() && row.access_until > now() {
                target = Some(id)
            }
        }
        if target.is_none()
            && let Some(digest) = refresh
        {
            target = lookup(db, REFRESH, &digest)?
        }
        if let Some(id) = target {
            revoke_ids(db, [id])?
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
    auth.database(move |_, db| {
        let timestamp = now();
        let mut devices = matching(db, |_, s| {
            s.user.account_id == session.user.account_id
                && s.device.is_some()
                && s.expires > timestamp
        })?;
        devices.sort_by_key(|(_, s)| std::cmp::Reverse(s.last_used));
        let rows: Vec<_> = devices
            .into_iter()
            .map(|(id, s)| {
                json!({
                    "id": id, "deviceName": s.device.and_then(|d|d.name),
                    "createdAt": date(s.created), "lastUsedAt": date(s.last_used),
                    "expiresAt": date(s.expires), "current": id==session.id
                })
            })
            .collect();
        Ok(Json(json!({"sessions":rows})))
    })
    .await
}

pub(super) async fn revoke(
    State(auth): State<Arc<Auth>>,
    Extension(session): Extension<Arc<Session>>,
    id: Option<axum::extract::Path<String>>,
) -> Result<Json<Value>> {
    if session.csrf.is_some() {
        return Err(Error::Unauthorized);
    }
    auth.database(move |_, db| {
        let devices = matching(db, |key, s| {
            s.user.account_id == session.user.account_id
                && s.device.is_some()
                && id.as_ref().is_none_or(|x| x.0 == key)
        })?;
        revoke_ids(db, devices.into_iter().map(|(id, _)| id))?;
        Ok(Json(json!({"ok":true})))
    })
    .await
}

pub(super) fn preferences(db: &Database, email: &str, defaults: &[String]) -> Result<Value> {
    let read = db.begin_read().map_err(failed)?;
    let table = read.open_table(PREFS).map_err(failed)?;
    let mut result = json!({"taskSubteamIds":defaults,"themeMode":null});
    if let Some(raw) = table.get(email).map_err(failed)? {
        let row: Value = serde_json::from_slice(raw.value())?;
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
    auth.database(move |_, db| {
        let mut value = preferences(db, &user.email, &user.task_subteam_ids)?;
        let map = body
            .as_object()
            .ok_or(Error::Bad("Expected preferences."))?;
        for (k, v) in map {
            match k.as_str() {
                "themeMode" if v.is_null() || v == "light" || v == "dark" => value[k] = v.clone(),
                "taskSubteamIds" => {
                    let mut ids = Vec::new();
                    for id in v.as_array().ok_or(Error::Bad("Expected subteam IDs."))? {
                        let id = id
                            .as_str()
                            .filter(|id| SUBTEAMS.contains(id))
                            .ok_or(Error::Bad("Invalid subteam."))?;
                        if !ids.contains(&id) {
                            ids.push(id)
                        }
                    }
                    value[k] = json!(ids)
                }
                _ => return Err(Error::Bad("Invalid preferences.")),
            }
        }
        let tx = db.begin_write().map_err(failed)?;
        tx.open_table(PREFS)
            .map_err(failed)?
            .insert(user.email.as_str(), serde_json::to_vec(&value)?.as_slice())
            .map_err(failed)?;
        tx.commit().map_err(failed)?;
        Ok(Json(value))
    })
    .await
}

pub(super) fn clear_cookie(response: &mut Response, secure: bool) {
    if let Ok(value) = cookie("", 0, secure).parse() {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn partial_authentication_store_is_rejected() {
        let temp = tempfile::tempdir().unwrap();
        let db = Database::create(temp.path().join("partial.redb")).unwrap();
        let tx = db.begin_write().unwrap();
        tx.open_table(SESSIONS).unwrap();
        tx.commit().unwrap();
        assert!(init(&db).is_err());
        assert_eq!(db.begin_read().unwrap().list_tables().unwrap().count(), 1);
    }

    #[tokio::test]
    async fn mismatched_access_index_cannot_authenticate() {
        let temp = tempfile::tempdir().unwrap();
        let state = super::super::tests::auth(temp.path());
        let login = super::super::tests::issue_mobile(&state, "phone").await;
        let token = login["token"].as_str().unwrap();
        let id = login["session"]["id"].as_str().unwrap();
        let db = state.db.lock().unwrap();
        let mut row = record(&db, id).unwrap();
        row.access = hash("replaced");
        let tx = db.begin_write().unwrap();
        save(&tx, id, &row).unwrap();
        tx.commit().unwrap();
        assert!(matches!(
            resolve(&state, &db, token, true),
            Err(Error::Unauthorized)
        ));
    }

    #[tokio::test]
    async fn mobile_activity_coalesces_writes_without_extending_access() {
        let temp = tempfile::tempdir().unwrap();
        let state = super::super::tests::auth(temp.path());
        let login = super::super::tests::issue_mobile(&state, "phone").await;
        let token = login["token"].as_str().unwrap();
        let id = login["session"]["id"].as_str().unwrap();
        let db = state.db.lock().unwrap();
        let resolve = || super::resolve(&state, &db, token, true);
        let set_age = |seconds: i64, expired: bool| {
            let mut row = record(&db, id).unwrap();
            row.last_used = now() - seconds;
            if expired {
                row.access_until = now();
            }
            let tx = db.begin_write().unwrap();
            save(&tx, id, &row).unwrap();
            tx.commit().unwrap();
            row.last_used
        };
        let last_used = || record(&db, id).unwrap().last_used;
        let recent = set_age(5, false);
        resolve().unwrap();
        assert_eq!(last_used(), recent);
        let stale = set_age(60, false);
        resolve().unwrap();
        let updated = last_used();
        assert!(updated > stale);
        resolve().unwrap();
        assert_eq!(last_used(), updated);
        let expired = set_age(60, true);
        assert!(matches!(resolve(), Err(Error::Unauthorized)));
        assert_eq!(last_used(), expired);
    }
}
