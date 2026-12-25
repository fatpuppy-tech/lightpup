use std::path::Path;

use chrono::Utc;

use super::{Application, Backup, Database};
use crate::{AppResult, Error};

impl Database {
    pub async fn create_backup(&self, id: &str, app_id: &str, kind: &str) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO backups (id, application_id, kind, status, created_at) \
             VALUES (?1, ?2, ?3, 'running', ?4)",
        )
        .bind(id)
        .bind(app_id)
        .bind(kind)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_backup(&self, id: &str) -> AppResult<Backup> {
        sqlx::query_as("SELECT * FROM backups WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| Error::NotFound(format!("Backup {id} not found")))
    }

    /// Newest first.
    pub async fn get_backups(&self, app_id: &str) -> AppResult<Vec<Backup>> {
        Ok(sqlx::query_as(
            "SELECT * FROM backups WHERE application_id = ?1 ORDER BY created_at DESC",
        )
        .bind(app_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_unfinished_backups(&self) -> AppResult<Vec<Backup>> {
        Ok(sqlx::query_as(
            "SELECT * FROM backups WHERE status = 'running' OR restore_status = 'running'",
        )
        .fetch_all(&self.pool)
        .await?)
    }

    /// Automatic backups older than the newest `keep` of the same kind and result, so that failures
    /// never push out good backups.
    pub async fn get_surplus_backups(&self, app_id: &str, keep: u32) -> AppResult<Vec<Backup>> {
        Ok(sqlx::query_as(
            "SELECT * FROM (SELECT *, ROW_NUMBER() OVER \
                 (PARTITION BY kind, status ORDER BY created_at DESC) AS position \
                 FROM backups WHERE application_id = ?1) \
             WHERE position > ?2 AND kind <> 'manual' AND status <> 'running' \
                 AND restore_status IS NOT 'running'",
        )
        .bind(app_id)
        .bind(keep)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn finish_backup(&self, id: &str, error: Option<&str>, size: u64) -> AppResult<()> {
        let status = if error.is_some() { "failed" } else { "success" };
        sqlx::query(
            "UPDATE backups SET status = ?2, error = ?3, size = ?4, finished_at = ?5 WHERE id = ?1",
        )
        .bind(id)
        .bind(status)
        .bind(error)
        .bind(size as i64)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Returns false if a restore of this backup is running already.
    pub async fn begin_restore(&self, id: &str) -> AppResult<bool> {
        let result = sqlx::query(
            "UPDATE backups SET restore_status = 'running', restore_error = NULL \
             WHERE id = ?1 AND restore_status IS NOT 'running'",
        )
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(result.rows_affected() == 1)
    }

    pub async fn finish_restore(&self, id: &str, error: Option<&str>) -> AppResult<()> {
        let status = if error.is_some() { "failed" } else { "success" };
        sqlx::query(
            "UPDATE backups SET restore_status = ?2, restore_error = ?3, restored_at = ?4 \
             WHERE id = ?1",
        )
        .bind(id)
        .bind(status)
        .bind(error)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_backup(&self, id: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM backups WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_backup_settings(
        &self,
        app_id: &str,
        schedule: Option<&str>,
        keep: u32,
    ) -> AppResult<()> {
        sqlx::query("UPDATE applications SET backup_schedule = ?2, backup_keep = ?3 WHERE id = ?1")
            .bind(app_id)
            .bind(schedule)
            .bind(keep)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn get_applications_with_backup_schedule(&self) -> AppResult<Vec<Application>> {
        Ok(
            sqlx::query_as("SELECT * FROM applications WHERE backup_schedule IS NOT NULL")
                .fetch_all(&self.pool)
                .await?,
        )
    }

    /// Write a consistent copy of the whole database to a new file.
    pub async fn copy_to(&self, path: &Path) -> AppResult<()> {
        sqlx::query("VACUUM INTO ?1")
            .bind(path.to_string_lossy())
            .execute(&self.pool)
            .await?;
        Ok(())
    }
}
