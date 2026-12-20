mod config;
mod identity;
mod providers;
mod sessions;

use crate::{Store, store};
use axum::{
    Extension, Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderMap, Method, StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
};
use config::{Config, Limits};
pub use identity::Identity;
use redb::Database;
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    path::Path,
    sync::{Arc, Mutex},
};
use subtle::ConstantTimeEq;

const SUBTEAMS: [&str; 6] = [
    "programming",
    "mechanical",
    "electrical",
    "media-marketing",
    "business",
    "scouting",
];
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

#[derive(Debug)]
pub(crate) enum Error {
    Unauthorized,
    Forbidden(&'static str),
    Bad(&'static str),
    Reuse,
    Limited,
    Disabled,
    Unavailable,
    Internal,
}
type Result<T> = std::result::Result<T, Error>;
impl From<serde_json::Error> for Error {
    fn from(_: serde_json::Error) -> Self {
        Self::Internal
    }
}
impl IntoResponse for Error {
    fn into_response(self) -> Response {
        let (status, msg) = match self {
            Self::Unauthorized => (StatusCode::UNAUTHORIZED, "Sign in to continue."),
            Self::Forbidden(s) => (StatusCode::FORBIDDEN, s),
            Self::Bad(s) => (StatusCode::BAD_REQUEST, s),
            Self::Reuse => (
                StatusCode::UNAUTHORIZED,
                "Refresh token reuse detected. Sign in again on this device.",
            ),
            Self::Limited => (
                StatusCode::TOO_MANY_REQUESTS,
                "Too many requests. Try again later.",
            ),
            Self::Disabled => (StatusCode::NOT_FOUND, "Sign-in method unavailable."),
            Self::Unavailable => (
                StatusCode::SERVICE_UNAVAILABLE,
                "Authentication provider unavailable.",
            ),
            Self::Internal => (StatusCode::INTERNAL_SERVER_ERROR, "Authentication failed."),
        };
        let mut value = json!({"message":msg});
        if matches!(self, Self::Reuse) {
            value["code"] = json!("mobile_refresh_reuse")
        }
        (status, Json(value)).into_response()
    }
}

pub struct Keys {
    pub mentor: String,
    pub reader: Option<String>,
}
pub struct Auth {
    store: Arc<Store>,
    config: Config,
    db: Mutex<Database>,
    limits: Mutex<Limits>,
    codes: Mutex<HashMap<String, providers::Challenge>>,
    google: providers::Google,
}

impl Auth {
    pub fn origins(&self) -> &[String] {
        &self.config.origins
    }
    pub fn open(workspace: &Path, store: Arc<Store>) -> crate::Result<Arc<Self>> {
        let config = Config::load()?;
        let mut path = workspace.as_os_str().to_owned();
        path.push(".auth.redb");
        Self::new(
            config,
            Database::builder()
                .set_cache_size(8 << 20)
                .create(Path::new(&path))
                .map_err(crate::db_error)?,
            store,
        )
    }
    #[cfg(test)]
    pub fn local(keys: Keys, store: Arc<Store>) -> Arc<Self> {
        let mut config = Config::base();
        config.local = Some(keys);
        Self::new(
            config,
            Database::builder()
                .create_with_backend(redb::backends::InMemoryBackend::new())
                .unwrap(),
            store,
        )
        .unwrap()
    }

    fn new(config: Config, db: Database, store: Arc<Store>) -> crate::Result<Arc<Self>> {
        sessions::init(&db)?;
        Ok(Arc::new(Self {
            store,
            config,
            db: Mutex::new(db),
            limits: Mutex::default(),
            codes: Mutex::default(),
            google: providers::Google::default(),
        }))
    }

    async fn database<T: Send + 'static>(
        self: &Arc<Self>,
        f: impl FnOnce(&Self, &Database) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let auth = self.clone();
        tokio::task::spawn_blocking(move || {
            let db = auth.db.lock().map_err(|_| Error::Internal)?;
            f(&auth, &db)
        })
        .await
        .map_err(|_| Error::Internal)?
    }

    // The current roster remains authoritative for all requests, including token refresh.
    fn verify_member_access(&self, email: &str) -> Result<(Option<String>, String)> {
        let ws = self.store.read().map_err(|_| Error::Internal)?;
        if let Some(m) = ws.data["members"].iter().find(|m| {
            m["email"]
                .as_str()
                .is_some_and(|e| e.trim().eq_ignore_ascii_case(email))
        }) {
            return Ok((
                Some(m["id"].as_str().ok_or(Error::Internal)?.to_owned()),
                m["role"].as_str().ok_or(Error::Internal)?.to_owned(),
            ));
        }
        if email
            .rsplit_once('@')
            .is_some_and(|(_, domain)| domain == self.config.domain)
        {
            let role = if self.config.bootstrap_admin.as_deref() == Some(email)
                && !ws.data["members"]
                    .iter()
                    .any(|member| member["role"] == "admin")
            {
                "admin"
            } else if self.config.mentors.iter().any(|s| s == email) {
                "mentor"
            } else {
                "student"
            };
            return Ok((None, role.to_owned()));
        }
        Err(Error::Forbidden(
            "Use a roster or hosted-domain email address.",
        ))
    }

    fn current(&self, db: &Database, mut user: Identity) -> Result<Identity> {
        if user.auth_provider == "email" && user.account_id != user.email {
            if !self.config.dev_bypass {
                return Err(Error::Forbidden("Development login disabled."));
            }
            user.member_id = None;
        } else {
            (user.member_id, user.role) = self.verify_member_access(&user.email)?;
        }
        let teams = self
            .config
            .subteams
            .get(&user.email)
            .map(Vec::as_slice)
            .unwrap_or_default();
        let mut prefs = sessions::preferences(db, &user.email, teams)?;
        user.task_subteam_ids = serde_json::from_value(prefs["taskSubteamIds"].take())?;
        Ok(user)
    }

    fn local_identity(&self, token: &str) -> Option<Identity> {
        let keys = self.config.local.as_ref()?;
        let matches = |candidate: &str| bool::from(token.as_bytes().ct_eq(candidate.as_bytes()));
        let role = if matches(&keys.mentor) {
            "mentor"
        } else if keys.reader.as_deref().is_some_and(matches) {
            "student"
        } else {
            return None;
        };
        let mut user = Identity::email(format!("local-{role}@localhost"), "localhost");
        user.role = role.into();
        Some(user)
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .strip_prefix("Bearer ")
}
fn origin_allowed(auth: &Auth, headers: &HeaderMap) -> bool {
    headers
        .get(header::ORIGIN)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|origin| auth.config.origins.iter().any(|o| o == origin))
}
fn demo(req: &Request) -> bool {
    if req.method() != Method::GET || req.uri().path() != "/api/bootstrap" {
        return false;
    }
    let mut selected = false;
    for (k, v) in url::form_urlencoded::parse(req.uri().query().unwrap_or("").as_bytes()) {
        match &*k {
            "seasonId" if !selected && v == "default-season" => selected = true,
            "seasonId" | "personId" => return false,
            _ => (),
        }
    }
    selected
}

fn private(mut response: Response) -> Response {
    response.headers_mut().insert(
        header::CACHE_CONTROL,
        header::HeaderValue::from_static("private, no-store"),
    );
    response
}

async fn resolve(auth: &Arc<Auth>, req: &mut Request) -> Result<Identity> {
    let headers = req.headers();
    let mobile = headers.contains_key(header::AUTHORIZATION);
    let write = !matches!(*req.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let token = if mobile {
        let token = bearer(headers).ok_or(Error::Unauthorized)?;
        if let Some(user) = auth.local_identity(token) {
            if write && !user.is_mentor() {
                return Err(Error::Forbidden("Read-only token."));
            }
            if req.uri().path().starts_with("/api/auth/") && req.uri().path() != "/api/auth/me" {
                return Err(Error::Unauthorized);
            }
            return Ok(user);
        }
        token
    } else if let Some(value) = sessions::web_cookie(headers) {
        value
    } else if demo(req) {
        let mut user = Identity::email(
            format!("public.demo@{}", auth.config.domain),
            &auth.config.domain,
        );
        user.account_id = "public-demo".into();
        user.is_public_demo = true;
        return Ok(user);
    } else {
        return Err(Error::Unauthorized);
    };
    if token.len() > 512 {
        return Err(Error::Unauthorized);
    }
    let token = token.to_owned();
    let session = auth
        .database(move |auth, db| sessions::resolve(auth, db, &token, mobile))
        .await?;
    if write && let Some(csrf) = &session.csrf {
        let candidate = headers
            .get("x-csrf-token")
            .map(|v| v.as_bytes())
            .unwrap_or_default();
        if !origin_allowed(auth, headers) || !bool::from(candidate.ct_eq(csrf.as_bytes())) {
            return Err(Error::Forbidden("Refresh the app and try again."));
        }
    }
    let user = session.user.clone();
    req.extensions_mut().insert(Arc::new(session));
    Ok(user)
}

fn limit(auth: &Auth, req: &Request) -> Result<()> {
    auth.limits
        .lock()
        .map_err(|_| Error::Internal)?
        .allow(&auth.config, req)
}

pub async fn authorize(State(auth): State<Arc<Auth>>, mut req: Request, next: Next) -> Response {
    if let Err(e) = limit(&auth, &req) {
        return private(e.into_response());
    }
    match resolve(&auth, &mut req).await {
        Ok(identity) => {
            req.extensions_mut().insert(identity);
            private(next.run(req).await)
        }
        Err(e) => {
            let expire =
                matches!(e, Error::Unauthorized) && sessions::web_cookie(req.headers()).is_some();
            let mut response = e.into_response();
            if expire {
                sessions::clear_cookie(&mut response, auth.config.production)
            }
            private(response)
        }
    }
}

async fn public(State(auth): State<Arc<Auth>>, req: Request, next: Next) -> Response {
    if let Err(e) = limit(&auth, &req) {
        return private(e.into_response());
    }
    if req.method() == Method::POST
        && req.uri().path().starts_with("/api/auth/web/")
        && !origin_allowed(&auth, req.headers())
    {
        return private(Error::Forbidden("Sign-in origin not allowed.").into_response());
    }
    private(next.run(req).await)
}

async fn config(State(auth): State<Arc<Auth>>) -> Json<Value> {
    let c = &auth.config;
    Json(
        json!({"enabled":true,"googleClientId":c.clients.first(),"hostedDomain":c.domain,
        "emailEnabled":c.mailer.is_some(),"devBypassAvailable":c.dev_bypass}),
    )
}

pub fn routes(auth: Arc<Auth>) -> Router {
    let login = Router::new()
        .route("/api/auth/config", get(config))
        .route("/api/auth/email/start", post(providers::start))
        .route("/api/auth/web/google", post(providers::google))
        .route("/api/auth/web/email/verify", post(providers::web_email))
        .route("/api/auth/web/dev-bypass", post(providers::dev))
        .route(
            "/api/auth/mobile/email/verify",
            post(providers::mobile_email),
        )
        .route("/api/auth/mobile/refresh", post(sessions::refresh))
        .route("/api/auth/mobile/logout", post(sessions::mobile_logout))
        .route_layer(middleware::from_fn_with_state(auth.clone(), public));
    Router::new()
        .route(
            "/api/auth/me",
            get(|Extension(user): Extension<Identity>| async move {
                Json(json!({"enabled":true,"user":user}))
            }),
        )
        .route("/api/auth/web/session", get(sessions::web_session))
        .route("/api/auth/web/logout", post(sessions::web_logout))
        .route("/api/auth/mobile/logout-all", post(sessions::revoke))
        .route("/api/auth/mobile/sessions", get(sessions::list))
        .route(
            "/api/auth/mobile/sessions/{sessionId}",
            delete(sessions::revoke),
        )
        .route(
            "/api/users/me/preferences",
            get(sessions::get_preferences).patch(sessions::update_preferences),
        )
        .route_layer(middleware::from_fn_with_state(auth.clone(), authorize))
        .merge(login)
        .layer(DefaultBodyLimit::max(16384))
        .with_state(auth)
}

pub async fn profile(
    State(store): State<Arc<Store>>,
    Extension(user): Extension<Identity>,
    Json(body): Json<Value>,
) -> crate::Result<Json<Value>> {
    let fields = body
        .as_object()
        .ok_or(crate::ApiError::bad("Expected a profile."))?
        .clone();
    crate::blocking(move || {
        store.mutate(|d| {
            let member = store::rows(d, "members")
                .iter_mut()
                .find(|m| {
                    m["email"]
                        .as_str()
                        .is_some_and(|s| s.trim().eq_ignore_ascii_case(&user.email))
                })
                .ok_or(crate::ApiError::Missing)?;
            for (name, v) in fields {
                let text = v
                    .as_str()
                    .ok_or(crate::ApiError::bad("Invalid profile field."))?
                    .trim();
                match name.as_str() {
                    "name" if text.chars().count() >= 2 => (),
                    "email" if text.eq_ignore_ascii_case(&user.email) => (),
                    "email" => {
                        return Err(crate::ApiError::Forbidden(
                            "A roster administrator must change the sign-in email.",
                        ));
                    }
                    "photoUrl" => (),
                    _ => return Err(crate::ApiError::bad("Invalid profile field.")),
                }
                member[name] = json!(text);
            }
            let result = member.clone();
            store::audit(d, &user, "update", "member", &result);
            Ok(json!({"item":result}))
        })
    })
    .await
    .map(Json)
}

#[cfg(test)]
mod tests;
