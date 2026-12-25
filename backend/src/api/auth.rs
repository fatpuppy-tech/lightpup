//! Sessions, passwords and two-factor authentication (TOTP).

use std::net::SocketAddr;

use argon2::password_hash::{
    rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
};
use argon2::Argon2;
use axum::{
    async_trait,
    extract::{ConnectInfo, FromRequestParts, Request, State},
    http::{header, request::Parts, StatusCode},
    middleware::Next,
    response::Response,
    routing::{get, post},
    Json, Router,
};
use axum_extra::extract::CookieJar;
use cookie::{time::Duration, Cookie, SameSite};
use serde::Deserialize;
use serde_json::{json, Value};
use totp_rs::{Algorithm, Secret, TOTP};
use uuid::Uuid;

use crate::api::permissions::roles;
use crate::api::validate::{invalid, valid_username, validate_password};
use crate::db::User;
use crate::tls::IsHttps;
use crate::{AppResult, AppState, Error};

const SESSION_COOKIE: &str = "lp_session";
const PENDING_2FA_COOKIE: &str = "lp_pending_2fa";

pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/setup-required", get(setup_required))
        .route("/api/auth/setup", post(setup))
        .route("/api/auth/login", post(login))
        .route("/api/auth/2fa/verify", post(verify_2fa))
}

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/auth/logout", post(logout))
        .route("/api/auth/me", get(me))
        .route("/api/auth/2fa/status", get(status_2fa))
        .route("/api/auth/2fa/setup", get(setup_2fa))
        .route("/api/auth/2fa/confirm", post(confirm_2fa))
        .route("/api/auth/change-password", post(change_password))
}

/// The authenticated user, attached to every protected request by [`require_auth`].
#[derive(Clone, Debug)]
pub struct CurrentUser {
    pub id: String,
    pub username: String,
    pub role: String,
}

impl CurrentUser {
    pub fn is_admin(&self) -> bool {
        self.role == roles::ADMIN
    }
}

#[async_trait]
impl<S: Send + Sync> FromRequestParts<S> for CurrentUser {
    type Rejection = Error;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> AppResult<Self> {
        let user = parts.extensions.get::<CurrentUser>().cloned();
        user.ok_or_else(not_authenticated)
    }
}

fn not_authenticated() -> Error {
    Error::Unauthorized("Not authenticated".into())
}

/// Deployed apps often live on sibling subdomains of the dashboard. Those are "same-site", so the
/// browser sends them our Lax session cookie: writes and WebSockets must also match on origin.
fn origin_is_allowed(state: &AppState, req: &Request) -> bool {
    let header = |name| req.headers().get(name).and_then(|v| v.to_str().ok());
    if req.method().is_safe() && header(header::UPGRADE).is_none() {
        return true;
    }
    // Browsers always send Origin on these requests; other clients carry no ambient cookies.
    let Some(origin) = header(header::ORIGIN) else {
        return true;
    };
    let same_host = origin.split_once("://").map(|(_, host)| host) == header(header::HOST);
    same_host || origin == state.config.app_url
}

/// Middleware for protected routes: require a valid session and attach [`CurrentUser`].
pub async fn require_auth(
    State(state): State<AppState>,
    jar: CookieJar,
    mut req: Request,
    next: Next,
) -> AppResult<Response> {
    if !origin_is_allowed(&state, &req) {
        return Err(Error::Forbidden("Cross-origin request rejected".into()));
    }
    let token = jar.get(SESSION_COOKIE).ok_or_else(not_authenticated)?;
    let user = state
        .db
        .get_session_user(token.value())
        .await?
        .ok_or_else(not_authenticated)?;
    req.extensions_mut().insert(CurrentUser {
        id: user.id,
        username: user.username,
        role: user.role,
    });
    Ok(next.run(req).await)
}

// ---- Helpers ----

/// Argon2 is slow on purpose, so it runs outside the async worker threads.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> AppResult<T> {
    tokio::task::spawn_blocking(f)
        .await
        .map_err(|e| Error::Internal(e.to_string()))
}

pub(super) async fn hash_password(password: &str) -> AppResult<String> {
    let password = password.to_string();
    blocking(move || {
        Argon2::default()
            .hash_password(password.as_bytes(), &SaltString::generate(&mut OsRng))
            .map(|hash| hash.to_string())
            .map_err(|e| Error::Internal(e.to_string()))
    })
    .await?
}

async fn password_matches(password: &str, hash: &str) -> AppResult<bool> {
    let (password, hash) = (password.to_string(), hash.to_string());
    blocking(move || {
        PasswordHash::new(&hash).is_ok_and(|hash| {
            Argon2::default()
                .verify_password(password.as_bytes(), &hash)
                .is_ok()
        })
    })
    .await
}

