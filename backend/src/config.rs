//! Runtime configuration, read once from the environment at startup.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

use crate::api::validate::valid_domain;

const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

#[derive(Debug, Clone)]
pub struct Config {
    /// Address the API, dashboard and proxy listen on (`LIGHTPUP_HOST`, `LIGHTPUP_PORT`).
    pub listen: SocketAddr,
    /// Address for HTTPS; off when not set (`LIGHTPUP_HOST`, `LIGHTPUP_HTTPS_PORT`).
    pub https_listen: Option<SocketAddr>,
    /// Where certificates are requested (`LIGHTPUP_ACME_DIRECTORY`).
    pub acme_directory: String,
    /// CA certificate of a private ACME server (`LIGHTPUP_ACME_ROOT`).
    pub acme_root: Option<PathBuf>,
    /// Database and certificates live here (`LIGHTPUP_DATA_DIR`).
    pub data_dir: PathBuf,
    /// Backups of applications and of the database (`LIGHTPUP_BACKUP_DIR`).
    pub backup_dir: PathBuf,
    /// Built frontend served under `/ui` (`LIGHTPUP_UI_DIR`).
    pub ui_dir: PathBuf,
    /// Public dashboard URL for invite links, OAuth and webhooks (`LIGHTPUP_APP_URL`).
    pub app_url: String,
    /// Previews are served at `<name>.<this domain>` (`LIGHTPUP_PREVIEW_DOMAIN`).
    pub preview_domain: String,
}

impl Config {
    pub fn from_env() -> anyhow::Result<Self> {
        Self::from_vars(|key| std::env::var(key).ok())
    }

    fn from_vars(var: impl Fn(&str) -> Option<String>) -> anyhow::Result<Self> {
        let var = |key: &str| var(key).filter(|v| !v.trim().is_empty());
        let host = match var("LIGHTPUP_HOST") {
            Some(v) => v
                .parse()
                .map_err(|_| anyhow::anyhow!("LIGHTPUP_HOST is not an IP address: {v}"))?,
            None => IpAddr::V4(Ipv4Addr::UNSPECIFIED),
        };
        let port_from = |key: &str| {
            var(key)
                .map(|v| {
                    v.parse::<u16>()
                        .map_err(|_| anyhow::anyhow!("{key} is not a valid port: {v}"))
                })
                .transpose()
        };
        let port = port_from("LIGHTPUP_PORT")?.unwrap_or(3000);
        let data_dir = var("LIGHTPUP_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(default_data_dir);
        Ok(Self {
            backup_dir: var("LIGHTPUP_BACKUP_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| data_dir.join("backups")),
            listen: SocketAddr::new(host, port),
            https_listen: port_from("LIGHTPUP_HTTPS_PORT")?.map(|p| SocketAddr::new(host, p)),
            acme_directory: var("LIGHTPUP_ACME_DIRECTORY")
                .unwrap_or_else(|| LETS_ENCRYPT.to_string()),
            acme_root: var("LIGHTPUP_ACME_ROOT").map(PathBuf::from),
            data_dir,
            ui_dir: var("LIGHTPUP_UI_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(default_ui_dir),
            app_url: var("LIGHTPUP_APP_URL")
                .unwrap_or_else(|| format!("http://localhost:{port}"))
                .trim_end_matches('/')
                .to_string(),
            preview_domain: match var("LIGHTPUP_PREVIEW_DOMAIN") {
                // `*.example.com` is how DNS records write it.
                Some(v) => valid_domain(v.trim().trim_start_matches("*."))
                    .map_err(|e| anyhow::anyhow!("LIGHTPUP_PREVIEW_DOMAIN: {e}"))?,
                None => "preview.localhost".to_string(),
            },
        })
    }

    /// Host name of the dashboard, in lowercase.
    pub fn app_host(&self) -> Option<String> {
        let url = self.app_url.parse::<axum::http::Uri>().ok()?;
        url.host().map(str::to_ascii_lowercase)
    }
}

/// `ui` next to the program, as in a release, else the build in the source tree.
fn default_ui_dir() -> PathBuf {
    let program = std::env::current_exe().ok();
    program
        .and_then(|p| Some(p.parent()?.join("ui")))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| PathBuf::from("../frontend/dist"))
}

fn default_data_dir() -> PathBuf {
    directories::ProjectDirs::from("com", "lightpup", "lightpup")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("data"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_overrides() {
        let config = Config::from_vars(|_| None).unwrap();
        assert_eq!(config.listen.to_string(), "0.0.0.0:3000");
        assert_eq!(config.https_listen, None);

        let config = Config::from_vars(|key| match key {
            "LIGHTPUP_HOST" => Some("127.0.0.1".into()),
            "LIGHTPUP_PORT" => Some("8080".into()),
            "LIGHTPUP_HTTPS_PORT" => Some("8443".into()),
            "LIGHTPUP_DATA_DIR" => Some("/srv/lightpup".into()),
            "LIGHTPUP_APP_URL" => Some("https://paas.example.com/".into()),
            "LIGHTPUP_PREVIEW_DOMAIN" => Some("*.Preview.example.com".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(config.listen.to_string(), "127.0.0.1:8080");
        assert_eq!(config.https_listen.unwrap().to_string(), "127.0.0.1:8443");
        assert_eq!(config.data_dir, PathBuf::from("/srv/lightpup"));
        assert_eq!(config.backup_dir, PathBuf::from("/srv/lightpup/backups"));
        assert_eq!(config.app_url, "https://paas.example.com");
        assert_eq!(config.app_host().unwrap(), "paas.example.com");
        assert_eq!(config.preview_domain, "preview.example.com");
    }

    #[test]
    fn rejects_invalid_port() {
        let result = Config::from_vars(|key| (key == "LIGHTPUP_PORT").then(|| "http".to_string()));
        assert!(result.is_err());
    }
}
