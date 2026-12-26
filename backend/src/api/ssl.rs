//! Certificates (admin only).

use crate::api::auth::CurrentUser;
use crate::api::permissions::require_admin;
use crate::api::validate::{invalid, valid_domain};
use crate::{tls, AppResult, AppState};
use axum::{
    extract::{Path, State},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ssl/list", get(list))
        .route("/api/ssl/provision", post(provision))
        .route("/api/ssl/upload", post(upload))
        .route("/api/ssl/delete/:domain", delete(remove))
}

#[derive(Deserialize)]
struct Provision {
    domain: String,
}

#[derive(Deserialize)]
struct Upload {
    domain: String,
    cert_pem: String,
    key_pem: String,
}

async fn overview(state: &AppState) -> AppResult<Json<Value>> {
    let wanted = tls::wanted_domains(state).await?;
    Ok(Json(json!({
        "https": state.config.https_listen.is_some(),
        "certificates": state.tls.list(wanted),
    })))
}

async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    require_admin(&user)?;
    overview(&state).await
}

/// Try now instead of waiting for the next automatic attempt.
async fn provision(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<Provision>,
) -> AppResult<Json<Value>> {
    require_admin(&user)?;
    let domain = valid_domain(&payload.domain)?;
    if state.config.https_listen.is_none() {
        return invalid("HTTPS is off. Set LIGHTPUP_HTTPS_PORT and restart LightPup.");
    }
    if !tls::wanted_domains(&state).await?.contains(&domain) {
        return invalid(format!(
            "{domain} is not a public domain of the dashboard or an application on this server"
        ));
    }
    state.tls.request(&domain).await?;
    overview(&state).await
}

async fn upload(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<Upload>,
) -> AppResult<Json<Value>> {
    require_admin(&user)?;
    let domain = valid_domain(&payload.domain)?;
    state
        .tls
        .upload(&domain, &payload.cert_pem, &payload.key_pem)?;
    overview(&state).await
}

async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(domain): Path<String>,
) -> AppResult<Json<Value>> {
    require_admin(&user)?;
    state.tls.delete(&valid_domain(&domain)?)?;
    overview(&state).await
}
