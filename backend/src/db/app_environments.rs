use crate::{AppResult, Error};

use super::Database;

impl Database {
    pub async fn list_app_environments(
        &self,
        application_id: &str,
    ) -> AppResult<Vec<super::types::ApplicationEnvironment>> {
        let rows = sqlx::query_as::<_, (String, String, String, String, i32, String)>(
            "SELECT id, application_id, name, env_vars, is_default, created_at 
             FROM application_environments 
             WHERE application_id = ?1 
             ORDER BY is_default DESC, name",
        )
        .bind(application_id)
        .fetch_all(&self.pool)
        .await
        .map_err(Error::from)?;

        Ok(rows
            .into_iter()
            .map(
                |(id, application_id, name, env_vars, is_default, created_at)| {
                    super::types::ApplicationEnvironment {
                        id,
                        application_id,
                        name,
                        env_vars,
                        is_default: is_default != 0,
                        created_at,
                    }
                },
            )
            .collect())
    }

    pub async fn get_app_environment(
        &self,
        application_id: &str,
        env_id: &str,
    ) -> AppResult<super::types::ApplicationEnvironment> {
        let row = sqlx::query_as::<_, (String, String, String, String, i32, String)>(
            "SELECT id, application_id, name, env_vars, is_default, created_at 
             FROM application_environments 
             WHERE id = ?1 AND application_id = ?2",
        )
        .bind(env_id)
        .bind(application_id)
        .fetch_optional(&self.pool)
        .await?
        .ok_or_else(|| Error::NotFound(format!("Environment {} not found", env_id)))?;

        Ok(super::types::ApplicationEnvironment {
            id: row.0,
            application_id: row.1,
            name: row.2,
            env_vars: row.3,
            is_default: row.4 != 0,
            created_at: row.5,
        })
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
        .await
        .map_err(Error::from)?;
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
            .await
            .map_err(Error::from)?;
        Ok(())
    }

    pub async fn delete_app_environment(&self, id: &str) -> AppResult<()> {
        let r = sqlx::query("DELETE FROM application_environments WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::from)?;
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
        let mut tx = self.pool.begin().await.map_err(Error::from)?;

        sqlx::query("UPDATE application_environments SET is_default = 0 WHERE application_id = ?1")
            .bind(application_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::from)?;

        sqlx::query("UPDATE application_environments SET is_default = 1 WHERE id = ?1")
            .bind(env_id)
            .execute(&mut *tx)
            .await
            .map_err(Error::from)?;

        tx.commit().await.map_err(Error::from)?;
        Ok(())
    }

    pub async fn update_default_app_env_vars(
        &self,
        application_id: &str,
        env_vars: &str,
    ) -> AppResult<()> {
        sqlx::query(
            "UPDATE application_environments SET env_vars = ?2 WHERE application_id = ?1 AND is_default = 1",
        )
        .bind(application_id)
        .bind(env_vars)
        .execute(&self.pool)
        .await
        .map_err(Error::from)?;
        Ok(())
    }
}
