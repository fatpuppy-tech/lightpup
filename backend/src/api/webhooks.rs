//! Incoming webhooks (e.g. GitHub push).

use crate::api::deploy;
use crate::api::error::{error_response, internal_error, ErrorResponse};
use crate::api::github::webhook_secret;
use crate::AppState;
use axum::body::Bytes;
use axum::{
    extract::State,
    http::HeaderMap,
    response::{IntoResponse, Response},
    routing::post,
    Json, Router,
};
use serde::Deserialize;

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/webhooks/github", post(github_webhook))
}

#[derive(Deserialize)]
struct GithubPushRepository {
    full_name: String,
}

#[derive(Deserialize)]
struct GithubPushPayload {
    #[serde(rename = "ref")]
    git_ref: String,
    repository: GithubPushRepository,
}

/// Check GitHub's `X-Hub-Signature-256: sha256=<hex hmac>` header against the raw body.
fn signature_is_valid(secret: &str, header: Option<&str>, body: &[u8]) -> bool {
    use hmac::{Hmac, Mac};

    let Some(signature) = header.and_then(|h| h.strip_prefix("sha256=")) else {
        return false;
    };
    let Ok(mut mac) = Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()) else {
        return false;
    };
    mac.update(body);
    let expected: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    constant_time_eq::constant_time_eq(expected.as_bytes(), signature.as_bytes())
}

/// Public endpoint: authenticated by the HMAC signature, never by a session.
async fn github_webhook(
    State(state): State<AppState>,
    headers: HeaderMap,
    body: Bytes,
) -> Response {
    let secret = match std::env::var("GITHUB_WEBHOOK_SECRET") {
        Ok(s) if !s.is_empty() => s,
        _ => match webhook_secret(&state.db).await {
            Ok(s) => s,
            Err(e) => return error_response(&e).into_response(),
        },
    };
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if !signature_is_valid(&secret, header("X-Hub-Signature-256"), &body) {
        return (
            axum::http::StatusCode::UNAUTHORIZED,
            Json(ErrorResponse::new("Missing or invalid webhook signature")),
        )
            .into_response();
    }
    if header("X-GitHub-Event") != Some("push") {
        return Json(serde_json::json!({ "received": true })).into_response();
    }

    let payload: GithubPushPayload = match serde_json::from_slice(&body) {
        Ok(p) => p,
        Err(e) => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new(format!("invalid payload: {}", e))),
            )
                .into_response()
        }
    };

    // Branch names may contain slashes; tag pushes do not trigger deployments.
    let Some(branch) = payload.git_ref.strip_prefix("refs/heads/") else {
        return Json(serde_json::json!({ "received": true })).into_response();
    };
    let repo_full_name = payload.repository.full_name;

    let matched_app_ids = match state.db.find_app_ids_by_repo(&repo_full_name, branch).await {
        Ok(ids) => ids,
        Err(e) => return internal_error(e.to_string()).into_response(),
    };

    for app_id in matched_app_ids {
        let state_clone = state.clone();
        let id_clone = app_id.clone();
        tokio::spawn(async move {
            let _ = deploy::create_and_run_deployment(state_clone, id_clone, "latest".to_string())
                .await;
        });
    }

    Json(serde_json::json!({ "received": true })).into_response()
}
