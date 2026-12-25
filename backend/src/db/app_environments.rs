use crate::{AppResult, Error};

use super::{ApplicationEnvironment, Database};

impl Database {
    pub async fn list_app_environments(
        &self,
        application_id: &str,
    ) -> AppResult<Vec<ApplicationEnvironment>> {
        Ok(sqlx::query_as(
            "SELECT * FROM application_environments WHERE application_id = ?1 \
             ORDER BY is_default DESC, name",
        )
        .bind(application_id)
        .fetch_all(&self.pool)
        .await?)
    }

    pub async fn get_app_environment(
        &self,
        application_id: &str,
        env_id: &str,
    ) -> AppResult<ApplicationEnvironment> {
        sqlx::query_as(
            "SELECT * FROM application_environments WHERE id = ?1 AND application_id = ?2",
        )
        .bind(env_id)
        .bind(application_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| Error::NotFound(format!("Environment {env_id} not found")))
    }

    pub async fn create_app_environment(
        &self,
        id: &str,
        application_id: &str,
        name: &str,
        env_vars: &str,
        is_default: bool,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO application_environments (id, application_id, name, env_vars, is_default, created_at) 
             VALUES (?1, ?2, ?3, ?4, ?5, datetime('now'))",
        )
        .bind(id)
        .bind(application_id)
        .bind(name)
        .bind(env_vars)
        .bind(if is_default { 1 } else { 0 })
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn update_app_environment(
        &self,
        id: &str,
        name: &str,
        env_vars: &str,
    ) -> AppResult<()> {
        sqlx::query("UPDATE application_environments SET name = ?2, env_vars = ?3 WHERE id = ?1")
            .bind(id)
            .bind(name)
            .bind(env_vars)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn delete_app_environment(&self, id: &str) -> AppResult<()> {
        let r = sqlx::query("DELETE FROM application_environments WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(Error::NotFound(format!("app environment {}", id)));
        }
        Ok(())
    }

    pub async fn set_default_app_environment(
        &self,
        application_id: &str,
        env_id: &str,
    ) -> AppResult<()> {
        let mut tx = self.pool.begin().await?;

        sqlx::query("UPDATE application_environments SET is_default = 0 WHERE application_id = ?1")
            .bind(application_id)
            .execute(&mut *tx)
            .await?;

        sqlx::query("UPDATE application_environments SET is_default = 1 WHERE id = ?1")
            .bind(env_id)
            .execute(&mut *tx)
            .await?;

        tx.commit().await?;
        Ok(())
    }
}
