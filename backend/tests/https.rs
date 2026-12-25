//! The HTTPS listener, with an uploaded certificate.

mod common;

use std::net::{SocketAddr, TcpListener};

use axum::http::{HeaderMap, Method, StatusCode, Uri};
use axum::{routing::any, Router};
use common::{serve, TestApp};
use serde_json::{json, Value};

const DOMAIN: &str = "app.example.com";

fn certificate(domain: &str) -> (String, String) {
    let new = rcgen::generate_simple_self_signed([domain.to_string()]).unwrap();
    (new.cert.pem(), new.key_pair.serialize_pem())
}

async fn upload(app: &TestApp, session: &str, domain: &str) -> (String, (StatusCode, Value)) {
    let (cert, key) = certificate(DOMAIN);
    let body = json!({ "domain": domain, "cert_pem": cert, "key_pem": key });
    (cert, app.post(session, "/api/ssl/upload", body).await)
}

#[tokio::test]
async fn an_application_is_served_over_https() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    app.application(&admin, &project, json!({ "domain": DOMAIN }))
        .await;

    // The application reports what it receives.
    let report = |uri: Uri, h: HeaderMap| async move {
        let get = |name: &str| h.get(name).map_or("-", |v| v.to_str().unwrap()).to_string();
        format!("{uri} {} {}", get("host"), get("x-forwarded-proto"))
    };
    let port = serve(Router::new().fallback(any(report))).await.port();
    sqlx::query("UPDATE applications SET port_primary = ?1")
        .bind(port)
        .execute(&app.state.db.pool)
        .await
        .unwrap();

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address: SocketAddr = listener.local_addr().unwrap();
    let handle = axum_server::Handle::new();
    tokio::spawn(lightpup::tls::serve(app.state.clone(), listener, handle));

    // The certificate is picked up without a restart, and chosen by domain.
    let (cert, (status, body)) = upload(&app, &admin, DOMAIN).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    let client = reqwest::Client::builder()
        .add_root_certificate(reqwest::Certificate::from_pem(cert.as_bytes()).unwrap())
        .resolve(DOMAIN, address)
        .resolve("other.example.com", address)
        .build()
        .unwrap();
    let url = format!("https://{DOMAIN}:{}/x?y=1", address.port());
    // A client cannot claim to use another scheme.
    let request = client.get(url).header("x-forwarded-proto", "http");
    let text = request.send().await.unwrap().text().await.unwrap();
    assert_eq!(text, format!("/x?y=1 {DOMAIN}:{} https", address.port()));
    let other = format!("https://other.example.com:{}/", address.port());
    assert!(client.get(other).send().await.is_err());
}

#[tokio::test]
async fn http_redirects_once_there_is_a_certificate() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let get = |headers: &[(&str, &str)]| {
        let mut request = axum::http::Request::get("/health?a=1").header("host", DOMAIN);
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        app.send(request.body(axum::body::Body::empty()).unwrap())
    };
    assert_eq!(get(&[]).await.status(), StatusCode::OK);
    upload(&app, &admin, DOMAIN).await;
    let response = get(&[]).await;
    assert_eq!(response.status(), StatusCode::TEMPORARY_REDIRECT);
    let expected = format!("https://{DOMAIN}/health?a=1");
    assert_eq!(response.headers()["location"], expected.as_str());
    // A proxy in front already did HTTPS.
    let response = get(&[("x-forwarded-proto", "https")]).await;
    assert_eq!(response.status(), StatusCode::OK);
}

#[tokio::test]
async fn certificates_are_listed_and_deleted_by_admins() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let member = app.user(&admin, "mia", "member").await;
    let project = app.project(&admin, "p").await;
    for domain in [DOMAIN, "nas.local"] {
        app.application(&admin, &project, json!({ "domain": domain }))
            .await;
    }
    let (status, _) = app.get(&member, "/api/ssl/list").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    // Only the public domain needs one.
    let (_, body) = app.get(&admin, "/api/ssl/list").await;
    let missing = json!({ "domain": DOMAIN, "expires_at": null, "automatic": true, "error": null });
    assert_eq!(
        body,
        json!({ "https": true, "certificates": [missing.clone()] })
    );

    let (_, (status, body)) = upload(&app, &admin, "wrong.example.com").await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{body}");
    let (_, (_, body)) = upload(&app, &admin, DOMAIN).await;
    assert_eq!(body["certificates"][0]["automatic"], false);

    let path = format!("/api/ssl/delete/{DOMAIN}");
    let (status, body) = app.call(&admin, Method::DELETE, &path, Value::Null).await;
    assert_eq!(
        (status, &body["certificates"][0]),
        (StatusCode::OK, &missing)
    );

    // The test authority does not exist, so the reason is reported.
    let body = json!({ "domain": DOMAIN });
    let (status, _) = app.post(&admin, "/api/ssl/provision", body).await;
    assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
    let (_, body) = app.get(&admin, "/api/ssl/list").await;
    assert!(body["certificates"][0]["error"].is_string(), "{body}");
    let body = json!({ "domain": "nas.local" });
    let (status, _) = app.post(&admin, "/api/ssl/provision", body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
}
