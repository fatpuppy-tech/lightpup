//! Who may call what, and which secrets must never leave the server.

mod common;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode};
use common::TestApp;
use hmac::Mac;
use serde_json::{json, Value};

#[tokio::test]
async fn anonymous_requests_are_rejected() {
    let app = TestApp::new().await;
    for (method, path) in [
        (Method::GET, "/api/projects"),
        (Method::GET, "/api/dashboard"),
        (Method::GET, "/api/settings/github"),
        (Method::PUT, "/api/settings/github"),
        (Method::GET, "/api/github/webhook-url"),
        (Method::GET, "/api/github/repos"),
        (Method::GET, "/api/ssl/list"),
        (Method::POST, "/api/ssl/upload"),
        (Method::DELETE, "/api/ssl/delete/example.com"),
        (Method::GET, "/auth/github/callback?code=x&state=y"),
    ] {
        let (status, _) = app.call("", method.clone(), path, json!({})).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{method} {path}");
    }
}

#[tokio::test]
async fn certificate_paths_cannot_escape_the_data_dir() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let victim = app.dir.path().join("data/victim");
    std::fs::create_dir_all(&victim).unwrap();
    for domain in ["..%2Fvictim", "..", "%2E%2E"] {
        let path = format!("/api/ssl/delete/{domain}");
        let (status, _) = app.call(&admin, Method::DELETE, &path, Value::Null).await;
        assert_eq!(status, StatusCode::BAD_REQUEST, "{domain}");
    }
    assert!(victim.exists());

    let member = app.user(&admin, "mia", "member").await;
    let (status, _) = app.get(&member, "/api/ssl/list").await;
    assert_eq!(status, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn github_token_and_ssh_keys_are_write_only() {
    let app = TestApp::new().await;
    let admin = app.admin().await;

    let settings = json!({ "token": "ghp_secret", "server_url": "https://paas.test/" });
    let (status, body) = app
        .call(&admin, Method::PUT, "/api/settings/github", settings)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({ "connected": true, "server_url": "https://paas.test" })
    );

    // Saving the URL alone keeps the token; an empty token disconnects.
    let path = "/api/settings/github";
    let (_, body) = app
        .call(
            &admin,
            Method::PUT,
            path,
            json!({ "server_url": "https://b.test" }),
        )
        .await;
    assert_eq!(body["connected"], true);
    let (_, body) = app
        .call(&admin, Method::PUT, path, json!({ "token": "" }))
        .await;
    assert_eq!(body["connected"], false);

    let server = json!({ "name": "s", "address": "10.0.0.1", "ssh_user": "root", "ssh_key_content": "PRIVATE" });
    let (status, body) = app.post(&admin, "/api/servers", server).await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.get("ssh_key_content").is_none());
    let (_, list) = app.get(&admin, "/api/servers").await;
    assert!(!list.to_string().contains("PRIVATE"));
}

#[tokio::test]
async fn members_only_reach_their_own_projects() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let member = app.user(&admin, "mia", "member").await;

    let hidden = app.project(&admin, "hidden").await;
    let hidden_app = app.application(&admin, &hidden, json!({})).await;
    let id = hidden_app["id"].as_str().unwrap();
    app.state
        .db
        .create_deployment("d1", id, "v1")
        .await
        .unwrap();
    app.state
        .db
        .create_scheduled_job("job1", id, "nightly", "0 0 * * *")
        .await
        .unwrap();

    for path in [
        format!("/api/projects/{hidden}"),
        format!("/api/applications/{id}"),
        format!("/api/applications/{id}/deployments"),
        "/api/deployments/d1".to_string(),
        "/api/cron-jobs/job1".to_string(),
    ] {
        let (status, _) = app.get(&member, &path).await;
        assert_eq!(status, StatusCode::FORBIDDEN, "{path}");
    }
    let (status, _) = app
        .call(
            &member,
            Method::DELETE,
            &format!("/api/projects/{hidden}"),
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    let (_, recent) = app.get(&member, "/api/deployments/recent").await;
    assert_eq!(recent, json!([]));
    let (_, dash) = app.get(&member, "/api/dashboard").await;
    assert_eq!(dash["project_count"], 0);
    assert_eq!(dash["recent_deployments"], json!([]));
    let (_, dash) = app.get(&admin, "/api/dashboard").await;
    assert_eq!(dash["deployment_count"], 1);

    // A member can use the project they create.
    let own = app.project(&member, "own").await;
    let (status, _) = app.get(&member, &format!("/api/projects/{own}")).await;
    assert_eq!(status, StatusCode::OK);
    app.application(&member, &own, json!({})).await;
}

