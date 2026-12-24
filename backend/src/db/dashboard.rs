use crate::AppResult;

use super::rows::application_from_row;
use super::{json_ids, Application, DashboardCounts, Database};

impl Database {
    /// Newest applications, limited to `project_ids` (`None` means all projects).
    pub async fn get_recent_applications(
        &self,
        project_ids: Option<&[String]>,
        limit: u32,
    ) -> AppResult<Vec<Application>> {
        let rows = sqlx::query(
            "SELECT * FROM applications \
             WHERE ?1 IS NULL OR project_id IN (SELECT value FROM json_each(?1)) \
             ORDER BY created_at DESC LIMIT ?2",
        )
        .bind(json_ids(project_ids))
        .bind(limit)
        .fetch_all(&self.pool)
        .await?;
        Ok(rows.into_iter().map(application_from_row).collect())
    }

    /// Totals for the dashboard, limited to `project_ids` (`None` means all projects).
    pub async fn get_dashboard_counts(
        &self,
        project_ids: Option<&[String]>,
    ) -> AppResult<DashboardCounts> {
        Ok(sqlx::query_as(
            "WITH p AS (SELECT id FROM projects WHERE ?1 IS NULL OR id IN (SELECT value FROM json_each(?1))), \
                  a AS (SELECT id, status FROM applications WHERE project_id IN (SELECT id FROM p)) \
             SELECT (SELECT COUNT(*) FROM p) AS project_count, \
                    (SELECT COUNT(*) FROM application_environments WHERE application_id IN (SELECT id FROM a)) AS environment_count, \
                    (SELECT COUNT(*) FROM a) AS application_count, \
                    (SELECT COUNT(*) FROM a WHERE status = 'running') AS running_app_count, \
                    (SELECT COUNT(*) FROM deployments WHERE application_id IN (SELECT id FROM a)) AS deployment_count",
        )
        .bind(json_ids(project_ids))
        .fetch_one(&self.pool)
        .await?)
    }
}
