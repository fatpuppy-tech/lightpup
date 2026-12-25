use chrono::Utc;

use crate::{AppResult, Error};

use super::{json_ids, Application, Database, ProxyApp};

impl Database {
    /// Insert an application together with its default environment.
    pub async fn create_application(&self, app: &Application) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let mut tx = self.pool.begin().await?;
        sqlx::query(
            "INSERT INTO applications (id, project_id, name, domain, image, port, port_primary, \
             port_staging, repo_url, repo_branch, dockerfile_path, dockerfile_content, \
             docker_compose_content, build_type, node_id, health_path, health_timeout_secs, \
             volumes, database_kind, created_at, updated_at) \
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, \
             ?18, ?19, ?20, ?20)",
        )
        .bind(&app.id)
        .bind(&app.project_id)
        .bind(&app.name)
        .bind(&app.domain)
        .bind(&app.image)
        .bind(app.port)
        .bind(app.port_primary)
        .bind(app.port_staging)
        .bind(&app.repo_url)
        .bind(&app.repo_branch)
        .bind(&app.dockerfile_path)
        .bind(&app.dockerfile_content)
        .bind(&app.docker_compose_content)
        .bind(&app.build_type)
        .bind(&app.node_id)
        .bind(&app.health_path)
        .bind(app.health_timeout_secs)
        .bind(&app.volumes)
        .bind(&app.database_kind)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        sqlx::query(
            "INSERT INTO application_environments (id, application_id, name, is_default, created_at) \
             VALUES (?1, ?2, 'production', 1, ?3)",
        )
        .bind(uuid::Uuid::new_v4().to_string())
        .bind(&app.id)
        .bind(&now)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    /// Save the user-editable fields. Slot, status and live deployment have their own setters.
    pub async fn update_application(&self, app: &Application) -> AppResult<()> {
        sqlx::query(
            "UPDATE applications SET name = ?2, domain = ?3, image = ?4, port = ?5, repo_url = ?6, \
             repo_branch = ?7, dockerfile_path = ?8, dockerfile_content = ?9, \
             docker_compose_content = ?10, build_type = ?11, node_id = ?12, health_path = ?13, \
             health_timeout_secs = ?14, volumes = ?15, updated_at = ?16 WHERE id = ?1",
        )
        .bind(&app.id)
        .bind(&app.name)
        .bind(&app.domain)
        .bind(&app.image)
        .bind(app.port)
        .bind(&app.repo_url)
        .bind(&app.repo_branch)
        .bind(&app.dockerfile_path)
        .bind(&app.dockerfile_content)
        .bind(&app.docker_compose_content)
        .bind(&app.build_type)
        .bind(&app.node_id)
        .bind(&app.health_path)
        .bind(app.health_timeout_secs)
        .bind(&app.volumes)
        .bind(Utc::now().to_rfc3339())
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn get_applications(&self, project_id: &str) -> AppResult<Vec<Application>> {
        Ok(
            sqlx::query_as("SELECT * FROM applications WHERE project_id = ?1 ORDER BY created_at")
                .bind(project_id)
                .fetch_all(&self.pool)
                .await?,
        )
    }

    pub async fn get_application(&self, id: &str) -> AppResult<Application> {
        sqlx::query_as("SELECT * FROM applications WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await?
            .ok_or_else(|| Error::NotFound(format!("Application {id} not found")))
    }

    pub async fn get_application_by_domain(&self, domain: &str) -> AppResult<Option<Application>> {
        Ok(
            sqlx::query_as("SELECT * FROM applications WHERE domain = ?1 COLLATE NOCASE")
                .bind(domain)
                .fetch_optional(&self.pool)
                .await?,
        )
    }

    pub async fn delete_application(&self, id: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM applications WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    pub async fn set_application_status(&self, id: &str, status: &str) -> AppResult<()> {
        sqlx::query("UPDATE applications SET status = ?1 WHERE id = ?2")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Set which slot is live (primary or secondary) and optionally which deployment is live.
    pub async fn set_live_slot(
        &self,
        id: &str,
        live_slot: &str,
        live_deployment_id: Option<&str>,
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        sqlx::query(
            "UPDATE applications SET live_slot = ?1, live_deployment_id = ?2, updated_at = ?3 WHERE id = ?4",
        )
        .bind(live_slot)
        .bind(live_deployment_id)
        .bind(&now)
        .bind(id)
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    /// Change the host port of a slot ("primary" or "secondary").
    pub async fn set_slot_port(&self, id: &str, slot: &str, port: u16) -> AppResult<()> {
        let sql = if slot == "secondary" {
            "UPDATE applications SET port_staging = ?1 WHERE id = ?2"
        } else {
            "UPDATE applications SET port_primary = ?1 WHERE id = ?2"
        };
        sqlx::query(sql)
            .bind(port)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Mark a deployment live on targets without blue-green slots.
    pub async fn set_live_deployment(&self, id: &str, deployment_id: &str) -> AppResult<()> {
        sqlx::query("UPDATE applications SET live_deployment_id = ?1 WHERE id = ?2")
            .bind(deployment_id)
            .bind(id)
            .execute(&self.pool)
            .await?;
        Ok(())
    }

    /// Applications for the proxy overview, limited to `project_ids` (`None` means all projects).
    pub async fn get_proxy_apps(&self, project_ids: Option<&[String]>) -> AppResult<Vec<ProxyApp>> {
        Ok(sqlx::query_as(
            "SELECT a.id, a.name, a.domain, a.port, a.status, p.name AS project_name, \
                    COALESCE(e.name, '') AS environment_name \
             FROM applications a \
             JOIN projects p ON a.project_id = p.id \
             LEFT JOIN application_environments e ON a.id = e.application_id AND e.is_default = 1 \
             WHERE ?1 IS NULL OR a.project_id IN (SELECT value FROM json_each(?1)) \
             ORDER BY a.created_at DESC LIMIT 100",
        )
        .bind(json_ids(project_ids))
        .fetch_all(&self.pool)
        .await?)
    }

    /// Applications built from `repo` (`owner/name`) at `branch`.
    pub async fn find_app_ids_by_repo(&self, repo: &str, branch: &str) -> AppResult<Vec<String>> {
        let rows: Vec<(String, String)> = sqlx::query_as(
            "SELECT id, repo_url FROM applications \
             WHERE repo_url IS NOT NULL AND COALESCE(NULLIF(repo_branch, ''), 'main') = ?1",
        )
        .bind(branch)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows
            .into_iter()
            .filter(|(_, url)| github_repo_name(url).eq_ignore_ascii_case(repo))
            .map(|(id, _)| id)
            .collect())
    }
}

/// `owner/name` from any way a GitHub repository can be written.
fn github_repo_name(url: &str) -> &str {
    let url = url.trim().trim_end_matches('/');
    let url = url.strip_suffix(".git").unwrap_or(url);
    match url.find("github.com") {
        Some(i) => url[i + "github.com".len()..].trim_start_matches(['/', ':']),
        None => url,
    }
}

#[cfg(test)]
mod tests {
    use super::github_repo_name;

    #[test]
    fn normalizes_github_urls() {
        for url in [
            "org/app",
            "https://github.com/org/app",
            "https://github.com/org/app.git",
            "https://token@github.com/org/app/",
            "git@github.com:org/app.git",
        ] {
            assert_eq!(github_repo_name(url), "org/app", "{url}");
        }
        assert_ne!(github_repo_name("https://github.com/org/app2"), "org/app");
    }
}
