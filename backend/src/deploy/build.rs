use std::path::Path;

use base64::Engine;
use tokio::process::Command;

use super::log::DeployLog;
use crate::api::github;
use crate::db::Application;
use crate::{AppResult, AppState, Error};

/// Our own BuildKit container, so we never touch one the user runs for something else.
const BUILDKIT: &str = "lightpup-buildkit";

/// Build the application's image as `tag`, from its repository or its pasted Dockerfile.
pub(super) async fn build(
    state: &AppState,
    app: &Application,
    branch: Option<&str>,
    tag: &str,
    log: &mut DeployLog,
) -> AppResult<()> {
    // Deleted when this function returns, whatever the outcome.
    let dir = tempfile::Builder::new()
        .prefix("lightpup-build-")
        .tempdir()?;
    let dir = dir.path();

    if let Some(repo) = &app.repo_url {
        let branch = branch
            .or(app.repo_branch.as_deref())
            .filter(|b| !b.is_empty())
            .unwrap_or("main");
        clone(state, repo, branch, dir, log).await?;
        if app.build_type != "docker" {
            return railpack(tag, dir, log).await;
        }
    } else if let Some(dockerfile) = &app.dockerfile_content {
        std::fs::write(dir.join("Dockerfile"), dockerfile)?;
        return dockerfile_build("Dockerfile", tag, dir, log).await;
    }
    let dockerfile = app
        .dockerfile_path
        .as_deref()
        .filter(|p| !p.is_empty())
        .unwrap_or("Dockerfile");
    dockerfile_build(dockerfile, tag, dir, log).await
}

async fn clone(
    state: &AppState,
    repo: &str,
    branch: &str,
    dir: &Path,
    log: &mut DeployLog,
) -> AppResult<()> {
    let url = clone_url(repo);
    log.line(&format!("Cloning {url} (branch {branch})")).await;

    let mut git = Command::new("git");
    git.args(["clone", "--depth", "1", "--branch", branch, "--", &url, "."])
        .current_dir(dir)
        // Fail instead of waiting for a password nobody can type.
        .env("GIT_TERMINAL_PROMPT", "0");
    if url.starts_with("https://github.com/") {
        if let Some(token) = github::access_token(&state.db).await? {
            // Through the environment, so the token appears neither in the process list, nor in
            // error messages, nor in the cloned .git/config.
            let credentials =
                base64::engine::general_purpose::STANDARD.encode(format!("x-access-token:{token}"));
            git.env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.https://github.com/.extraheader")
                .env(
                    "GIT_CONFIG_VALUE_0",
                    format!("Authorization: Basic {credentials}"),
                );
        }
    }
    log.run("git clone", &mut git, None).await
}

/// `owner/name` is shorthand for a GitHub repository; everything else is passed to Git as is.
fn clone_url(repo: &str) -> String {
    let repo = repo.trim();
    let shorthand = !repo.contains("://")
        && !repo.contains('@')
        && !repo.starts_with(['/', '.'])
        && repo.split('/').count() == 2;
    if shorthand {
        format!("https://github.com/{repo}")
    } else if let Some(path) = repo.strip_prefix("github.com/") {
        format!("https://github.com/{path}")
    } else {
        repo.to_string()
    }
}

async fn dockerfile_build(
    dockerfile: &str,
    tag: &str,
    dir: &Path,
    log: &mut DeployLog,
) -> AppResult<()> {
    log.line(&format!("Building image from {dockerfile}")).await;
    let mut docker = Command::new("docker");
    docker
        .args([
            "build",
            "--progress",
            "plain",
            "-t",
            tag,
            "-f",
            dockerfile,
            ".",
        ])
        .current_dir(dir);
    log.run("docker build", &mut docker, None).await
}

async fn railpack(tag: &str, dir: &Path, log: &mut DeployLog) -> AppResult<()> {
    let buildkit_host = match std::env::var("BUILDKIT_HOST") {
        Ok(host) if !host.is_empty() => host,
        _ => {
            ensure_buildkit(log).await?;
            format!("docker-container://{BUILDKIT}")
        }
    };
    log.line("Building image with Railpack").await;
    let mut railpack = Command::new("railpack");
    railpack
        .args(["build", "--name", tag, "--progress", "plain", "."])
        .current_dir(dir)
        .env("BUILDKIT_HOST", buildkit_host);
    match log.run("railpack build", &mut railpack, None).await {
        Err(e) if e.to_string().contains("No such file") => Err(Error::Failed(
            "Railpack is not installed on this server. Install it (https://railpack.com) or \
             choose the Dockerfile build instead."
                .into(),
        )),
        other => other,
    }
}

async fn ensure_buildkit(log: &mut DeployLog) -> AppResult<()> {
    let start = Command::new("docker")
        .args(["start", BUILDKIT])
        .output()
        .await
        .map_err(|e| Error::Failed(format!("docker: {e}")))?;
    if start.status.success() {
        return Ok(());
    }
    log.line("Starting BuildKit").await;
    let mut run = Command::new("docker");
    run.args(["run", "--privileged", "-d", "--restart", "unless-stopped"])
        .args(["--name", BUILDKIT, "moby/buildkit"]);
    log.run("Starting BuildKit", &mut run, None).await?;
    tokio::time::sleep(std::time::Duration::from_secs(2)).await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::clone_url;

    #[test]
    fn clone_urls() {
        assert_eq!(clone_url("org/app"), "https://github.com/org/app");
        assert_eq!(
            clone_url("github.com/org/app"),
            "https://github.com/org/app"
        );
        for url in [
            "https://gitlab.com/a/b",
            "git@github.com:a/b.git",
            "/srv/git/app",
        ] {
            assert_eq!(clone_url(url), url);
        }
    }
}
