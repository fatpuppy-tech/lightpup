use chrono::Utc;

use crate::{AppResult, Error};

use super::rows::application_from_row;
use super::{Application, Database, ProxyAppRow};

impl Database {
    pub async fn create_application(
        &self,
        id: &str,
        project_id: &str,
        name: &str,
        domain: Option<&str>,
        image: &str,
        port: u16,
        port_staging: u16,
        repo_url: Option<&str>,
        repo_branch: Option<&str>,
        dockerfile_path: Option<&str>,
        dockerfile_content: Option<&str>,
        docker_compose_content: Option<&str>,
        build_type: &str,
        node_id: Option<&str>,
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let mut tx = self.pool.begin().await.map_err(Error::from)?;

        sqlx::query(
            "INSERT INTO applications (id, project_id, name, domain, image, port, port_staging, live_slot, status, created_at, updated_at, repo_url, repo_branch, dockerfile_path, dockerfile_content, docker_compose_content, build_type, node_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, 'primary', 'stopped', ?8, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
        )
        .bind(id)
        .bind(project_id)
        .bind(name)
        .bind(domain)
        .bind(image)
        .bind(port as i32)
        .bind(port_staging as i32)
        .bind(&now)
        .bind(repo_url)
        .bind(repo_branch)
        .bind(dockerfile_path)
        .bind(dockerfile_content)
        .bind(docker_compose_content)
        .bind(build_type)
        .bind(node_id)
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;

        let app_env_id = uuid::Uuid::new_v4().to_string();
        let db_env_vars = "{}".to_string();
        sqlx::query(
            "INSERT INTO application_environments (id, application_id, name, env_vars, is_default, created_at) VALUES (?1, ?2, 'production', ?3, 1, ?4)",
        )
        .bind(&app_env_id)
        .bind(id)
        .bind(&db_env_vars)
        .bind(&now)
        .execute(&mut *tx)
        .await
        .map_err(Error::from)?;

        tx.commit().await.map_err(Error::from)?;
        Ok(())
    }

    pub async fn get_applications(&self, project_id: &str) -> AppResult<Vec<Application>> {
        let rows = sqlx::query("SELECT * FROM applications WHERE project_id = ?1")
            .bind(project_id)
            .fetch_all(&self.pool)
            .await
            .map_err(Error::from)?;
        Ok(rows.into_iter().map(application_from_row).collect())
    }

    pub async fn get_application(&self, id: &str) -> AppResult<Application> {
        let row = sqlx::query("SELECT * FROM applications WHERE id = ?1")
            .bind(id)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::from)?
            .ok_or_else(|| Error::NotFound(format!("Application {} not found", id)))?;
        Ok(application_from_row(row))
    }

    pub async fn get_application_by_domain(&self, domain: &str) -> AppResult<Application> {
        let row = sqlx::query("SELECT * FROM applications WHERE domain = ?1")
            .bind(domain)
            .fetch_optional(&self.pool)
            .await
            .map_err(Error::from)?
            .ok_or_else(|| {
                Error::NotFound(format!("Application for domain {} not found", domain))
            })?;
        Ok(application_from_row(row))
    }

    pub async fn update_application(
        &self,
        id: &str,
        name: Option<&str>,
        image: Option<&str>,
        port: Option<u16>,
        domain: Option<&str>,
        repo_url: Option<&str>,
        repo_branch: Option<&str>,
        dockerfile_path: Option<&str>,
        dockerfile_content: Option<&str>,
        docker_compose_content: Option<&str>,
        build_type: Option<&str>,
        node_id: Option<Option<&str>>,
        health_path: Option<Option<&str>>,
        health_timeout_secs: Option<Option<i32>>,
    ) -> AppResult<()> {
        let now = Utc::now().to_rfc3339();
        let update_node_id = i32::from(node_id.is_some());
        let node_id_value = node_id.and_then(|x| x);
        let update_health = i32::from(health_path.is_some());
        let update_timeout = i32::from(health_timeout_secs.is_some());
        sqlx::query(
            "UPDATE applications SET name = COALESCE(?1, name), image = COALESCE(?2, image), port = COALESCE(?3, port), domain = COALESCE(?4, domain), repo_url = COALESCE(?5, repo_url), repo_branch = COALESCE(?6, repo_branch), dockerfile_path = COALESCE(?7, dockerfile_path), dockerfile_content = COALESCE(?8, dockerfile_content), docker_compose_content = COALESCE(?9, docker_compose_content), build_type = COALESCE(?10, build_type), node_id = CASE WHEN ?11 THEN ?12 ELSE node_id END, health_path = CASE WHEN ?13 THEN ?14 ELSE health_path END, health_timeout_secs = CASE WHEN ?15 THEN ?16 ELSE health_timeout_secs END, updated_at = ?17 WHERE id = ?18",
        )
        .bind(name)
        .bind(image)
        .bind(port.map(i32::from))
        .bind(domain)
        .bind(repo_url)
        .bind(repo_branch)
        .bind(dockerfile_path)
        .bind(dockerfile_content)
        .bind(docker_compose_content)
        .bind(build_type)
        .bind(update_node_id)
        .bind(node_id_value)
        .bind(update_health)
        .bind(health_path.and_then(|x| x))
        .bind(update_timeout)
        .bind(health_timeout_secs.and_then(|x| x))
        .bind(&now)
        .bind(id)
        .execute(&self.pool)
        .await
        .map_err(Error::from)?;
        Ok(())
    }

    pub async fn delete_application(&self, id: &str) -> AppResult<()> {
        sqlx::query("DELETE FROM applications WHERE id = ?1")
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::from)?;
        Ok(())
    }

    pub async fn set_application_status(&self, id: &str, status: &str) -> AppResult<()> {
        sqlx::query("UPDATE applications SET status = ?1 WHERE id = ?2")
            .bind(status)
            .bind(id)
            .execute(&self.pool)
            .await
            .map_err(Error::from)?;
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
        .await
        .map_err(Error::from)?;
        Ok(())
    }

    /// List applications with env/project names for proxy dashboard.
    pub async fn get_proxy_apps(&self) -> AppResult<Vec<ProxyAppRow>> {
        let rows = sqlx::query_as::<_, ProxyAppRow>(
            "SELECT a.id, a.name, a.domain, a.port, a.status, ae.name AS environment_name, p.name AS project_name \
             FROM applications a \
             JOIN projects p ON a.project_id = p.id \
             LEFT JOIN application_environments ae ON a.id = ae.application_id AND ae.is_default = 1 \
             ORDER BY a.created_at DESC LIMIT 100",
        )
        .fetch_all(&self.pool)
        .await
        .map_err(Error::from)?;
        Ok(rows)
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
