//! Runtime configuration, read once from the environment at startup.

use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::PathBuf;

#[derive(Debug, Clone)]
pub struct Config {
    /// Address the API, dashboard and proxy listen on (`LIGHTPUP_HOST`, `LIGHTPUP_PORT`).
    pub listen: SocketAddr,
    /// Database and certificates live here (`LIGHTPUP_DATA_DIR`).
    pub data_dir: PathBuf,
    /// Built frontend served under `/ui` (`LIGHTPUP_UI_DIR`).
    pub ui_dir: PathBuf,
    /// Public dashboard URL for invite links, OAuth and webhooks (`LIGHTPUP_APP_URL`).
    pub app_url: String,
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
        let port = match var("LIGHTPUP_PORT") {
            Some(v) => v
                .parse()
                .map_err(|_| anyhow::anyhow!("LIGHTPUP_PORT is not a valid port: {v}"))?,
            None => 3000,
        };
        Ok(Self {
            listen: SocketAddr::new(host, port),
            data_dir: var("LIGHTPUP_DATA_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(default_data_dir),
            ui_dir: var("LIGHTPUP_UI_DIR")
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("../frontend/dist")),
            app_url: var("LIGHTPUP_APP_URL")
                .unwrap_or_else(|| format!("http://localhost:{port}"))
                .trim_end_matches('/')
                .to_string(),
        })
    }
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

        let config = Config::from_vars(|key| match key {
            "LIGHTPUP_HOST" => Some("127.0.0.1".into()),
            "LIGHTPUP_PORT" => Some("8080".into()),
            "LIGHTPUP_DATA_DIR" => Some("/srv/lightpup".into()),
            "LIGHTPUP_APP_URL" => Some("https://paas.example.com/".into()),
            _ => None,
        })
        .unwrap();
        assert_eq!(config.listen.to_string(), "127.0.0.1:8080");
        assert_eq!(config.data_dir, PathBuf::from("/srv/lightpup"));
        assert_eq!(config.app_url, "https://paas.example.com");
    }

    #[test]
    fn rejects_invalid_port() {
        let result = Config::from_vars(|key| (key == "LIGHTPUP_PORT").then(|| "http".to_string()));
        assert!(result.is_err());
    }
}
