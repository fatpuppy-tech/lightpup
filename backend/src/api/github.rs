//! GitHub: OAuth or token connection, repositories, and push webhooks.

use axum::{
    extract::{Path, Query, State},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use axum_extra::extract::CookieJar;
use cookie::{time::Duration, Cookie, SameSite};
use reqwest::Method;
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

use crate::api::auth::CurrentUser;
use crate::api::permissions::{require_admin, require_create_projects};
use crate::{AppResult, AppState, Database, Error};

const OAUTH_STATE_COOKIE: &str = "github_oauth_state";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/auth/github/start", get(oauth_start))
        .route("/auth/github/callback", get(oauth_callback))
        .route(
            "/api/integrations/github",
            get(connection_status).delete(disconnect),
        )
        .route(
            "/api/settings/github",
            get(get_settings).put(update_settings),
        )
        .route("/api/github/repos", get(list_repos))
        .route("/api/github/webhook-url", get(webhook_info))
        .route(
            "/api/github/repos/:owner/:repo/webhook",
            post(create_webhook).delete(delete_webhook),
        )
}

// ---- Settings ----

#[derive(Serialize)]
struct Settings {
    /// The token itself is never returned.
    connected: bool,
    server_url: Option<String>,
}

#[derive(Deserialize)]
struct UpdateSettings {
    /// Omit to keep the current token; an empty string disconnects.
    token: Option<String>,
    server_url: Option<String>,
}

/// From `GITHUB_WEBHOOK_SECRET`, else the database, where it is created on first use.
pub(super) async fn webhook_secret(db: &Database) -> AppResult<String> {
    if let Some(secret) = env_var("GITHUB_WEBHOOK_SECRET") {
        return Ok(secret);
    }
    match db.get_setting("github_webhook_secret").await? {
        Some(secret) if !secret.is_empty() => Ok(secret),
        _ => {
            let secret = uuid::Uuid::new_v4().to_string();
            db.set_setting("github_webhook_secret", &secret).await?;
            Ok(secret)
        }
    }
}

/// The access token of the connected account, or of the `GITHUB_TOKEN` variable.
pub(crate) async fn access_token(db: &Database) -> AppResult<Option<String>> {
    let saved = db.get_setting("github_token").await?;
    Ok(saved
        .filter(|t| !t.is_empty())
        .or_else(|| env_var("GITHUB_TOKEN")))
}

fn env_var(name: &str) -> Option<String> {
    std::env::var(name).ok().filter(|v| !v.is_empty())
}

async fn load_settings(db: &Database) -> AppResult<Settings> {
    Ok(Settings {
        connected: access_token(db).await?.is_some(),
        server_url: db.get_setting("github_server_url").await?,
    })
}

async fn get_settings(State(state): State<AppState>) -> AppResult<Json<Settings>> {
    Ok(Json(load_settings(&state.db).await?))
}

async fn update_settings(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<UpdateSettings>,
) -> AppResult<Json<Settings>> {
    require_admin(&user)?;
    match payload.token.as_deref().map(str::trim) {
        Some("") => state.db.delete_setting("github_token").await?,
        Some(token) => state.db.set_setting("github_token", token).await?,
        None => {}
    }
    if let Some(url) = &payload.server_url {
        let url = url.trim().trim_end_matches('/');
        state.db.set_setting("github_server_url", url).await?;
    }
    Ok(Json(load_settings(&state.db).await?))
}

async fn connection_status(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let connected = access_token(&state.db).await?.is_some();
    Ok(Json(json!({ "connected": connected })))
}

async fn disconnect(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    require_admin(&user)?;
    state.db.delete_setting("github_token").await?;
    Ok(Json(json!({ "disconnected": true })))
}

// ---- OAuth ----

struct OAuthApp {
    client_id: String,
    client_secret: String,
    redirect_uri: String,
}

