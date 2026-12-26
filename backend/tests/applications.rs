//! Creating and changing applications.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::{json, Value};

#[tokio::test]
async fn updates_change_only_what_is_sent_and_null_clears() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let settings =
        json!({ "domain": "App.Test", "health_path": "/health", "health_timeout_secs": 7 });
    let created = app.application(&admin, &project, settings).await;
    assert_eq!(created["domain"], "app.test");
    assert_eq!(created["health_path"], "/health");
    assert_eq!(created["health_timeout_secs"], 7);

    let path = format!("/api/applications/{}", created["id"].as_str().unwrap());
    let patch = |body: Value| app.call(&admin, Method::PUT, &path, body);
    let (_, updated) = patch(json!({ "name": "renamed" })).await;
    assert_eq!(updated["name"], "renamed");
    assert_eq!(updated["domain"], "app.test");
    let (_, updated) = patch(json!({ "domain": null, "health_path": "" })).await;
    assert_eq!(updated["domain"], Value::Null);
    assert_eq!(updated["health_path"], Value::Null);
    assert_eq!(updated["health_timeout_secs"], 7);

    for bad in [
        json!({ "domain": "a b" }),
        json!({ "port": 0 }),
        json!({ "image": "" }),
        json!({ "build_type": "docker_compose" }),
        json!({ "volumes": "/etc:/etc" }),
    ] {
        assert_eq!(patch(bad.clone()).await.0, StatusCode::BAD_REQUEST, "{bad}");
    }
}

#[tokio::test]
async fn the_dashboard_lists_recent_applications() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let created = app.application(&admin, &project, json!({})).await;
    let (status, list) = app.get(&admin, "/api/applications").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list, json!([created]));
}

#[tokio::test]
async fn domains_and_host_ports_are_unique() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    // Same container port: the host ports are picked by LightPup.
    let a = app
        .application(&admin, &project, json!({ "domain": "a.test" }))
        .await;
    let b = app.application(&admin, &project, json!({})).await;
    let ports: std::collections::HashSet<_> = [&a, &b]
        .iter()
        .flat_map(|app| [app["port_primary"].as_u64(), app["port_staging"].as_u64()])
        .collect();
    assert_eq!(ports.len(), 4);

    let path = format!("/api/applications/{}", b["id"].as_str().unwrap());
    let body = json!({ "domain": "A.test" });
    let (status, _) = app.call(&admin, Method::PATCH, &path, body).await;
    assert_eq!(status, StatusCode::CONFLICT);
}

#[tokio::test]
async fn a_database_adds_connection_variables() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let created = app
        .application(
            &admin,
            &project,
            json!({
                "db_preset_id": "mysql",
                "env": { "database__connection__host": "${DB_HOST}", "OTHER": "${HOME}" }
            }),
        )
        .await;
    assert_eq!(created["database_kind"], "mysql");
    let id = created["id"].as_str().unwrap();
    let env = app
        .state
        .db
        .get_deploy_env(&app.state.db.get_application(id).await.unwrap())
        .await
        .unwrap();
    assert_eq!(env["DB_HOST"], format!("lightpup-db-{id}"));
    assert_eq!(env["database__connection__host"], env["DB_HOST"]);
    assert_eq!(env["OTHER"], "${HOME}");
}

#[tokio::test]
async fn cron_expressions_are_checked() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let created = app.application(&admin, &project, json!({})).await;
    let path = format!(
        "/api/applications/{}/cron-jobs",
        created["id"].as_str().unwrap()
    );
    let job = |expression: &str| json!({ "name": "nightly", "cron_expression": expression });
    let (status, _) = app.post(&admin, &path, job("every day")).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let (status, _) = app.post(&admin, &path, job("0 3 * * 1")).await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn only_admins_allow_a_compose_file_to_access_the_server() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let mia = app.user(&admin, "mia", "member").await;
    let project = app.project(&mia, "p").await;
    let file = json!({ "build_type": "docker_compose", "docker_compose_content": "services: {}" });
    let created = app.application(&mia, &project, file).await;
    assert_eq!(created["compose_host_access"], false);
    let path = format!("/api/applications/{}", created["id"].as_str().unwrap());
    let put = |session: &str, body: Value| {
        let (app, path, session) = (&app, &path, session.to_string());
        async move {
            let (status, body) = app.call(&session, Method::PUT, path, body).await;
            (status.as_u16(), body["compose_host_access"].clone())
        }
    };
    let allow = json!({ "compose_host_access": true });
    assert_eq!(put(&mia, allow.clone()).await.0, 403);
    assert_eq!(put(&admin, allow.clone()).await, (200, json!(true)));
    // Other changes keep the approval, a different file ends it.
    let rename = json!({ "name": "x", "compose_host_access": true });
    assert_eq!(put(&mia, rename).await, (200, json!(true)));
    let edit = |content: &str| json!({ "docker_compose_content": content });
    assert_eq!(put(&admin, edit("a: 1")).await, (200, json!(true)));
    assert_eq!(put(&mia, edit("a: 2")).await, (200, json!(false)));
}