#[tokio::test]
async fn writes_from_other_origins_are_rejected() {
    let app = TestApp::new().await;
    let session = app.admin().await;
    let request = |origin: &str| {
        Request::post("/api/projects")
            .header("Host", "paas.test")
            .header("Origin", origin)
            .header("Cookie", &session)
            .header("Content-Type", "application/json")
            .body(Body::from(r#"{"name":"p"}"#))
            .unwrap()
    };
    for (origin, status) in [
        ("https://app.paas.test", StatusCode::FORBIDDEN),
        ("null", StatusCode::FORBIDDEN),
        ("https://paas.test", StatusCode::OK),
        ("http://ui.test", StatusCode::OK), // configured app_url
    ] {
        assert_eq!(app.send(request(origin)).await.status(), status, "{origin}");
    }
}

#[tokio::test]
async fn members_need_permission_for_the_terminal() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let member = app.user(&admin, "mia", "member").await;
    let body = json!({ "name": "local", "address": "localhost" });
    let (_, server) = app.post(&admin, "/api/servers", body).await;
    let id = server["id"].as_str().unwrap();
    let address = common::serve(lightpup::router(app.state.clone())).await;
    let url = format!("http://{address}/api/servers/{id}/terminal/ws");
    let open = |session: String| {
        let request = reqwest::Client::new()
            .get(&url)
            .header("Cookie", session)
            .header("Connection", "Upgrade")
            .header("Upgrade", "websocket")
            .header("Sec-WebSocket-Version", "13")
            .header("Sec-WebSocket-Key", "dGhlIHNhbXBsZSBub25jZQ==");
        async move { request.send().await.unwrap().status().as_u16() }
    };
    assert_eq!(open(admin.clone()).await, 101);
    assert_eq!(open(member.clone()).await, 403);

    let (_, users) = app.get(&admin, "/api/users").await;
    let mut users = users.as_array().unwrap().iter();
    let mia = users.find(|u| u["username"] == "mia").unwrap();
    let path = format!("/api/users/{}/permissions", mia["id"].as_str().unwrap());
    let body = json!({ "permissions": ["terminal"] });
    let (status, _) = app.call(&admin, Method::PUT, &path, body).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(open(member).await, 101);
}

fn push(signature: Option<String>, body: &str) -> Request<Body> {
    let mut req = Request::post("/api/webhooks/github").header("X-GitHub-Event", "push");
    if let Some(signature) = signature {
        req = req.header("X-Hub-Signature-256", signature);
    }
    req.body(Body::from(body.to_string())).unwrap()
}

fn sign(secret: &str, body: &str) -> String {
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    let hex: String = mac
        .finalize()
        .into_bytes()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("sha256={hex}")
}

#[tokio::test]
async fn webhook_requires_a_valid_signature_and_deploys_the_exact_repo() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    // An unreachable local path makes the triggered build fail fast without network access.
    let repo = |name: &str| format!("/nonexistent/github.com/org/{name}");
    let one = app
        .application(
            &admin,
            &project,
            json!({ "repo_url": repo("app"), "repo_branch": "feat/x" }),
        )
        .await;
    let two = app
        .application(
            &admin,
            &project,
            json!({ "repo_url": repo("app2"), "repo_branch": "feat/x", "port": 8090 }),
        )
        .await;
    let secret = "s3cret";
    app.state
        .db
        .set_setting("github_webhook_secret", secret)
        .await
        .unwrap();

    let body =
        json!({ "ref": "refs/heads/feat/x", "repository": { "full_name": "org/app" } }).to_string();
    for signature in [
        None,
        Some("sha256=00".to_string()),
        Some(sign("other", &body)),
    ] {
        let res = app.send(push(signature, &body)).await;
        assert_eq!(res.status(), StatusCode::UNAUTHORIZED);
    }
    let res = app.send(push(Some(sign(secret, &body)), &body)).await;
    assert_eq!(res.status(), StatusCode::OK);

    let deployments = |app_id: Value| {
        let db = app.state.db.clone();
        async move {
            db.get_deployments(app_id.as_str().unwrap())
                .await
                .unwrap()
                .len()
        }
    };
    for _ in 0..50 {
        if deployments(one["id"].clone()).await == 1 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
    assert_eq!(deployments(one["id"].clone()).await, 1);
    assert_eq!(deployments(two["id"].clone()).await, 0);
}
