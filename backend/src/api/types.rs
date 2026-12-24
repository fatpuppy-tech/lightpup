//! Shared request and response types for API handlers.

use serde::Deserialize;
use serde::Serialize;

#[derive(Deserialize)]
pub struct CreateProjectRequest {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Deserialize)]
pub struct AddProjectMemberRequest {
    pub user_id: String,
    /// member | viewer (project-level role)
    pub role: Option<String>,
}

#[derive(Deserialize)]
pub struct CreateEnvironmentRequest {
    pub name: String,
    pub is_production: bool,
}

#[derive(Deserialize)]
pub struct CreateApplicationRequest {
    pub name: String,
    pub domain: Option<String>,
    pub image: String,
    pub port: u16,
    pub port_staging: Option<u16>,
    pub repo_url: Option<String>,
    pub repo_branch: Option<String>,
    pub dockerfile_path: Option<String>,
    pub dockerfile_content: Option<String>,
    pub docker_compose_content: Option<String>,
    /// Build pack / strategy: "static", "docker", "docker_compose", "railpack".
    pub build_type: Option<String>,
    /// Server (node) id to deploy to. None = first active remote or local Docker.
    pub server_id: Option<String>,
    /// Database preset ID (mysql, mariadb, postgres)
    pub db_preset_id: Option<String>,
    /// Database name
    pub db_name: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateApplicationRequest {
    pub name: Option<String>,
    pub image: Option<String>,
    pub port: Option<u16>,
    pub domain: Option<String>,
    pub repo_url: Option<String>,
    pub repo_branch: Option<String>,
    pub dockerfile_path: Option<String>,
    pub dockerfile_content: Option<String>,
    pub docker_compose_content: Option<String>,
    pub build_type: Option<String>,
    /// If present (including null), update deploy target. Omit to leave unchanged.
    pub server_id: Option<Option<String>>,
    /// Health check path for blue-green deploy, e.g. "/health". Default "health".
    pub health_path: Option<Option<String>>,
    /// Health check timeout in seconds. Default 5.
    pub health_timeout_secs: Option<Option<i32>>,
}

#[derive(Deserialize)]
pub struct DeployRequest {
    pub version: String,
}

#[derive(Deserialize)]
pub struct ReleaseRequest {
    pub deployment_id: String,
}

#[derive(Deserialize)]
pub struct CreateCronJobRequest {
    pub name: String,
    pub cron_expression: String,
}

#[derive(Deserialize)]
pub struct UpdateCronJobRequest {
    pub name: Option<String>,
    pub cron_expression: Option<String>,
    pub enabled: Option<bool>,
}

#[derive(Deserialize)]
pub struct CreateUserRequest {
    pub username: String,
    pub password: String,
    /// admin | member | viewer
    pub role: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateUserRequest {
    /// admin | member | viewer
    pub role: Option<String>,
}

#[derive(Deserialize)]
pub struct SetUserPermissionsRequest {
    /// List of permission keys, e.g. ["terminal", "manage_servers"]
    pub permissions: Option<Vec<String>>,
}

#[derive(Deserialize)]
pub struct CreateInviteRequest {
    pub username: String,
    /// admin | member | viewer
    pub role: Option<String>,
    /// Optional: send invite email if SMTP configured
    pub email: Option<String>,
    /// Expiry in days (default 7)
    pub expires_in_days: Option<u32>,
}

#[derive(Deserialize)]
pub struct AcceptInviteRequest {
    pub password: String,
}

#[derive(Deserialize)]
pub struct SetEnvVarRequest {
    pub key: String,
    pub value: String,
}

#[derive(Serialize)]
pub struct EnvVarResponse {
    pub key: String,
    pub value: String,
}

#[derive(Deserialize)]
pub struct CreatePreviewRequest {
    pub branch: String,
    pub expires_in_days: Option<i64>,
}

#[derive(Serialize)]
pub struct DashboardDeployment {
    pub id: String,
    pub application_id: String,
    pub application_name: String,
    pub application_domain: Option<String>,
    pub version: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Serialize)]
pub struct DashboardResponse {
    #[serde(flatten)]
    pub counts: crate::db::DashboardCounts,
    pub recent_deployments: Vec<DashboardDeployment>,
}

impl From<(crate::db::Deployment, String, Option<String>)> for DashboardDeployment {
    fn from((d, app_name, app_domain): (crate::db::Deployment, String, Option<String>)) -> Self {
        Self {
            id: d.id,
            application_id: d.application_id,
            application_name: app_name,
            application_domain: app_domain,
            version: d.version,
            status: d.status,
            started_at: d.started_at,
            finished_at: d.finished_at,
        }
    }
}

#[derive(Serialize)]
pub struct ProxyAppSummary {
    pub id: String,
    pub name: String,
    pub project_name: String,
    pub environment_name: String,
    pub domain: Option<String>,
    pub port: u16,
    pub status: String,
}

#[derive(Deserialize)]
pub struct CreateServerRequest {
    pub name: String,
    pub address: String,
    pub is_active: Option<bool>,
    pub ssh_user: Option<String>,
    pub ssh_key_path: Option<String>,
    pub ssh_key_content: Option<String>,
}

#[derive(Deserialize)]
pub struct UpdateServerRequest {
    pub name: Option<String>,
    pub address: Option<String>,
    pub is_active: Option<bool>,
    pub ssh_user: Option<String>,
    pub ssh_key_path: Option<String>,
    pub ssh_key_content: Option<String>,
}

/// Predefined server commands for package and Docker management.
#[derive(Deserialize)]
#[serde(rename_all = "snake_case")]
pub struct RunServerCommandRequest {
    /// One of: apt_update, apt_upgrade, apt_list_upgradable, docker_prune
    pub action: String,
    /// Optional sudo password for apt commands. Sent only with the request, not logged or stored.
    #[serde(default)]
    pub sudo_password: Option<String>,
}

#[derive(Serialize)]
pub struct RunServerCommandResponse {
    pub output: String,
    pub exit_code: i32,
}

#[derive(Deserialize)]
pub struct ProvisionRequest {
    pub domain: String,
    pub email: Option<String>,
}

#[derive(Deserialize)]
pub struct UploadCertificateRequest {
    pub domain: String,
    pub cert_pem: String,
    pub key_pem: String,
}