impl OAuthApp {
    fn from_env(state: &AppState) -> Option<Self> {
        let base = env_var("GITHUB_OAUTH_BASE_URL").unwrap_or(state.config.app_url.clone());
        Some(Self {
            client_id: env_var("GITHUB_OAUTH_CLIENT_ID")?,
            client_secret: env_var("GITHUB_OAUTH_CLIENT_SECRET")?,
            redirect_uri: format!("{}/auth/github/callback", base.trim_end_matches('/')),
        })
    }
}

fn settings_page(query: &str) -> Response {
    Redirect::to(&format!("/ui/settings/integrations?github={query}")).into_response()
}

async fn oauth_start(
    State(state): State<AppState>,
    user: CurrentUser,
    jar: CookieJar,
) -> AppResult<Response> {
    require_admin(&user)?;
    let Some(app) = OAuthApp::from_env(&state) else {
        return Ok(settings_page("error&message=config"));
    };
    let nonce = uuid::Uuid::new_v4().to_string();
    let url = format!(
        "https://github.com/login/oauth/authorize?client_id={}&redirect_uri={}&scope=repo&state={nonce}",
        urlencoding::encode(&app.client_id),
        urlencoding::encode(&app.redirect_uri),
    );
    let cookie = Cookie::build((OAUTH_STATE_COOKIE, nonce))
        .path("/")
        .http_only(true)
        .same_site(SameSite::Lax)
        .max_age(Duration::minutes(10))
        .build();
    Ok((jar.add(cookie), Redirect::to(&url)).into_response())
}

#[derive(Deserialize)]
struct CallbackQuery {
    code: Option<String>,
    state: Option<String>,
    error: Option<String>,
}

async fn oauth_callback(
    State(state): State<AppState>,
    user: CurrentUser,
    Query(query): Query<CallbackQuery>,
    jar: CookieJar,
) -> AppResult<Response> {
    require_admin(&user)?;
    let failed = |reason: &str| {
        let reason = urlencoding::encode(reason).into_owned();
        Ok(settings_page(&format!("error&message={reason}")))
    };
    let Some(app) = OAuthApp::from_env(&state) else {
        return failed("config");
    };
    if let Some(error) = query.error {
        return failed(&error);
    }
    let expected = jar.get(OAUTH_STATE_COOKIE).map(|c| c.value());
    if expected.is_none() || expected != query.state.as_deref() {
        return failed("invalid_state");
    }
    let Some(code) = query.code else {
        return failed("missing_code");
    };
    match exchange_code(&app, &code).await {
        Ok(token) => {
            state.db.set_setting("github_token", &token).await?;
            Ok(settings_page("connected"))
        }
        Err(e) => {
            tracing::warn!("GitHub token exchange failed: {e}");
            failed("exchange_failed")
        }
    }
}

async fn exchange_code(app: &OAuthApp, code: &str) -> reqwest::Result<String> {
    #[derive(Deserialize)]
    struct TokenResponse {
        access_token: String,
    }
    let response: TokenResponse = reqwest::Client::new()
        .post("https://github.com/login/oauth/access_token")
        .header("Accept", "application/json")
        .json(&json!({
            "client_id": app.client_id,
            "client_secret": app.client_secret,
            "code": code,
            "redirect_uri": app.redirect_uri,
        }))
        .send()
        .await?
        .json()
        .await?;
    Ok(response.access_token)
}

// ---- API ----

