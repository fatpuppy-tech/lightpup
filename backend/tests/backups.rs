//! Backups without Docker: settings, access and cleanup. The copying itself needs containers.

mod common;

use axum::http::{Method, StatusCode};
use common::TestApp;
use serde_json::{json, Value};

/// A finished backup with one file.
async fn finished(app: &TestApp, app_id: &str, id: &str, kind: &str) {
    app.state.db.create_backup(id, app_id, kind).await.unwrap();
    let dir = app.state.config.backup_dir.join(app_id).join(id);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("database.sql.gz"), "dump").unwrap();
    app.state
        .db
        .finish_backup(id, None, 4, false)
        .await
        .unwrap();
}

#[tokio::test]
async fn files_are_only_for_editors_of_the_application() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let a = app.application(&admin, &project, json!({})).await;
    let b = app.application(&admin, &project, json!({})).await;
    let (a, b) = (a["id"].as_str().unwrap(), b["id"].as_str().unwrap());
    finished(&app, a, "one", "manual").await;

    let viewer = app.user(&admin, "vic", "viewer").await;
    let (_, users) = app.get(&admin, "/api/users").await;
    let mut users = users.as_array().unwrap().iter();
    let vic = users.find(|u| u["username"] == "vic").unwrap();
    let body = json!({ "user_id": vic["id"], "role": "viewer" });
    app.post(&admin, &format!("/api/projects/{project}/members"), body)
        .await;

    let list = format!("/api/applications/{a}/backups");
    let file = format!("{list}/one/files/database.sql.gz");
    let (status, body) = app.get(&viewer, &list).await;
    assert_eq!(status, StatusCode::OK);
    let files = json!([{ "name": "database.sql.gz", "size": 4 }]);
    assert_eq!(body["backups"][0]["files"], files);
    assert_eq!(app.get(&viewer, &file).await.0, StatusCode::FORBIDDEN);
    let restore = format!("{list}/one/restore");
    let (status, _) = app.post(&viewer, &restore, Value::Null).await;
    assert_eq!(status, StatusCode::FORBIDDEN);

    assert_eq!(app.get(&admin, &file).await.0, StatusCode::OK);
    for path in [
        format!("{list}/one/files/..%2F..%2F..%2Fdata%2Flightpup.db"),
        format!("{list}/one/files/other"),
        format!("/api/applications/{b}/backups/one/files/database.sql.gz"),
    ] {
        assert_eq!(
            app.get(&admin, &path).await.0,
            StatusCode::NOT_FOUND,
            "{path}"
        );
    }

    let dir = app.state.config.backup_dir.join(a).join("one");
    let path = format!("{list}/one");
    let (status, _) = app.call(&admin, Method::DELETE, &path, Value::Null).await;
    assert_eq!((status, dir.exists()), (StatusCode::NO_CONTENT, false));
}

#[tokio::test]
async fn settings_are_checked() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let created = app.application(&admin, &project, json!({})).await;
    let path = format!(
        "/api/applications/{}/backups/settings",
        created["id"].as_str().unwrap()
    );
    for (body, expected) in [
        (
            json!({ "schedule": "0 3 * * *", "keep": 5 }),
            StatusCode::OK,
        ),
        (
            json!({ "schedule": "never", "keep": 5 }),
            StatusCode::BAD_REQUEST,
        ),
        (
            json!({ "schedule": "0 3 * * *", "keep": 0 }),
            StatusCode::BAD_REQUEST,
        ),
        (json!({ "schedule": null, "keep": 9 }), StatusCode::OK),
    ] {
        let (status, reply) = app.call(&admin, Method::PUT, &path, body.clone()).await;
        assert_eq!(status, expected, "{body}");
        if status == StatusCode::OK {
            assert_eq!(
                (&reply["schedule"], &reply["keep"]),
                (&body["schedule"], &body["keep"])
            );
        }
    }
}

#[tokio::test]
async fn failures_and_manual_backups_do_not_count_against_the_limit() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let project = app.project(&admin, "p").await;
    let created = app.application(&admin, &project, json!({})).await;
    let id = created["id"].as_str().unwrap();
    let db = &app.state.db;
    for n in 0..4 {
        finished(&app, id, &format!("s{n}"), "scheduled").await;
        finished(&app, id, &format!("m{n}"), "manual").await;
        let failed = format!("f{n}");
        db.create_backup(&failed, id, "scheduled").await.unwrap();
        db.finish_backup(&failed, Some("boom"), 0, true)
            .await
            .unwrap();
    }
    let surplus = db.get_surplus_backups(id, 2).await.unwrap();
    let mut surplus: Vec<_> = surplus.iter().map(|b| b.id.as_str()).collect();
    surplus.sort();
    assert_eq!(surplus, ["f0", "f1", "s0", "s1"]);
}

#[tokio::test]
async fn the_own_database_is_copied_once_a_day() {
    let app = TestApp::new().await;
    app.admin().await;
    let dir = app.state.config.backup_dir.join("lightpup");
    let start = chrono::DateTime::from_timestamp(1_800_000_000, 0).unwrap();
    for hours in (0..24 * 10).step_by(12) {
        let now = start + chrono::Duration::hours(hours);
        lightpup::backup::own_database(&app.state, now)
            .await
            .unwrap();
    }
    let copies: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
    assert_eq!(copies.len(), 7);
    let copy = lightpup::Database::connect(&copies[0].path())
        .await
        .unwrap();
    assert_eq!(copy.count_users().await.unwrap(), 1);
}

#[tokio::test]
async fn storage_settings_are_for_admins_and_hide_the_secret() {
    let app = TestApp::new().await;
    let admin = app.admin().await;
    let member = app.user(&admin, "mia", "member").await;
    let path = "/api/settings/backup-storage";
    assert_eq!(app.get(&member, path).await.0, StatusCode::FORBIDDEN);
    // Nothing listens there, so it is not saved.
    let body = json!({ "endpoint": "http://127.0.0.1:1", "bucket": "b", "access_key": "a", "secret_key": "s3cret" });
    let (status, reply) = app.call(&admin, Method::PUT, path, body).await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert!(!reply.to_string().contains("Signature"), "{reply}");
    let config = lightpup::backup::storage::StorageConfig {
        endpoint: "https://s3.example.com".into(),
        region: "eu".into(),
        bucket: "b".into(),
        prefix: String::new(),
        access_key: "a".into(),
        secret_key: "s3cret".into(),
    };
    config.save(&app.state.db).await.unwrap();
    let (_, reply) = app.get(&admin, path).await;
    assert_eq!(
        (&reply["configured"], &reply["region"]),
        (&json!(true), &json!("eu"))
    );
    assert!(!reply.to_string().contains("s3cret"));
}
