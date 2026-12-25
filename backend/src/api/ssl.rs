//! Certificates (admin only).

use crate::api::auth::CurrentUser;
use crate::api::permissions::require_admin;
use crate::api::validate::{invalid, valid_domain};
use crate::tls::CertificateInfo;
use crate::{AppResult, AppState, Error};
use axum::{
    extract::{Path, State},
    routing::{delete, get, post},
    Json, Router,
};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/ssl/provision", post(provision))
        .route("/api/ssl/upload", post(upload))
        .route("/api/ssl/info/:domain", get(info))
        .route("/api/ssl/delete/:domain", delete(remove))
        .route("/api/ssl/list", get(list))
}

#[derive(Deserialize)]
struct Provision {
    domain: String,
    email: Option<String>,
}

#[derive(Deserialize)]
struct Upload {
    domain: String,
    cert_pem: String,
    key_pem: String,
}

async fn provision(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<Provision>,
) -> AppResult<Json<CertificateInfo>> {
    require_admin(&user)?;
    let domain = valid_domain(&payload.domain)?;
    let info = state
        .tls
        .provision_certificate(&domain, payload.email.as_deref())
        .await
        .map_err(|e| Error::Failed(e.to_string()))?;
    Ok(Json(info))
}

async fn upload(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<Upload>,
) -> AppResult<Json<CertificateInfo>> {
    require_admin(&user)?;
    let domain = valid_domain(&payload.domain)?;
    if payload.cert_pem.is_empty() {
        return invalid("Certificate is required");
    }
    if payload.key_pem.is_empty() {
        return invalid("Private key is required");
    }
    let info = state
        .tls
        .upload_certificate(&domain, &payload.cert_pem, &payload.key_pem)
        .await
        .map_err(|e| Error::Failed(e.to_string()))?;
    Ok(Json(info))
}

async fn info(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(domain): Path<String>,
) -> AppResult<Json<CertificateInfo>> {
    require_admin(&user)?;
    let domain = valid_domain(&domain)?;
    if !state.tls.has_certificate(&domain).await {
        return Err(Error::NotFound(format!(
            "No certificate found for {domain}"
        )));
    }
    Ok(Json(CertificateInfo {
        domain,
        expires_at: None,
        is_ssl: true,
    }))
}

async fn remove(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(domain): Path<String>,
) -> AppResult<Json<Value>> {
    require_admin(&user)?;
    state
        .tls
        .delete_certificate(&valid_domain(&domain)?)
        .await?;
    Ok(Json(json!({ "message": "Certificate deleted" })))
}

async fn list(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Vec<Value>>> {
    require_admin(&user)?;
    let mut certificates = Vec::new();
    let Ok(entries) = std::fs::read_dir(state.tls.cert_dir()) else {
        return Ok(Json(certificates));
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        // The ACME working directory is not a valid domain, so it is skipped.
        if valid_domain(&name).is_ok()
            && path.join("cert.pem").exists()
            && path.join("key.pem").exists()
        {
            certificates.push(json!({ "domain": name, "is_ssl": true }));
        }
    }
    Ok(Json(certificates))
}
