//! Request types with more than local interest.

use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer};

/// Tells "absent" (`None`) from "null" (`Some(None)`).
fn nullable<'de, T, D>(deserializer: D) -> Result<Option<Option<T>>, D::Error>
where
    T: Deserialize<'de>,
    D: Deserializer<'de>,
{
    Option::deserialize(deserializer).map(Some)
}

/// Application settings. Absent fields are left alone; null clears an optional one.
#[derive(Deserialize)]
pub struct ApplicationPatch {
    pub name: Option<String>,
    pub image: Option<String>,
    /// Port the application listens on inside its container.
    pub port: Option<u16>,
    /// "static", "docker", "docker_compose" or "railpack".
    pub build_type: Option<String>,
    #[serde(default, deserialize_with = "nullable")]
    pub domain: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    pub repo_url: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    pub repo_branch: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    pub dockerfile_path: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    pub dockerfile_content: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    pub docker_compose_content: Option<Option<String>>,
    /// Server to deploy to. Null: the first active one, or local Docker.
    #[serde(default, deserialize_with = "nullable")]
    pub server_id: Option<Option<String>>,
    /// Checked before traffic moves to a new container, e.g. "/health".
    #[serde(default, deserialize_with = "nullable")]
    pub health_path: Option<Option<String>>,
    #[serde(default, deserialize_with = "nullable")]
    pub health_timeout_secs: Option<Option<u32>>,
    /// One `name:/path/in/container` per line.
    #[serde(default, deserialize_with = "nullable")]
    pub volumes: Option<Option<String>>,
    /// Admins only.
    pub compose_host_access: Option<bool>,
    /// Create a preview for every pull request on GitHub.
    pub preview_pull_requests: Option<bool>,
}

#[derive(Deserialize)]
pub struct CreateApplicationRequest {
    #[serde(flatten)]
    pub settings: ApplicationPatch,
    /// Start a database next to the application: "postgres", "mysql" or "mariadb".
    pub db_preset_id: Option<String>,
    /// Defaults to the application's name.
    pub db_name: Option<String>,
    /// Initial variables. With a database, values may contain `${DB_HOST}`, `${DB_PASSWORD}` etc.
    #[serde(default)]
    pub env: BTreeMap<String, String>,
}
