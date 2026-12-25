//! Incoming webhooks: a push to GitHub deploys the applications built from that branch.

use crate::api::github::webhook_secret;
use crate::api::validate::invalid;
use crate::{deploy, AppResult, AppState, Error};
use axum::{body::Bytes, extract::State, http::HeaderMap, routing::post, Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};

pub fn routes() -> Router<AppState> {
    Router::new().route("/api/webhooks/github", post(github_webhook))
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
}

#[derive(Deserialize)]
struct PushPayload {
    #[serde(rename = "ref")]
    git_ref: String,
    #[serde(default)]
    deleted: bool,
    repository: Repository,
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
) -> AppResult<Json<Value>> {
    let secret = webhook_secret(&state.db).await?;
    let header = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    if !signature_is_valid(&secret, header("X-Hub-Signature-256"), &body) {
        return Err(Error::Unauthorized(
            "Missing or invalid webhook signature".into(),
        ));
    }
    let received = Json(json!({ "received": true }));
    if header("X-GitHub-Event") != Some("push") {
        return Ok(received);
    }
    let payload: PushPayload = match serde_json::from_slice(&body) {
        Ok(payload) => payload,
        Err(e) => return invalid(format!("Invalid payload: {e}")),
    };
    // Branch names may contain slashes; tags and deleted branches do not trigger deployments.
    let Some(branch) = payload.git_ref.strip_prefix("refs/heads/") else {
        return Ok(received);
    };
    if payload.deleted {
        return Ok(received);
    }
    let repo = &payload.repository.full_name;
    for id in state.db.find_app_ids_by_repo(repo, branch).await? {
        let app = state.db.get_application(&id).await?;
        deploy::start(&state, app, "latest".into()).await?;
    }
    Ok(received)
}
