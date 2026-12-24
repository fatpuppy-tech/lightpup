use axum::{
    extract::{Path, State},
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    Json, Router,
};
use serde::{Deserialize, Serialize};

use crate::api::auth::{require_admin, require_member, CurrentUser};
use crate::api::error::{error_response, ErrorResponse};
use crate::{AppResult, AppState, Database};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/settings/github",
            get(github_settings).put(update_github_settings),
        )
        .route("/api/github/repos", get(github_repos))
        .route("/api/github/webhook-url", get(webhook_url))
        .route(
            "/api/github/repos/:owner/:repo/webhook",
            post(create_webhook).delete(delete_webhook),
        )
}

#[derive(Serialize)]
struct GithubSettings {
    /// The token itself is never returned.
    connected: bool,
    server_url: Option<String>,
}

/// The webhook secret, created on first use.
pub(crate) async fn webhook_secret(db: &Database) -> AppResult<String> {
    if let Some(secret) = db.get_setting("github_webhook_secret").await? {
        if !secret.is_empty() {
            return Ok(secret);
        }
    }
    let secret = uuid::Uuid::new_v4().to_string();
    db.set_setting("github_webhook_secret", &secret).await?;
    Ok(secret)
}

async fn load_settings(db: &Database) -> AppResult<GithubSettings> {
    let token = db.get_setting("github_token").await?;
    Ok(GithubSettings {
        connected: token.is_some_and(|t| !t.is_empty()),
        server_url: db.get_setting("github_server_url").await?,
    })
}

async fn github_settings(State(state): State<AppState>, _user: CurrentUser) -> Response {
    match load_settings(&state.db).await {
        Ok(settings) => Json(settings).into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

#[derive(Deserialize)]
pub struct UpdateGithubSettingsRequest {
    /// Omit to keep the current token; an empty string disconnects.
    pub token: Option<String>,
    pub server_url: Option<String>,
}

async fn update_github_settings(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Json(payload): Json<UpdateGithubSettingsRequest>,
) -> Response {
    if let Err(resp) = require_admin(&current_user) {
        return resp;
    }
    let result = async {
        match payload.token.as_deref().map(str::trim) {
            Some("") => state.db.delete_setting("github_token").await?,
            Some(token) => state.db.set_setting("github_token", token).await?,
            None => {}
        }
        if let Some(url) = &payload.server_url {
            let url = url.trim().trim_end_matches('/');
            state.db.set_setting("github_server_url", url).await?;
        }
        load_settings(&state.db).await
    }
    .await;
    match result {
        Ok(settings) => Json(settings).into_response(),
        Err(e) => error_response(&e).into_response(),
    }
}

#[derive(Deserialize, Serialize)]
struct GithubRepo {
    id: i64,
    name: String,
    full_name: String,
    html_url: String,
    #[serde(rename = "private")]
    private: bool,
    #[serde(rename = "default_branch")]
    default_branch: String,
}

#[derive(Serialize)]
struct GithubUserResponse {
    login: String,
    repos: Vec<GithubRepo>,
}

async fn github_repos(State(state): State<AppState>, current_user: CurrentUser) -> Response {
    if let Err(resp) = require_member(&current_user) {
        return resp;
    }
    let token = match state.db.get_setting("github_token").await {
        Ok(Some(t)) if !t.is_empty() => t,
        _ => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(ErrorResponse::new("No GitHub token configured")),
            )
                .into_response()
        }
    };

    // Get user
    let user_response = reqwest::Client::new()
        .get("https://api.github.com/user")
        .header("Authorization", format!("Bearer {}", token))
        .header("User-Agent", "lightpup")
        .send()
        .await;

    let user = match user_response {
        Ok(resp) if resp.status().is_success() => match resp.json::<serde_json::Value>().await {
            Ok(json) => json
                .get("login")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .to_string(),
            Err(_) => "".to_string(),
        },
        _ => "".to_string(),
    };

    // Get repos
    let repos_response = reqwest::Client::new()
        .get("https://api.github.com/user/repos?per_page=100&sort=updated")
        .header("Authorization", format!("Bearer {}", token))
        .header("User-Agent", "lightpup")
        .send()
        .await;

    let repos: Vec<GithubRepo> = match repos_response {
        Ok(resp) if resp.status().is_success() => match resp.json::<Vec<GithubRepo>>().await {
            Ok(r) => r,
            Err(_) => Vec::new(),
        },
        _ => Vec::new(),
    };

    Json(GithubUserResponse { login: user, repos }).into_response()
}

async fn webhook_url(State(state): State<AppState>, current_user: CurrentUser) -> Response {
    if let Err(resp) = require_admin(&current_user) {
        return resp;
    }
    let secret = match webhook_secret(&state.db).await {
        Ok(s) => s,
        Err(e) => return error_response(&e).into_response(),
    };
    let url = state
        .db
        .get_setting("github_server_url")
        .await
        .ok()
        .flatten()
        .unwrap_or_default();
    Json(serde_json::json!({
        "url": format!("{}/api/webhooks/github", url),
        "secret": secret
    }))
    .into_response()
}

#[derive(Serialize)]
struct WebhookResponse {
    success: bool,
    message: String,
}

