//! Previews without Docker: access, webhooks and addresses. Builds fail at once, which is fine here.

mod common;

use axum::body::Body;
use axum::http::{header, Method, Request, StatusCode};
use common::TestApp;
use hmac::Mac;
use serde_json::{json, Value};

const SECRET: &str = "s3cret";

async fn webhook(app: &TestApp, event: &str, body: Value) {
    let body = body.to_string();
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(SECRET.as_bytes()).unwrap();
    mac.update(body.as_bytes());
    let bytes = mac.finalize().into_bytes();
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    let req = Request::post("/api/webhooks/github")
        .header("X-GitHub-Event", event)
        .header("X-Hub-Signature-256", format!("sha256={hex}"))
        .body(Body::from(body))
        .unwrap();
    assert_eq!(app.send(req).await.status(), StatusCode::OK);
}

/// An application built from `org/app`; the path makes builds fail without network access.
async fn setup(extra: Value) -> (TestApp, String, String) {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let mut settings = json!({ "repo_url": "/nonexistent/github.com/org/app" });
    settings
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let created = app.application(&admin, &project, settings).await;
    let id = created["id"].as_str().unwrap().to_string();
    let db = &app.state.db;
    db.set_setting("github_webhook_secret", SECRET)
        .await
        .unwrap();
    (app, admin, id)
}

async fn branches(app: &TestApp, id: &str) -> Vec<String> {
    let previews = app.state.db.get_previews(id).await.unwrap();
    previews.into_iter().map(|p| p.branch).collect()
}

fn pull_request(action: &str, number: i64, branch: &str, head_repo: Value) -> Value {
    json!({
        "action": action,
        "number": number,
        "pull_request": { "head": { "ref": branch, "repo": head_repo } },
        "repository": { "full_name": "org/app" },
    })
}

#[tokio::test]
async fn pull_requests_get_previews_only_when_enabled_and_never_from_forks() {
    let own = json!({ "full_name": "Org/App" });
    let (app, admin, id) = setup(json!({})).await;
    let opened = pull_request("opened", 7, "feat/x", own.clone());
    webhook(&app, "pull_request", opened.clone()).await;
    assert!(branches(&app, &id).await.is_empty(), "off by default");

    let path = format!("/api/applications/{id}");
    let on = json!({ "preview_pull_requests": true });
    let (_, body) = app.call(&admin, Method::PUT, &path, on).await;
    assert_eq!(body["preview_pull_requests"], true);
    // Saving other settings does not turn it off.
    let (_, body) = app
        .call(&admin, Method::PUT, &path, json!({ "name": "other" }))
        .await;
    assert_eq!(body["preview_pull_requests"], true);

    for fork in [json!({ "full_name": "stranger/app" }), Value::Null] {
        webhook(
            &app,
            "pull_request",
            pull_request("opened", 8, "evil", fork),
        )
        .await;
    }
    assert!(branches(&app, &id).await.is_empty());

    webhook(&app, "pull_request", opened.clone()).await;
    webhook(&app, "pull_request", opened).await;
    assert_eq!(branches(&app, &id).await, ["feat/x"], "one per branch");
    let preview = &app.state.db.get_previews(&id).await.unwrap()[0];
    assert_eq!(preview.pull_request, Some(7));
    assert!(preview.expires_at.is_some());

    webhook(
        &app,
        "pull_request",
        pull_request("closed", 9, "feat/x", own.clone()),
    )
    .await;
    assert_eq!(branches(&app, &id).await.len(), 1, "another pull request");
    webhook(
        &app,
        "pull_request",
        pull_request("closed", 7, "feat/x", own),
    )
    .await;
    assert!(branches(&app, &id).await.is_empty());
}

#[tokio::test]
async fn pushes_only_touch_the_preview_of_their_branch() {
    let (app, admin, id) = setup(json!({})).await;
    let path = format!("/api/applications/{id}/previews");
    let (status, body) = app.post(&admin, &path, json!({ "branch": " dev " })).await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert_eq!(
        (&body["branch"], &body["status"]),
        (&json!("dev"), &json!("pending"))
    );

    let push = |branch: &str, deleted: bool| {
        json!({ "ref": format!("refs/heads/{branch}"), "deleted": deleted,
                "repository": { "full_name": "org/app" } })
    };
    webhook(&app, "push", push("dev", false)).await;
    webhook(&app, "push", push("other", false)).await;
    webhook(&app, "push", push("other", true)).await;
    assert_eq!(branches(&app, &id).await, ["dev"]);
    let deployments = app.state.db.get_deployments(&id).await.unwrap();
    assert!(deployments.is_empty(), "dev is not the deployed branch");

    webhook(&app, "push", push("dev", true)).await;
    assert!(branches(&app, &id).await.is_empty());
}

#[tokio::test]
async fn previews_and_their_variables_need_the_right_role() {
    let (app, admin, id) = setup(json!({})).await;
    let outsider = app.user(&admin, "eve", "member").await;
    let previews = format!("/api/applications/{id}/previews");
    let env = format!("/api/applications/{id}/preview-env");
    let (_, preview) = app
        .post(&admin, &previews, json!({ "branch": "dev" }))
        .await;
    let one = format!("{previews}/{}", preview["id"].as_str().unwrap());
    for (method, path, body) in [
        (Method::GET, previews.clone(), Value::Null),
        (Method::POST, previews.clone(), json!({ "branch": "x" })),
        (Method::POST, format!("{one}/rebuild"), Value::Null),
        (Method::DELETE, one.clone(), Value::Null),
        (Method::GET, env.clone(), Value::Null),
        (
            Method::POST,
            env.clone(),
            json!({ "key": "A", "value": "1" }),
        ),
    ] {
        let (status, _) = app.call(&outsider, method, &path, body).await;
        assert!(
            [StatusCode::FORBIDDEN, StatusCode::NOT_FOUND].contains(&status),
            "{path}: {status}"
        );
    }

    let var = json!({ "key": "A", "value": "1" });
    assert_eq!(
        app.post(&admin, &env, var.clone()).await.0,
        StatusCode::CREATED
    );
    assert_eq!(app.get(&admin, &env).await.1, json!([var]));
    let normal = format!("/api/applications/{id}/env");
    assert_eq!(app.get(&admin, &normal).await.1, json!([]));

    // Not through another application.
    let (_, info) = app.get(&admin, &format!("/api/applications/{id}")).await;
    let project = info["project_id"].as_str().unwrap();
    let other = app.application(&admin, project, json!({})).await;
    let wrong = one.replace(&id, other["id"].as_str().unwrap());
    let (status, _) = app.call(&admin, Method::DELETE, &wrong, Value::Null).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    // That one has no repository.
    let path = format!(
        "/api/applications/{}/previews",
        other["id"].as_str().unwrap()
    );
    let (status, _) = app.post(&admin, &path, json!({ "branch": "dev" })).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);

    let (status, _) = app.call(&admin, Method::DELETE, &one, Value::Null).await;
    assert_eq!(status, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn unknown_previews_do_not_show_the_dashboard() {
    let app = TestApp::new().await;
    for (host, expected) in [
        ("gone-12345678.preview.test", StatusCode::NOT_FOUND),
        ("preview.test", StatusCode::OK),
        ("notpreview.test", StatusCode::OK),
        ("ui.test", StatusCode::OK),
    ] {
        let req = Request::get("/health")
            .header(header::HOST, host)
            .body(Body::empty())
            .unwrap();
        assert_eq!(app.send(req).await.status(), expected, "{host}");
    }
}
