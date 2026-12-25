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
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "INSERT INTO preview_environments (id, application_id, branch, url, status, expires_at, created_at, host_port, container_id) VALUES (?1, ?2, ?3, ?4, 'pending', ?5, ?6, NULL, NULL)",
        )
        .bind(id)
        .bind(app_id)
        .bind(branch)
        .bind(url)
        .bind(expires_at)
        .bind(&now)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_previews(&self, app_id: &str) -> AppResult<Vec<PreviewEnvironment>> {
        let rows = sqlx::query_as::<_, PreviewEnvironment>(
            "SELECT id, application_id, branch, url, status, expires_at, created_at, host_port, container_id FROM preview_environments WHERE application_id = ?1 ORDER BY created_at DESC",
        )
        .bind(app_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows)
    }

    pub async fn get_preview(&self, id: &str) -> AppResult<PreviewEnvironment> {
        sqlx::query_as::<_, PreviewEnvironment>(
            "SELECT id, application_id, branch, url, status, expires_at, created_at, host_port, container_id FROM preview_environments WHERE id = ?1",
        )
        .bind(id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| Error::NotFound(format!("Preview {} not found", id)))
    }

    pub async fn get_preview_by_url(&self, url: &str) -> AppResult<Option<PreviewEnvironment>> {
        let row = sqlx::query_as::<_, PreviewEnvironment>(
            "SELECT id, application_id, branch, url, status, expires_at, created_at, host_port, container_id FROM preview_environments WHERE url = ?1 AND host_port IS NOT NULL",
        )
        .bind(url)
        .fetch_optional(&self.pool)
        .await?;
        Ok(row)
    }

    pub async fn update_preview_container(
        &self,
        id: &str,
        host_port: u16,
        container_id: &str,
        status: &str,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE preview_environments SET host_port = ?1, container_id = ?2, status = ?3 WHERE id = ?4",
        )
        .bind(host_port as i32)
        .bind(container_id)
        .bind(status)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_preview_status(&self, id: &str, status: &str) -> AppResult<()> {
        sqlx::query("UPDATE preview_environments SET status = ?1 WHERE id = ?2")
            .bind(status)
            .bind(id)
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
