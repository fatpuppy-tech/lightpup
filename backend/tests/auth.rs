//! Login, sessions and guessing limits.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::json;

#[tokio::test]
async fn password_guessing_is_limited() {
    let app = TestApp::new().await;
    app.admin().await;
    let guess = |name: &'static str, password: &'static str| {
        app.post(
            "",
            "/api/auth/login",
            json!({ "username": name, "password": password }),
        )
    };
    for _ in 0..10 {
        assert_eq!(guess("admin", "wrong").await.0, StatusCode::UNAUTHORIZED);
    }
    // Even the right password has to wait now, but other accounts are not affected.
    let (status, _) = guess("admin", "password123").await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(guess("other", "wrong").await.0, StatusCode::UNAUTHORIZED);
}

#[tokio::test]
async fn changing_the_password_ends_other_sessions() {
    let app = TestApp::new().await;
    let session = app.admin().await;
    let other = app.login("admin").await;
    let change = |current: &str| {
        let body = json!({ "current_password": current, "new_password": "new-password" });
        app.post(&session, "/api/auth/change-password", body)
    };
    // Not 401, which the UI takes for an expired session.
    assert_eq!(change("wrong").await.0, StatusCode::BAD_REQUEST);
    assert_eq!(app.get(&other, "/api/auth/me").await.0, StatusCode::OK);
    assert_eq!(change("password123").await.0, StatusCode::OK);
    assert_eq!(app.get(&session, "/api/auth/me").await.0, StatusCode::OK);
    assert_eq!(
        app.get(&other, "/api/auth/me").await.0,
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn two_factor_login() {
    let app = TestApp::new().await;
    let session = app.admin().await;
    let (_, setup) = app.get(&session, "/api/auth/2fa/setup").await;
    let secret = setup["secret_base32"].as_str().unwrap().to_string();
    let code = || {
        let secret = totp_rs::Secret::Encoded(secret.clone()).to_bytes().unwrap();
        totp_rs::TOTP::new(totp_rs::Algorithm::SHA1, 6, 1, 30, secret, None, "a".into())
            .unwrap()
            .generate_current()
            .unwrap()
    };
    let confirm = "/api/auth/2fa/confirm";
    let (status, _) = app.post(&session, confirm, json!({ "code": "x" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app.post(&session, confirm, json!({ "code": code() })).await;
    assert_eq!(status, StatusCode::OK);

    // The password alone only yields the pending cookie, which opens nothing.
    let pending = app.login("admin").await;
    assert!(pending.starts_with("lp_pending_2fa="));
    let (status, _) = app.get(&pending, "/api/auth/me").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let verify = |code: String| app.post(&pending, "/api/auth/2fa/verify", json!({ "code": code }));
    assert_eq!(verify("x".into()).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(verify(code()).await.0, StatusCode::OK);

    let pending = app.login("admin").await;
    for _ in 0..10 {
        app.post(&pending, "/api/auth/2fa/verify", json!({ "code": "x" }))
            .await;
    }
    let again = app.login("admin").await;
    let (status, _) = app
        .post(&again, "/api/auth/2fa/verify", json!({ "code": code() }))
        .await;
    assert_eq!(status, StatusCode::TOO_MANY_REQUESTS);
}

#[tokio::test]
async fn viewers_need_extra_permissions_to_change_things() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let viewer = app.user(&admin, "vic", "viewer").await;
    let server = json!({ "name": "s", "address": "localhost" });
    let (status, _) = app.post(&viewer, "/api/servers", server.clone()).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, me) = app.get(&viewer, "/api/auth/me").await;
    let path = format!("/api/users/{}/permissions", me["id"].as_str().unwrap());
    let body = json!({ "permissions": ["manage_servers"] });
    let (status, _) = app.call(&admin, Method::PUT, &path, body).await;
    assert_eq!(status, StatusCode::OK);
    let (status, _) = app.post(&viewer, "/api/servers", server).await;
    assert_eq!(status, StatusCode::OK);
}
