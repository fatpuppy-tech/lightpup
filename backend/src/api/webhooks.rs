//! Incoming webhooks from GitHub: a push deploys the applications built from that branch and updates
//! its previews; pull requests create and remove previews.

use crate::api::github::webhook_secret;
use crate::api::validate::invalid;
use crate::db::{Application, PreviewEnvironment};
use crate::deploy::{self, preview};
use crate::{AppResult, AppState, Error};
use axum::{body::Bytes, extract::State, http::HeaderMap, routing::post, Json, Router};
use serde::{de::DeserializeOwned, Deserialize};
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

#[derive(Deserialize)]
struct PullRequestPayload {
    action: String,
    number: i64,
    pull_request: PullRequest,
    repository: Repository,
}

#[derive(Deserialize)]
struct PullRequest {
    head: PullRequestHead,
}

#[derive(Deserialize)]
struct PullRequestHead {
    #[serde(rename = "ref")]
    branch: String,
    /// Null when the fork has been deleted.
    repo: Option<Repository>,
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
    match header("X-GitHub-Event") {
        Some("push") => pushed(&state, parse(&body)?).await?,
        Some("pull_request") => pull_request_changed(&state, parse(&body)?).await?,
        _ => {}
    }
    Ok(Json(json!({ "received": true })))
}

fn parse<T: DeserializeOwned>(body: &[u8]) -> AppResult<T> {
    serde_json::from_slice(body).or_else(|e| invalid(format!("Invalid payload: {e}")))
}

async fn pushed(state: &AppState, push: PushPayload) -> AppResult<()> {
    // Branch names may contain slashes; tags do not trigger anything.
    let Some(branch) = push.git_ref.strip_prefix("refs/heads/") else {
        return Ok(());
    };
    for app in state
        .db
        .find_apps_by_repo(&push.repository.full_name)
        .await?
    {
        if push.deleted {
            remove_previews(state, &app, |p| p.branch == branch).await?;
            continue;
        }
        if let Err(e) = preview::pushed(state, &app, branch).await {
            tracing::warn!("Updating the preview of {branch} for {}: {e}", app.name);
        }
        if app.branch() == branch {
            deploy::start(state, app, "latest".into()).await?;
        }
    }
    Ok(())
}

async fn pull_request_changed(state: &AppState, event: PullRequestPayload) -> AppResult<()> {
    let repo = &event.repository.full_name;
    let head = &event.pull_request.head;
    // Code from a fork is written by strangers and would run with the application's secrets.
    let from_fork = head
        .repo
        .as_ref()
        .map_or(true, |r| !r.full_name.eq_ignore_ascii_case(repo));
    for app in state.db.find_apps_by_repo(repo).await? {
        match event.action.as_str() {
            "closed" => {
                remove_previews(state, &app, |p| p.pull_request == Some(event.number)).await?;
            }
            // Later commits arrive as pushes.
            "opened" | "reopened" if app.preview_pull_requests && !from_fork => {
                let started =
                    preview::start_for_pull_request(state, &app, &head.branch, event.number);
                if let Err(e) = started.await {
                    tracing::warn!("No preview of {} for {}: {e}", head.branch, app.name);
                }
            }
            _ => {}
        }
    }
    Ok(())
}

async fn remove_previews(
    state: &AppState,
    app: &Application,
    matches: impl Fn(&PreviewEnvironment) -> bool,
) -> AppResult<()> {
    for preview in state.db.get_previews(&app.id).await? {
        if matches(&preview) {
            preview::remove(state, preview).await?;
        }
    }
    Ok(())
}
