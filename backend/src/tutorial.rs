use crate::{ApiError, Result, auth::Identity, blocking, store::Store};
use axum::{
    Extension, Json, Router,
    extract::{Request, State},
    response::Response,
    routing::post,
};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use tower::ServiceExt;

type Shared = Arc<Workspaces>;
struct Workspaces {
    main: Arc<Store>,
    api: Router<Arc<Store>>,
    primary: Router,
    demo: tokio::sync::OnceCell<Router>,
    sessions: Mutex<HashMap<String, Router>>,
}
pub fn routes(api: Router<Arc<Store>>, main: Arc<Store>) -> Router {
    Router::new()
        .route("/api/tutorial/session/start", post(start))
        .route("/api/tutorial/session/reset", post(reset))
        .fallback(dispatch)
        .with_state(Arc::new(Workspaces {
            primary: api.clone().with_state(main.clone()),
            main,
            api,
            demo: Default::default(),
            sessions: Default::default(),
        }))
}
async fn dispatch(
    State(ws): State<Shared>,
    Extension(user): Extension<Identity>,
    req: Request,
) -> Result<Response> {
    if !user.is_public_demo
        && !matches!(user.role.as_str(), "student" | "lead" | "mentor" | "admin")
    {
        return Err(ApiError::Forbidden(
            "External roster sessions cannot access internal workspace routes.",
        ));
    }
    let router = if user.is_public_demo {
        if req.uri().path() != "/api/bootstrap" || req.method() != axum::http::Method::GET {
            return Err(ApiError::Forbidden("Demo is read only."));
        }
        ws.demo
            .get_or_try_init(|| async {
                let demo = blocking(Store::tutorial).await?;
                Ok::<_, ApiError>(ws.api.clone().with_state(Arc::new(demo)))
            })
            .await?
            .clone()
    } else {
        ws.sessions
            .lock()?
            .get(&user.email)
            .cloned()
            .unwrap_or_else(|| ws.primary.clone())
    };
    Ok(router.oneshot(req).await.unwrap())
}
fn baseline(store: &Store) -> Result<Value> {
    let state = store.read()?;
    let season = state.data["seasons"]
        .iter()
        .find(|s| s["id"] == "default-season");
    let names = [
        "Robot",
        "Media",
        "Outreach",
        "Operations",
        "Strategy",
        "Training",
    ];
    let mut ids = json!({});
    let mut missing = Vec::new();
    for name in names {
        if let Some(p) = state.data["projects"]
            .iter()
            .find(|p| p["seasonId"] == "default-season" && p["name"] == name)
        {
            ids[name] = p["id"].clone()
        } else {
            missing.push(name)
        }
    }
    Ok(
        json!({"seasonId":season.map(|s|&s["id"]),"seasonName":season.map(|s|&s["name"]),"expectedProjectNames":names,"projectIdsByName":ids,"missingProjectNames":missing}),
    )
}
async fn begin(ws: Shared, user: Identity, mode: &str) -> Result<Json<Value>> {
    if !user.is_mentor() {
        return Err(ApiError::Forbidden("Mentor access required."));
    }
    let store = blocking(Store::tutorial).await?;
    let tutorial = baseline(&store)?;
    let mut sessions = ws.sessions.lock()?;
    if sessions.len() >= 32 && !sessions.contains_key(&user.email) {
        return Err(ApiError::Conflict("Too many active tutorial sessions."));
    }
    sessions.insert(user.email, ws.api.clone().with_state(Arc::new(store)));
    Ok(Json(
        json!({"ok":true,"restored":true,"mode":mode,"tutorial":tutorial}),
    ))
}
async fn start(
    State(ws): State<Shared>,
    Extension(user): Extension<Identity>,
) -> Result<Json<Value>> {
    begin(ws, user, "session").await
}
async fn reset(
    State(ws): State<Shared>,
    Extension(user): Extension<Identity>,
    body: Option<Json<Value>>,
) -> Result<Json<Value>> {
    if !user.is_mentor() {
        return Err(ApiError::Forbidden("Mentor access required."));
    }
    let body = body.map_or_else(|| json!({}), |v| v.0);
    if !body.is_object() {
        return Err(ApiError::Bad("Invalid reset."));
    }
    if body["mode"] == "baseline" {
        return begin(ws, user, "baseline").await;
    }
    if body.get("mode").is_some() && body["mode"] != "session" {
        return Err(ApiError::Bad("Invalid reset mode."));
    }
    let restored = ws.sessions.lock()?.remove(&user.email).is_some();
    Ok(Json(
        json!({"ok":restored,"mode":"session","restored":restored,"tutorial":baseline(&ws.main)?}),
    ))
}