/// Call the GitHub API with the saved token.
async fn github<T: DeserializeOwned>(
    state: &AppState,
    method: Method,
    path: &str,
    body: Option<Value>,
) -> AppResult<T> {
    let token = access_token(&state.db)
        .await?
        .ok_or_else(|| Error::InvalidInput("GitHub is not connected".into()))?;
    let mut request = reqwest::Client::new()
        .request(method, format!("https://api.github.com{path}"))
        .bearer_auth(token)
        .header("User-Agent", "lightpup")
        .header("Accept", "application/vnd.github+json");
    if let Some(body) = body {
        request = request.json(&body);
    }
    let failed = |e: reqwest::Error| Error::Failed(format!("Could not reach GitHub: {e}"));
    let response = request.send().await.map_err(failed)?;
    let status = response.status();
    let text = response.text().await.map_err(failed)?;
    if !status.is_success() {
        let message = serde_json::from_str::<Value>(&text)
            .ok()
            .and_then(|v| v["message"].as_str().map(str::to_string));
        let message = message.unwrap_or_else(|| status.to_string());
        return Err(Error::Failed(format!("GitHub: {message}")));
    }
    // DELETE answers with an empty body.
    let text = if text.is_empty() { "null" } else { &text };
    serde_json::from_str(text).map_err(|e| Error::Failed(format!("Unexpected GitHub reply: {e}")))
}

#[derive(Deserialize, Serialize)]
struct Repo {
    id: i64,
    name: String,
    full_name: String,
    html_url: String,
    private: bool,
    default_branch: String,
}

async fn list_repos(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    require_create_projects(&state, &user).await?;
    let path = "/user/repos?per_page=100&sort=updated";
    let (account, repos) = tokio::try_join!(
        github::<Value>(&state, Method::GET, "/user", None),
        github::<Vec<Repo>>(&state, Method::GET, path, None),
    )?;
    Ok(Json(json!({ "login": account["login"], "repos": repos })))
}

/// Where GitHub should send pushes: the configured server URL, else the dashboard's.
async fn webhook_url(state: &AppState) -> AppResult<String> {
    let base = state.db.get_setting("github_server_url").await?;
    let base = base.filter(|url| !url.is_empty());
    let base = base.unwrap_or_else(|| state.config.app_url.clone());
    Ok(format!("{base}/api/webhooks/github"))
}

async fn webhook_info(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    require_admin(&user)?;
    Ok(Json(json!({
        "url": webhook_url(&state).await?,
        "secret": webhook_secret(&state.db).await?,
    })))
}

fn hooks_path(owner: &str, repo: &str) -> String {
    let (owner, repo) = (urlencoding::encode(owner), urlencoding::encode(repo));
    format!("/repos/{owner}/{repo}/hooks")
}

async fn find_webhook(state: &AppState, path: &str) -> AppResult<Option<i64>> {
    let url = webhook_url(state).await?;
    let hooks: Vec<Value> = github(state, Method::GET, path, None).await?;
    let hook = hooks.iter().find(|h| h["config"]["url"] == url.as_str());
    Ok(hook.and_then(|h| h["id"].as_i64()))
}

async fn create_webhook(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((owner, repo)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    require_create_projects(&state, &user).await?;
    let path = hooks_path(&owner, &repo);
    let hook = json!({
        "config": {
            "url": webhook_url(&state).await?,
            "content_type": "json",
            "secret": webhook_secret(&state.db).await?,
        },
        "events": ["push", "pull_request"],
        "active": true,
    });
    // Updating an existing hook also repairs one with an outdated secret.
    match find_webhook(&state, &path).await? {
        Some(id) => {
            let path = format!("{path}/{id}");
            github::<Value>(&state, Method::PATCH, &path, Some(hook)).await?
        }
        None => github::<Value>(&state, Method::POST, &path, Some(hook)).await?,
    };
    Ok(Json(
        json!({ "success": true, "message": "Webhook created" }),
    ))
}

async fn delete_webhook(
    State(state): State<AppState>,
    user: CurrentUser,
    Path((owner, repo)): Path<(String, String)>,
) -> AppResult<Json<Value>> {
    require_create_projects(&state, &user).await?;
    let path = hooks_path(&owner, &repo);
    let Some(id) = find_webhook(&state, &path).await? else {
        return Err(Error::NotFound("No webhook found".into()));
    };
    github::<Value>(&state, Method::DELETE, &format!("{path}/{id}"), None).await?;
    Ok(Json(
        json!({ "success": true, "message": "Webhook deleted" }),
    ))
}
