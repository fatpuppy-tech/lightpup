//! Upgrading an existing database must keep its data.

use lightpup::Database;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};
use std::borrow::Cow;

async fn count(db: &Database, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

#[tokio::test]
async fn upgrade_from_environment_based_schema_keeps_child_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lightpup.db");

    // Build a database at schema version 13, before applications moved under projects.
    let pool = SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(&path)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    let mut old = sqlx::migrate!("./migrations");
    old.migrations = Cow::Owned(
        old.migrations
            .iter()
            .filter(|m| m.version <= 13)
            .cloned()
            .collect(),
    );
    old.run(&pool).await.unwrap();
    for sql in [
        "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'P', 't', 't')",
        "INSERT INTO environments (id, project_id, name, created_at) VALUES ('e', 'p', 'staging', 't')",
        "INSERT INTO applications (id, environment_id, name, image, created_at, updated_at) VALUES ('a', 'e', 'app', 'nginx', 't', 't')",
        "INSERT INTO deployments (id, application_id, version, started_at) VALUES ('d', 'a', 'v1', 't')",
        "INSERT INTO application_env (application_id, key, value) VALUES ('a', 'KEY', 'value')",
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    pool.close().await;

    let db = Database::connect(&path).await.unwrap();

    assert_eq!(db.get_application("a").await.unwrap().project_id, "p");
    assert_eq!(db.get_deployments("a").await.unwrap().len(), 1);
    assert_eq!(db.list_application_env("a").await.unwrap().len(), 1);
    assert_eq!(
        db.list_app_environments("a").await.unwrap()[0].name,
        "staging"
    );

    // Deleting the project removes everything that belongs to it.
    db.delete_project("p").await.unwrap();
    for table in [
        "applications",
        "deployments",
        "application_env",
        "application_environments",
    ] {
        assert_eq!(count(&db, table).await, 0, "{table} should be empty");
    }
}

#[tokio::test]
async fn reopening_a_database_is_a_no_op() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lightpup.db");
    let db = Database::connect(&path).await.unwrap();
    db.create_project("p", "P", None).await.unwrap();
    db.pool.close().await;

    let db = Database::connect(&path).await.unwrap();
    assert_eq!(db.get_projects().await.unwrap().len(), 1);
}