async fn create_webhook(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path((owner, repo)): Path<(String, String)>,
) -> Response {
    if let Err(resp) = require_member(&current_user) {
        return resp;
    }
    let token = match state.db.get_setting("github_token").await {
        Ok(Some(t)) if !t.is_empty() => t,
        _ => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(WebhookResponse {
                    success: false,
                    message: "No GitHub token configured".to_string(),
                }),
            )
                .into_response()
        }
    };

    let server_url = state
        .db
        .get_setting("github_server_url")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "http://localhost:3000".to_string());
    let webhook_secret = match webhook_secret(&state.db).await {
        Ok(s) => s,
        Err(e) => return error_response(&e).into_response(),
    };

    let webhook_url = format!("{}/api/webhooks/github", server_url);

    let payload = serde_json::json!({
        "config": {
            "url": webhook_url,
            "content_type": "json",
            "secret": webhook_secret
        },
        "events": ["push"],
        "active": true
    });

    let client = reqwest::Client::new();
    let response = client
        .post(&format!(
            "https://api.github.com/repos/{}/{}/hooks",
            owner, repo
        ))
        .header("Authorization", format!("Bearer {}", token))
        .header("User-Agent", "lightpup")
        .header("Accept", "application/vnd.github+json")
        .json(&payload)
        .send()
        .await;

    match response {
        Ok(resp) if resp.status().is_success() => (
            axum::http::StatusCode::OK,
            Json(WebhookResponse {
                success: true,
                message: "Webhook created successfully".to_string(),
            }),
        )
            .into_response(),
        Ok(resp) => {
            let error = resp
                .text()
                .await
                .unwrap_or_else(|_| "Unknown error".to_string());
            (
                axum::http::StatusCode::BAD_REQUEST,
                Json(WebhookResponse {
                    success: false,
                    message: error,
                }),
            )
                .into_response()
        }
        Err(e) => (
            axum::http::StatusCode::INTERNAL_SERVER_ERROR,
            Json(WebhookResponse {
                success: false,
                message: e.to_string(),
            }),
        )
            .into_response(),
    }
}

async fn delete_webhook(
    State(state): State<AppState>,
    current_user: CurrentUser,
    Path((owner, repo)): Path<(String, String)>,
) -> Response {
    if let Err(resp) = require_member(&current_user) {
        return resp;
    }
    let token = match state.db.get_setting("github_token").await {
        Ok(Some(t)) if !t.is_empty() => t,
        _ => {
            return (
                axum::http::StatusCode::BAD_REQUEST,
                Json(WebhookResponse {
                    success: false,
                    message: "No GitHub token configured".to_string(),
                }),
            )
                .into_response()
        }
    };

    // First get list of hooks to find the one we created
    let client = reqwest::Client::new();

    // List hooks to find LightPup webhook
    let list_response = client
        .get(&format!(
            "https://api.github.com/repos/{}/{}/hooks",
            owner, repo
        ))
        .header("Authorization", format!("Bearer {}", token))
        .header("User-Agent", "lightpup")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await;

    let hooks: Vec<serde_json::Value> = match list_response {
        Ok(resp) if resp.status().is_success() => resp.json().await.unwrap_or_default(),
        _ => Vec::new(),
    };

    // Find webhook by looking for our URL pattern
    let server_url = state
        .db
        .get_setting("github_server_url")
        .await
        .ok()
        .flatten()
        .unwrap_or_else(|| "http://localhost:3000".to_string());
    let webhook_url = format!("{}/api/webhooks/github", server_url);

    let mut found_hook_id: Option<i64> = None;
    for hook in hooks {
        if let Some(config) = hook.get("config") {
            if let Some(url) = config.get("url").and_then(|v| v.as_str()) {
                if url == webhook_url {
                    found_hook_id = hook.get("id").and_then(|v| v.as_i64());
                    break;
                }
            }
        }
    }

    if let Some(hook_id) = found_hook_id {
        let delete_response = client
            .delete(&format!(
                "https://api.github.com/repos/{}/{}/hooks/{}",
                owner, repo, hook_id
            ))
            .header("Authorization", format!("Bearer {}", token))
            .header("User-Agent", "lightpup")
            .header("Accept", "application/vnd.github+json")
            .send()
            .await;

        match delete_response {
            Ok(resp) if resp.status().is_success() => (
                axum::http::StatusCode::OK,
                Json(WebhookResponse {
                    success: true,
                    message: "Webhook deleted".to_string(),
                }),
            )
                .into_response(),
            Ok(resp) => {
                let error = resp
                    .text()
                    .await
                    .unwrap_or_else(|_| "Unknown error".to_string());
                (
                    axum::http::StatusCode::BAD_REQUEST,
                    Json(WebhookResponse {
                        success: false,
                        message: error,
                    }),
                )
                    .into_response()
            }
            Err(e) => (
                axum::http::StatusCode::INTERNAL_SERVER_ERROR,
                Json(WebhookResponse {
                    success: false,
                    message: e.to_string(),
                }),
            )
                .into_response(),
        }
    } else {
        (
            axum::http::StatusCode::NOT_FOUND,
            Json(WebhookResponse {
                success: false,
                message: "No webhook found".to_string(),
            }),
        )
            .into_response()
    }
}
