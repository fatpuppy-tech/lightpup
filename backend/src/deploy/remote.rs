use std::process::Stdio;

use tokio::process::Command;

use super::log::DeployLog;
use super::{app_volumes, container_env, slug, volume_prefix};
use crate::db::{Application, Node};
use crate::ssh::{shell_quote, SshTarget};
use crate::{AppResult, AppState, Error};

fn container_name(app: &Application) -> String {
    format!("lightpup-{}", app.id)
}

pub(super) async fn deploy(
    state: &AppState,
    app: &Application,
    server: &Node,
    image: &str,
    built_here: bool,
    log: &mut DeployLog,
) -> AppResult<()> {
    if app.database_kind.is_some() {
        return Err(Error::Failed(
            "Managed databases are only available on the local server for now".into(),
        ));
    }
    let ssh = SshTarget::new(state, server)?;
    log.line(&format!(
        "Deploying to {} ({})",
        server.name,
        ssh.destination()
    ))
    .await;
    if built_here {
        log.line("Copying the image to the server").await;
        copy_image(&ssh, image, log).await?;
    }
    let script = run_script(
        app,
        image,
        !built_here,
        &container_env(state, app).await?,
        &app_volumes(app)?,
    );
    // The script goes through stdin, which keeps the environment out of the process list.
    log.run(
        "Remote deployment",
        ssh.command().args(["sh", "-s"]),
        Some(&script),
    )
    .await?;
    state.db.set_application_status(&app.id, "running").await
}

fn run_script(
    app: &Application,
    image: &str,
    pull: bool,
    env: &std::collections::BTreeMap<String, String>,
    volumes: &[(String, String)],
) -> String {
    let name = shell_quote(&container_name(app));
    let image = shell_quote(image);
    let mut script = String::from("set -e\n");
    if pull {
        script += &format!("docker pull {image}\n");
    }
    // Containers used to be named after the application.
    let legacy = shell_quote(&format!("lightpup-{}", slug(&app.name)));
    script += &format!("docker rm -f {name} {legacy} >/dev/null 2>&1 || true\n");
    script += &format!(
        "docker run -d --name {name} --restart unless-stopped -p {}:{}",
        app.port_primary, app.port
    );
    for (key, value) in env {
        script += &format!(" -e {}", shell_quote(&format!("{key}={value}")));
    }
    for (volume, path) in volumes {
        script += &format!(" -v {}", shell_quote(&format!("{volume}:{path}")));
    }
    script + &format!(" {image}\n")
}

/// `docker save | ssh docker load`
async fn copy_image(ssh: &SshTarget, image: &str, log: &mut DeployLog) -> AppResult<()> {
    let mut save = Command::new("docker")
        .args(["save", image])
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    let stdout: Stdio = save
        .stdout
        .take()
        .ok_or_else(|| Error::Internal("docker save has no output".into()))?
        .try_into()?;
    let load = ssh
        .command()
        .args(["docker", "load"])
        .stdin(stdout)
        .kill_on_drop(true)
        .output()
        .await?;
    log.line(String::from_utf8_lossy(&load.stdout).trim()).await;
    if !load.status.success() || !save.wait().await?.success() {
        return Err(Error::Failed(format!(
            "Copying the image failed: {}",
            String::from_utf8_lossy(&load.stderr).trim()
        )));
    }
    Ok(())
}

async fn output(state: &AppState, server: &Node, args: &[&str]) -> AppResult<String> {
    let ssh = SshTarget::new(state, server)?;
    let output = ssh.command().args(args).kill_on_drop(true).output().await?;
    if !output.status.success() {
        return Err(Error::Failed(
            String::from_utf8_lossy(&output.stderr).trim().to_string(),
        ));
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

pub(super) async fn logs(
    state: &AppState,
    app: &Application,
    server: &Node,
    tail: usize,
) -> AppResult<String> {
    let (tail, name) = (tail.to_string(), container_name(app));
    output(
        state,
        server,
        &["docker", "logs", "--tail", &tail, &name, "2>&1"],
    )
    .await
}

/// Remove the container and delete the application's volumes.
pub(super) async fn remove(state: &AppState, app: &Application, server: &Node) -> AppResult<()> {
    // Both names consist of a fixed prefix and a UUID, so they need no quoting.
    let script = format!(
        "docker rm -f {} && docker volume ls -q --filter name={} | xargs -r docker volume rm",
        container_name(app),
        volume_prefix(&app.id)
    );
    output(state, server, &[&script]).await.map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_cannot_break_out_of_the_script() {
        let app = Application {
            id: "id".into(),
            name: "x'; rm -rf /".into(),
            port: 80,
            port_primary: 10000,
            ..Default::default()
        };
        let env = [("KEY".to_string(), "a'b; $(boom)".to_string())].into();
        let script = run_script(&app, "nginx;boom", true, &env, &[]);
        assert!(script.contains("docker pull 'nginx;boom'\n"));
        assert!(script.contains(r"-e 'KEY=a'\''b; $(boom)'"));
        assert!(script.contains("-p 10000:80"));
        assert!(!script.contains("rm -rf /"));
    }
}
