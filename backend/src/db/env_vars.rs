use std::collections::BTreeMap;

use crate::{AppResult, Error};

use super::{Application, Database};

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EnvVar {
    pub key: String,
    pub value: String,
}

impl Database {
    pub async fn list_project_env(&self, project_id: &str) -> AppResult<Vec<EnvVar>> {
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT key, value FROM project_env WHERE project_id = ?1 ORDER BY key",
        )
        .bind(project_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(key, value)| EnvVar { key, value })
            .collect())
    }

    pub async fn set_project_env(&self, project_id: &str, key: &str, value: &str) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO project_env (project_id, key, value) VALUES (?1, ?2, ?3) \
             ON CONFLICT(project_id, key) DO UPDATE SET value = excluded.value",
        )
        .bind(project_id)
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_project_env(&self, project_id: &str, key: &str) -> AppResult<()> {
        let r = sqlx::query("DELETE FROM project_env WHERE project_id = ?1 AND key = ?2")
            .bind(project_id)
            .bind(key)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(Error::NotFound(format!("project env key {}", key)));
        }
        Ok(())
    }

    pub async fn list_application_env(&self, application_id: &str) -> AppResult<Vec<EnvVar>> {
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT key, value FROM application_env WHERE application_id = ?1 ORDER BY key",
        )
        .bind(application_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(key, value)| EnvVar { key, value })
            .collect())
    }

    pub async fn set_application_env(
        &self,
        application_id: &str,
        key: &str,
        value: &str,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO application_env (application_id, key, value) VALUES (?1, ?2, ?3) \
             ON CONFLICT(application_id, key) DO UPDATE SET value = excluded.value",
        )
        .bind(application_id)
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_application_env(&self, application_id: &str, key: &str) -> AppResult<()> {
        let r = sqlx::query("DELETE FROM application_env WHERE application_id = ?1 AND key = ?2")
            .bind(application_id)
            .bind(key)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(Error::NotFound(format!("application env key {}", key)));
        }
        Ok(())
    }

    /// Variables that only the application's previews get.
    pub async fn list_preview_env(&self, application_id: &str) -> AppResult<Vec<EnvVar>> {
        let rows = sqlx::query_as::<_, (String, String)>(
            "SELECT key, value FROM preview_env WHERE application_id = ?1 ORDER BY key",
        )
        .bind(application_id)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .map(|(key, value)| EnvVar { key, value })
            .collect())
    }

    pub async fn set_preview_env(
        &self,
        application_id: &str,
        key: &str,
        value: &str,
    ) -> AppResult<()> {
        sqlx::query(
            "INSERT INTO preview_env (application_id, key, value) VALUES (?1, ?2, ?3) \
             ON CONFLICT(application_id, key) DO UPDATE SET value = excluded.value",
        )
        .bind(application_id)
        .bind(key)
        .bind(value)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn delete_preview_env(&self, application_id: &str, key: &str) -> AppResult<()> {
        let r = sqlx::query("DELETE FROM preview_env WHERE application_id = ?1 AND key = ?2")
            .bind(application_id)
            .bind(key)
            .execute(&self.pool)
            .await?;
        if r.rows_affected() == 0 {
            return Err(Error::NotFound(format!("preview env key {key}")));
        }
        Ok(())
    }

    /// Environment of a deployed container, sorted by name. The application's variables win over
    /// the project's.
    pub async fn get_deploy_env(&self, app: &Application) -> AppResult<BTreeMap<String, String>> {
        let mut env = BTreeMap::new();
        for var in self.list_project_env(&app.project_id).await? {
            env.insert(var.key, var.value);
        }
        for var in self.list_application_env(&app.id).await? {
            env.insert(var.key, var.value);
        }
        Ok(env)
    }
}
