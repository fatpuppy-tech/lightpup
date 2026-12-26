//! Upgrading an existing database must keep its data.

use lightpup::Database;
use sqlx::sqlite::{SqliteConnectOptions, SqlitePool};
use std::borrow::Cow;
use std::path::Path;

async fn count(db: &Database, table: &str) -> i64 {
    sqlx::query_scalar(&format!("SELECT COUNT(*) FROM {table}"))
        .fetch_one(&db.pool)
        .await
        .unwrap()
}

async fn database_at_version(path: &Path, version: i64) -> SqlitePool {
    let pool = SqlitePool::connect_with(
        SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true),
    )
    .await
    .unwrap();
    let mut old = sqlx::migrate!("./migrations");
    old.migrations = Cow::Owned(
        old.migrations
            .iter()
            .filter(|m| m.version <= version)
            .cloned()
            .collect(),
    );
    old.run(&pool).await.unwrap();
    pool
}

#[tokio::test]
async fn upgrade_from_environment_based_schema_keeps_child_rows() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lightpup.db");

    // Before applications moved under projects.
    let pool = database_at_version(&path, 13).await;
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

    // Deleting the project removes everything that belongs to it.
    db.delete_project("p").await.unwrap();
    for table in ["applications", "deployments", "application_env"] {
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

#[tokio::test]
async fn variables_of_the_default_environment_move_to_the_application() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lightpup.db");
    let pool = database_at_version(&path, 15).await;
    for sql in [
        "INSERT INTO projects (id, name, created_at, updated_at) VALUES ('p', 'P', 't', 't')",
        "INSERT INTO applications (id, project_id, name, image, port_primary, port_staging, created_at, updated_at) \
         VALUES ('a', 'p', 'app', 'nginx', 1, 2, 't', 't'), ('b', 'p', 'app', 'nginx', 3, 4, 't', 't')",
        "INSERT INTO application_env VALUES ('a', 'KEEP', 'app'), ('a', 'BOTH', 'app')",
        r#"INSERT INTO application_environments (id, application_id, name, env_vars, is_default, created_at) VALUES
           ('1', 'a', 'production', '{"BOTH":"env","N":5,"T":true}', 1, 't'),
           ('2', 'a', 'staging', '{"UNUSED":"x"}', 0, 't'),
           ('3', 'b', 'production', 'not json', 1, 't')"#,
    ] {
        sqlx::query(sql).execute(&pool).await.unwrap();
    }
    pool.close().await;

    let db = Database::connect(&path).await.unwrap();
    let env = db.list_application_env("a").await.unwrap();
    let env: Vec<_> = env.iter().map(|v| (&*v.key, &*v.value)).collect();
    let expected = [("BOTH", "env"), ("KEEP", "app"), ("N", "5"), ("T", "true")];
    assert_eq!(env, expected);
    assert!(db.list_application_env("b").await.unwrap().is_empty());
}
