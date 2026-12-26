use sqlx::FromRow;

// ---- Public domain types (serde for API) ----

#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct Project {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Default, serde::Serialize, FromRow)]
pub struct Application {
    pub id: String,
    pub project_id: String,
    pub name: String,
    pub domain: Option<String>,
    pub image: String,
    /// Port the app listens on inside its container (for Compose apps: the published host port).
    pub port: u16,
    /// Host ports of the two blue-green slots. See [`Application::live_port`].
    pub port_primary: u16,
    pub port_staging: u16,
    /// Which slot receives traffic: "primary" or "secondary".
    pub live_slot: String,
    pub status: String,
    pub created_at: String,
    pub updated_at: String,
    pub repo_url: Option<String>,
    pub repo_branch: Option<String>,
    pub dockerfile_path: Option<String>,
    pub dockerfile_content: Option<String>,
    pub docker_compose_content: Option<String>,
    /// "static" (prebuilt image), "docker", "docker_compose" or "railpack".
    pub build_type: String,
    /// Server (node) to deploy to. None = first active server or local Docker.
    #[serde(rename = "server_id")]
    pub node_id: Option<String>,
    pub live_deployment_id: Option<String>,
    /// Checked before traffic moves to a new container, e.g. "/health". None = no check.
    pub health_path: Option<String>,
    pub health_timeout_secs: Option<u32>,
    /// One `name:/path/in/container` per line.
    pub volumes: Option<String>,
    /// An admin allowed the Compose file to reach outside its containers.
    pub compose_host_access: bool,
    /// Managed database started next to the app: "postgres", "mysql" or "mariadb".
    pub database_kind: Option<String>,
    /// When to back up automatically (cron expression). None = off.
    pub backup_schedule: Option<String>,
    /// How many automatic backups to keep.
    pub backup_keep: u32,
    /// Create a preview for every pull request on GitHub.
    pub preview_pull_requests: bool,
}

impl Application {
    pub fn is_compose(&self) -> bool {
        self.build_type == "docker_compose"
    }

    /// Branch that is deployed.
    pub fn branch(&self) -> &str {
        let branch = self.repo_branch.as_deref();
        branch.filter(|b| !b.is_empty()).unwrap_or("main")
    }

    /// Host port the proxy forwards to.
    pub fn live_port(&self) -> u16 {
        if self.is_compose() {
            self.port
        } else if self.live_slot == "secondary" {
            self.port_staging
        } else {
            self.port_primary
        }
    }
}

#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct Deployment {
    pub id: String,
    pub application_id: String,
    pub version: String,
    pub status: String,
    /// Exact image that was run, for releasing this version again.
    pub image: Option<String>,
    pub logs: Option<String>,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct PreviewEnvironment {
    pub id: String,
    pub application_id: String,
    pub branch: String,
    pub url: String,
    pub status: String,
    pub expires_at: Option<String>,
    pub created_at: String,
    /// Host port of its container. None while nothing is running.
    pub host_port: Option<u16>,
    /// Of the last build.
    pub logs: Option<String>,
    /// Number of the GitHub pull request that created it.
    pub pull_request: Option<i64>,
}

#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct ScheduledJob {
    pub id: String,
    pub application_id: String,
    pub name: String,
    pub cron_expression: String,
    pub enabled: i32,
    pub last_run_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct Backup {
    pub id: String,
    pub application_id: String,
    /// "manual", "scheduled" or "before_restore"
    pub kind: String,
    /// "running", "success" or "failed"
    pub status: String,
    pub error: Option<String>,
    pub size: i64,
    pub created_at: String,
    pub finished_at: Option<String>,
    /// Of the last restore: "running", "success" or "failed"
    pub restore_status: Option<String>,
    pub restore_error: Option<String>,
    pub restored_at: Option<String>,
    /// Of the copy in S3-compatible storage: "uploading", "stored" or "failed"
    pub remote_status: Option<String>,
    pub remote_error: Option<String>,
}

/// An application as listed on the proxy overview.
#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct ProxyApp {
    pub id: String,
    pub name: String,
    pub domain: Option<String>,
    pub port: u16,
    pub status: String,
    pub project_name: String,
}

/// A deployment with the application it belongs to, without its logs.
#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct RecentDeployment {
    pub id: String,
    pub application_id: String,
    pub application_name: String,
    pub application_domain: Option<String>,
    pub version: String,
    pub status: String,
    pub started_at: String,
    pub finished_at: Option<String>,
}

#[derive(Debug, Clone, Default, serde::Serialize, FromRow)]
pub struct Node {
    pub id: String,
    pub name: String,
    pub address: String,
    pub ssh_user: Option<String>,
    pub ssh_key_path: Option<String>,
    /// Private key; write-only over the API.
    #[serde(skip_serializing)]
    pub ssh_key_content: Option<String>,
    pub is_active: bool,
    pub created_at: String,
}

#[derive(Debug, Clone, FromRow)]
pub struct User {
    pub id: String,
    pub username: String,
    pub password_hash: String,
    pub totp_secret: Option<String>,
    pub role: String,
    pub created_at: String,
}

#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct DashboardCounts {
    pub project_count: i64,
    pub application_count: i64,
    pub running_app_count: i64,
    pub deployment_count: i64,
}

/// A user's membership of a project.
#[derive(Debug, Clone, serde::Serialize, FromRow)]
pub struct ProjectMember {
    pub user_id: String,
    pub username: String,
    pub role: String,
}