fn build_cookie(
    name: &'static str,
    value: String,
    max_age: Duration,
    IsHttps(secure): IsHttps,
) -> Cookie<'static> {
    Cookie::build((name, value))
        .path("/")
        .http_only(true)
        .secure(secure)
        .same_site(SameSite::Lax)
        .max_age(max_age)
        .build()
}

fn expired_cookie(name: &'static str) -> Cookie<'static> {
    build_cookie(name, String::new(), Duration::ZERO, IsHttps(false))
}

fn totp(secret_base32: &str, username: &str) -> AppResult<TOTP> {
    let secret = Secret::Encoded(secret_base32.to_string())
        .to_bytes()
        .map_err(|e| Error::Internal(format!("Invalid 2FA secret: {e}")))?;
    // The account name must not contain a colon, which separates it from the issuer.
    let account = username.replace(':', "_");
    TOTP::new(
        Algorithm::SHA1,
        6,
        1,
        30,
        secret,
        Some("LightPup".into()),
        account,
    )
    .map_err(|e| Error::Internal(format!("Invalid 2FA setup: {e}")))
}

fn code_matches(totp: &TOTP, code: &str) -> bool {
    let code: String = code.chars().filter(|c| !c.is_whitespace()).collect();
    totp.check_current(&code).unwrap_or(false)
}

async fn current_user_record(state: &AppState, user: &CurrentUser) -> AppResult<User> {
    let user = state.db.get_user_by_id(&user.id).await?;
    user.ok_or_else(not_authenticated)
}

async fn start_session(
    state: &AppState,
    user: &User,
    jar: CookieJar,
    https: IsHttps,
) -> AppResult<(CookieJar, Json<Value>)> {
    let token = Uuid::new_v4().to_string();
    state
        .db
        .create_session(&Uuid::new_v4().to_string(), &user.id, &token)
        .await?;
    let cookie = build_cookie(SESSION_COOKIE, token, Duration::days(30), https);
    let body = json!({ "ok": true, "username": user.username });
    Ok((jar.add(cookie), Json(body)))
}

// ---- Handlers ----

async fn setup_required(State(state): State<AppState>) -> AppResult<Json<Value>> {
    let required = state.db.count_users().await? == 0;
    Ok(Json(json!({ "required": required })))
}

#[derive(Deserialize)]
struct Credentials {
    username: String,
    password: String,
}

/// Create the first user, an admin. Everyone else is added or invited by an admin.
async fn setup(
    State(state): State<AppState>,
    Json(body): Json<Credentials>,
) -> AppResult<(StatusCode, Json<Value>)> {
    if state.db.count_users().await? > 0 {
        return Err(Error::Forbidden(
            "Registration is not allowed. At least one account already exists.".into(),
        ));
    }
    let username = valid_username(&body.username)?;
    validate_password(&body.password)?;
    let hash = hash_password(&body.password).await?;
    let id = Uuid::new_v4().to_string();
    state
        .db
        .create_user(&id, username, &hash, roles::ADMIN)
        .await?;
    Ok((StatusCode::CREATED, Json(json!({ "ok": true }))))
}

async fn login(
    State(state): State<AppState>,
    address: Option<ConnectInfo<SocketAddr>>,
    https: IsHttps,
    jar: CookieJar,
    Json(body): Json<Credentials>,
) -> AppResult<(CookieJar, Json<Value>)> {
    let username = valid_username(&body.username)?;
    // Per address as well, so that a stranger's guesses don't lock out the real user.
    let address = address.map(|ConnectInfo(a)| a.ip().to_string());
    let key = format!("login {} {username}", address.unwrap_or_default());
    state.attempts.begin(&key)?;

    let user = state.db.get_user_by_username(username).await?;
    let matches = match &user {
        Some(user) => password_matches(&body.password, &user.password_hash).await?,
        None => {
            // Take as long as for an existing user, so response times don't reveal who exists.
            hash_password(&body.password).await?;
            false
        }
    };
    let Some(user) = user.filter(|_| matches) else {
        return Err(Error::Unauthorized("Invalid username or password".into()));
    };
    state.attempts.succeeded(&key);

    if user.totp_secret.is_some() {
        let token = Uuid::new_v4().to_string();
        state.db.create_pending_2fa(&token, &user.id).await?;
        let cookie = build_cookie(PENDING_2FA_COOKIE, token, Duration::minutes(5), https);
        return Ok((jar.add(cookie), Json(json!({ "needs_2fa": true }))));
    }
    start_session(&state, &user, jar, https).await
}

#[derive(Deserialize)]
struct Code {
    code: String,
}

async fn verify_2fa(
    State(state): State<AppState>,
    https: IsHttps,
    jar: CookieJar,
    Json(body): Json<Code>,
) -> AppResult<(CookieJar, Json<Value>)> {
    let expired = || Error::Unauthorized("Session expired. Please log in again.".into());
    let token = jar.get(PENDING_2FA_COOKIE).ok_or_else(expired)?;
    let token = token.value().to_string();
    let user_id = state.db.get_pending_2fa_user_id(&token).await?;
    let user = state
        .db
        .get_user_by_id(&user_id.ok_or_else(expired)?)
        .await?;
    let user = user.ok_or_else(expired)?;
    let secret = user.totp_secret.as_deref().ok_or_else(expired)?;

    // Per user: getting here takes the password, and logging in again must not reset the count.
    let key = format!("2fa {}", user.id);
    state.attempts.begin(&key)?;
    if !code_matches(&totp(secret, &user.username)?, &body.code) {
        return Err(Error::Unauthorized("Invalid code".into()));
    }
    state.attempts.succeeded(&key);
    state.db.delete_pending_2fa(&token).await?;
    let jar = jar.add(expired_cookie(PENDING_2FA_COOKIE));
    start_session(&state, &user, jar, https).await
}

async fn logout(
    State(state): State<AppState>,
    jar: CookieJar,
) -> AppResult<(CookieJar, Json<Value>)> {
    if let Some(cookie) = jar.get(SESSION_COOKIE) {
        state.db.delete_session_by_token(cookie.value()).await?;
    }
    let jar = jar.add(expired_cookie(SESSION_COOKIE));
    Ok((jar, Json(json!({ "ok": true }))))
}

async fn me(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    let permissions = state.db.get_user_permissions(&user.id).await?;
    Ok(Json(json!({
        "id": user.id,
        "username": user.username,
        "role": user.role,
        "permissions": permissions,
    })))
}

async fn status_2fa(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    let user = current_user_record(&state, &user).await?;
    Ok(Json(json!({ "enabled": user.totp_secret.is_some() })))
}

fn pending_secret_key(user: &User) -> String {
    format!("pending_totp_secret:{}", user.id)
}

async fn setup_2fa(State(state): State<AppState>, user: CurrentUser) -> AppResult<Json<Value>> {
    let user = current_user_record(&state, &user).await?;
    if user.totp_secret.is_some() {
        return invalid("2FA already enabled");
    }
    let secret = Secret::generate_secret().to_encoded().to_string();
    let uri = totp(&secret, &user.username)?.get_url();
    state
        .db
        .set_setting(&pending_secret_key(&user), &secret)
        .await?;
    Ok(Json(json!({ "secret_base32": secret, "qr_uri": uri })))
}

async fn confirm_2fa(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(body): Json<Code>,
) -> AppResult<Json<Value>> {
    let user = current_user_record(&state, &user).await?;
    if user.totp_secret.is_some() {
        return invalid("2FA already enabled");
    }
    let key = pending_secret_key(&user);
    let Some(secret) = state.db.get_setting(&key).await? else {
        return invalid("Start the 2FA setup first");
    };
    if !code_matches(&totp(&secret, &user.username)?, &body.code) {
        return invalid("Invalid code");
    }
    state.db.set_user_totp(&user.id, Some(&secret)).await?;
    state.db.delete_setting(&key).await?;
    Ok(Json(json!({ "ok": true })))
}

#[derive(Deserialize)]
struct ChangePassword {
    current_password: String,
    new_password: String,
}

/// Also ends the user's other sessions: a changed password should lock out whoever knew the old one.
async fn change_password(
    State(state): State<AppState>,
    user: CurrentUser,
    jar: CookieJar,
    Json(body): Json<ChangePassword>,
) -> AppResult<Json<Value>> {
    let user = current_user_record(&state, &user).await?;
    let key = format!("change-password {}", user.id);
    state.attempts.begin(&key)?;
    if !password_matches(&body.current_password, &user.password_hash).await? {
        return invalid("Current password is incorrect");
    }
    state.attempts.succeeded(&key);
    validate_password(&body.new_password)?;
    let hash = hash_password(&body.new_password).await?;
    state.db.set_user_password(&user.id, &hash).await?;
    let token = jar
        .get(SESSION_COOKIE)
        .map(|c| c.value())
        .unwrap_or_default();
    state.db.delete_other_sessions(&user.id, token).await?;
    Ok(Json(json!({ "ok": true })))
}
