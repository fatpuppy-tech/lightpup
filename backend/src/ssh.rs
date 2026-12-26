//! Remote servers, reached with the system `ssh` client.

use std::io::Write;
use std::path::PathBuf;

use tempfile::NamedTempFile;

use crate::db::Node;
use crate::{AppResult, AppState, Error};

/// Whether commands for this server run over SSH rather than on this machine.
pub fn is_remote(node: &Node) -> bool {
    let address = node.address.trim();
    if address.eq_ignore_ascii_case("localhost") || address == "127.0.0.1" {
        return false;
    }
    node.ssh_user.is_some() || address.starts_with("ssh ") || address.contains('@')
}

/// Quote a value for a POSIX shell.
pub fn shell_quote(value: &str) -> String {
    format!("'{}'", value.replace('\'', r"'\''"))
}

pub struct SshTarget {
    destination: String,
    port: Option<u16>,
    key_path: Option<PathBuf>,
    known_hosts: PathBuf,
    /// Pasted keys are written to a private file that is deleted with this value.
    _key_file: Option<NamedTempFile>,
}

impl SshTarget {
    pub fn new(state: &AppState, node: &Node) -> AppResult<Self> {
        let (destination, port) = destination(node)?;
        let non_empty = |v: &Option<String>| v.clone().filter(|v| !v.trim().is_empty());
        let mut key_file = None;
        let key_path = if let Some(path) = non_empty(&node.ssh_key_path) {
            Some(PathBuf::from(path))
        } else if let Some(content) = non_empty(&node.ssh_key_content) {
            // NamedTempFile creates the file with mode 0600, which ssh insists on.
            let mut file = NamedTempFile::new()?;
            // ssh rejects keys without a trailing newline, which pasting tends to lose.
            writeln!(file, "{}", content.replace("\r\n", "\n").trim())?;
            let path = file.path().to_path_buf();
            key_file = Some(file);
            Some(path)
        } else {
            None
        };
        Ok(Self {
            destination,
            port,
            key_path,
            known_hosts: state.config.data_dir.join("known_hosts"),
            _key_file: key_file,
        })
    }

    pub fn destination(&self) -> &str {
        &self.destination
    }

    /// Arguments for `ssh`, up to and including the destination.
    ///
    /// A server's host key is trusted on first use and must not change afterwards.
    pub fn args(&self, interactive: bool) -> Vec<String> {
        let mut args = vec![
            "-o".into(),
            "StrictHostKeyChecking=accept-new".into(),
            "-o".into(),
            format!("UserKnownHostsFile={}", self.known_hosts.display()),
            "-o".into(),
            "ConnectTimeout=15".into(),
        ];
        if interactive {
            args.push("-tt".into());
        } else {
            args.extend(["-o".into(), "BatchMode=yes".into()]);
        }
        if let Some(port) = self.port {
            args.extend(["-p".into(), port.to_string()]);
        }
        if let Some(key) = &self.key_path {
            args.extend(["-i".into(), key.display().to_string()]);
        }
        args.extend(["--".into(), self.destination.clone()]);
        args
    }

    pub fn command(&self) -> tokio::process::Command {
        let mut command = tokio::process::Command::new("ssh");
        command.args(self.args(false));
        command
    }
}

/// `user@host` and optional port from addresses like `host`, `user@host:2222` or `ssh user@host`.
fn destination(node: &Node) -> AppResult<(String, Option<u16>)> {
    let address = node.address.trim();
    let address = address.strip_prefix("ssh ").unwrap_or(address).trim();
    let (address, port) = match address.rsplit_once(':') {
        Some((host, port)) if !host.contains(':') => match port.parse() {
            Ok(port) => (host, Some(port)),
            Err(_) => return Err(Error::InvalidInput(format!("Invalid SSH port: {port}"))),
        },
        _ => (address, None),
    };
    if address.is_empty() || address.contains(char::is_whitespace) {
        return Err(Error::InvalidInput(format!(
            "Invalid server address: {}",
            node.address
        )));
    }
    Ok(match node.ssh_user.as_deref().map(str::trim) {
        Some(user) if !user.is_empty() && !address.contains('@') => {
            (format!("{user}@{address}"), port)
        }
        _ => (address.to_string(), port),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(address: &str, user: Option<&str>) -> Node {
        Node {
            id: "n".into(),
            name: "n".into(),
            address: address.into(),
            ssh_user: user.map(Into::into),
            ssh_key_path: None,
            ssh_key_content: None,
            is_active: true,
            created_at: String::new(),
        }
    }

    #[test]
    fn parses_destinations() {
        let parse = |a, u| destination(&node(a, u)).unwrap();
        assert_eq!(
            parse("10.0.0.1", Some("root")),
            ("root@10.0.0.1".into(), None)
        );
        assert_eq!(
            parse("ssh me@host:2222", None),
            ("me@host".into(), Some(2222))
        );
        assert_eq!(parse("me@host", Some("root")), ("me@host".into(), None));
        assert!(destination(&node("host -oProxyCommand=x", None)).is_err());
        assert!(destination(&node("host:abc", None)).is_err());
    }

    #[test]
    fn tells_local_from_remote() {
        assert!(!is_remote(&node("localhost", Some("me"))));
        assert!(!is_remote(&node("local", None)));
        assert!(is_remote(&node("10.0.0.1", Some("root"))));
        assert!(is_remote(&node("root@10.0.0.1", None)));
    }

    #[test]
    fn quotes_for_the_shell() {
        let value = "a'b $(id) `id` \"c\"\nd";
        let out = std::process::Command::new("sh")
            .args(["-c", &format!("printf %s {}", shell_quote(value))])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), value);
    }
}
