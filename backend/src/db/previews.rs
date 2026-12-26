use std::collections::HashSet;

use chrono::Utc;

use crate::{AppResult, Error};

use super::{Database, PreviewEnvironment};

impl Database {
    pub async fn create_preview(
        &self,
        id: &str,
        app_id: &str,
        branch: &str,
        url: &str,
        expires_at: Option<&str>,
        pull_request: Option<i64>,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO preview_environments \
             (id, application_id, branch, url, status, expires_at, created_at, pull_request) \
             VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, ?7)",
        )
        .bind(id)
        .bind(app_id)
        .bind(branch)
        .bind(url)
        .bind(expires_at)
        .bind(Utc::now().to_rfc3339())
        .bind(pull_request)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Set a new expiry. A pull request, once known, stays.
    pub async fn renew_preview(
        &self,
        id: &str,
        expires_at: Option<&str>,
        pull_request: Option<i64>,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE preview_environments SET expires_at = ?2, \
             pull_request = COALESCE(?3, pull_request) WHERE id = ?1",
        )
        .bind(id)
        .bind(expires_at)
        .bind(pull_request)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_previews(&self, app_id: &str) -> AppResult<Vec<PreviewEnvironment>> {
        Ok(sqlx::query_as(
            "SELECT * FROM preview_environments WHERE application_id = ?1 ORDER BY created_at DESC",
        )
        .bind(app_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_preview(&self, id: &str) -> AppResult<PreviewEnvironment> {
        sqlx::query_as("SELECT * FROM preview_environments WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| Error::NotFound(format!("Preview {id} not found")))
    }

    /// Host port of the running preview with this host name.
    pub async fn get_preview_port(&self, host: &str) -> AppResult<Option<u16>> {
        Ok(sqlx::query_scalar(
            "SELECT host_port FROM preview_environments WHERE url = ?1 AND host_port IS NOT NULL",
        )
        .bind(host)
        .fetch_optional(&self.pool)
        .await?)
    }

    /// Host names of running previews.
    pub async fn get_preview_hosts(&self) -> AppResult<Vec<String>> {
        Ok(
            sqlx::query_scalar("SELECT url FROM preview_environments WHERE host_port IS NOT NULL")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// `None` when nothing is running.
    pub async fn set_preview_port(&self, id: &str, host_port: Option<u16>) -> AppResult<()> {
        sqlx::query("UPDATE preview_environments SET host_port = ?1 WHERE id = ?2")
            .bind(host_port)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// "pending", "building", "running" or "failed". After a failed build, the container of the
    /// previous one may still be running.
    pub async fn update_preview_status(
        &self,
        id: &str,
        status: &str,
        logs: Option<&str>,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE preview_environments SET status = ?1, logs = COALESCE(?2, logs) WHERE id = ?3",
        )
        .bind(status)
        .bind(logs)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Previews are built inside this process, so no build can still be active when it starts.
    pub async fn fail_interrupted_previews(&self) -> AppResult<()> {
        sqlx::query(
            "UPDATE preview_environments SET status = 'failed', \
             logs = COALESCE(logs, '') || char(10) || 'Interrupted: LightPup was restarted.' \
             WHERE status IN ('pending', 'building')",
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Host ports reserved by previews and applications (both slots), except by `except_app`.
    pub async fn get_used_host_ports(&self, except_app: Option<&str>) -> AppResult<HashSet<u16>> {
        let ports: Vec<u16> = sqlx::query_scalar(
            "SELECT port_primary FROM applications WHERE id IS NOT ?1 \
             UNION SELECT port_staging FROM applications WHERE id IS NOT ?1 \
             UNION SELECT port FROM applications \
                   WHERE build_type = 'docker_compose' AND id IS NOT ?1 \
             UNION SELECT host_port FROM preview_environments WHERE host_port IS NOT NULL",
        )
        .bind(except_app)
        .fetch_all(&self.pool)
        .await?;
        Ok(ports.into_iter().collect())
    }

    pub async fn delete_preview(&self, id: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM preview_environments WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_expired_previews(&self) -> AppResult<Vec<PreviewEnvironment>> {
        Ok(sqlx::query_as(
            "SELECT * FROM preview_environments WHERE expires_at IS NOT NULL AND expires_at < ?1",
        )
        .bind(Utc::now().to_rfc3339())
        .fetch_all(&self.pool)
        .await?)
    }
}
