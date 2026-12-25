//! Database layer using sqlx (type-safe, async). Pool is shared via `AppState`.
//!
//! This module intentionally stays small; functionality is split into focused
//! submodules (queries + shared row mapping + public domain types).

mod app_environments;
mod applications;
mod auth;
mod dashboard;
mod deployments;
mod env_vars;
mod environments;
pub mod invite_tokens;
mod nodes;
mod previews;
mod project_members;
mod projects;
mod scheduled_jobs;
mod settings;
mod types;
mod user_permissions;

use std::path::Path;

use sqlx::sqlite::{
    SqliteConnectOptions, SqliteConnection, SqliteJournalMode, SqlitePool, SqliteSynchronous,
};
use sqlx::{ConnectOptions, Connection};

use crate::{AppResult, Error};

pub use env_vars::{parse_env_json, EnvVar};
pub use types::{
    Application, ApplicationEnvironment, DashboardCounts, Deployment, Environment, Node,
    PreviewEnvironment, Project, ProjectMember, ProxyApp, RecentDeployment, ScheduledJob, User,
};

/// Primary entry point for DB access. All query methods are implemented across
/// the `db/*` modules via multiple `impl Database { .. }` blocks.
pub struct Database {
    pub pool: SqlitePool,
}

/// Compiled into the binary, so a deployed LightPup does not need the source tree.
static MIGRATIONS: sqlx::migrate::Migrator = sqlx::migrate!("./migrations");

impl Database {
    /// Open (creating if missing) the database file and apply pending migrations.
    pub async fn connect(path: &Path) -> AppResult<Self> {
        let options = SqliteConnectOptions::new()
            .filename(path)
            .create_if_missing(true)
            .journal_mode(SqliteJournalMode::Wal)
            .synchronous(SqliteSynchronous::Normal);
        Self::migrate(&options).await?;
        Ok(Self::new(SqlitePool::connect_with(options).await?))
    }

    /// Migrations run on a dedicated connection with foreign keys off. SQLite can only change
    /// some columns by rebuilding a table, and `DROP TABLE` with foreign keys on would
    /// cascade-delete every row that references it.
    async fn migrate(options: &SqliteConnectOptions) -> AppResult<()> {
        let mut conn: SqliteConnection = options.clone().foreign_keys(false).connect().await?;
        MIGRATIONS
            .run(&mut conn)
            .await
            .map_err(|e| Error::Internal(format!("Database migration failed: {e}")))?;
        let violations = sqlx::query("PRAGMA foreign_key_check")
            .fetch_all(&mut conn)
            .await?;
        if !violations.is_empty() {
            tracing::warn!(
                "Database contains {} row(s) that reference missing records",
                violations.len()
            );
        }
        conn.close().await?;
        Ok(())
    }

    pub fn new(pool: SqlitePool) -> Self {
        Self { pool }
    }
}

/// Encode ids for `column IN (SELECT value FROM json_each(?))`; `None` binds as NULL.
fn json_ids(ids: Option<&[String]>) -> Option<String> {
    ids.map(|ids| serde_json::json!(ids).to_string())
}
