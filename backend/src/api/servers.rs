//! Servers: records, maintenance commands, and a shell in the browser.

use std::process::Stdio;

use crate::api::auth::CurrentUser;
use crate::api::permissions::{require_manage_servers, require_terminal};
use crate::api::validate::{invalid, non_empty, valid_name, NAME_MAX_LEN};
use crate::db::Node;
use crate::ssh::{is_remote, shell_quote, SshTarget};
use crate::{AppResult, AppState, Error};
use axum::extract::ws::{Message, WebSocket};
use axum::{
    extract::{Path, State, WebSocketUpgrade},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use pty_process::Size;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use uuid::Uuid;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/servers", get(list_servers).post(create_server))
        .route(
            "/api/servers/:id",
            get(get_server).put(update_server).delete(delete_server),
        )
        .route("/api/servers/:id/commands", post(run_command))
        .route("/api/servers/:id/terminal/ws", get(terminal))
}

/// For create and update. On update, absent fields keep their value and empty ones are cleared.
#[derive(Deserialize)]
struct ServerRequest {
    name: Option<String>,
    address: Option<String>,
    is_active: Option<bool>,
    ssh_user: Option<String>,
    ssh_key_path: Option<String>,
    ssh_key_content: Option<String>,
}

fn apply(server: &mut Node, payload: ServerRequest) -> AppResult<()> {
    if let Some(name) = payload.name {
        server.name = valid_name(&name, NAME_MAX_LEN)?.to_string();
    }
    if let Some(address) = payload.address {
        server.address = address.trim().to_string();
    }
    if let Some(active) = payload.is_active {
        server.is_active = active;
    }
    for (target, value) in [
        (&mut server.ssh_user, payload.ssh_user),
        (&mut server.ssh_key_path, payload.ssh_key_path),
        (&mut server.ssh_key_content, payload.ssh_key_content),
    ] {
        if value.is_some() {
            *target = non_empty(value);
        }
    }
    if server.name.is_empty() {
        return invalid("Name is required");
    }
    if server.address.is_empty() || server.address.len() > 512 {
        return invalid("Address must be 1–512 characters");
    }
    Ok(())
}

async fn list_servers(State(state): State<AppState>) -> AppResult<Json<Vec<Node>>> {
    Ok(Json(state.db.get_nodes().await?))
}

async fn get_server(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> AppResult<Json<Node>> {
    Ok(Json(state.db.get_node(&id).await?))
}

async fn create_server(
    State(state): State<AppState>,
    user: CurrentUser,
    Json(payload): Json<ServerRequest>,
) -> AppResult<Json<Node>> {
    require_manage_servers(&state, &user).await?;
    let mut server = Node {
        id: Uuid::new_v4().to_string(),
        is_active: true,
        created_at: chrono::Utc::now().to_rfc3339(),
        ..Default::default()
    };
    apply(&mut server, payload)?;
    state.db.create_node(&server).await?;
    Ok(Json(server))
}

async fn update_server(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(payload): Json<ServerRequest>,
) -> AppResult<Json<Node>> {
    require_manage_servers(&state, &user).await?;
    let mut server = state.db.get_node(&id).await?;
    apply(&mut server, payload)?;
    state.db.update_node(&server).await?;
    Ok(Json(server))
}

async fn delete_server(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Json<Value>> {
    require_manage_servers(&state, &user).await?;
    state.db.delete_node(&id).await?;
    Ok(Json(json!({ "deleted": true })))
}

// ---- Maintenance commands ----

#[derive(Deserialize)]
struct CommandRequest {
    /// One of the actions in [`action_command`].
    action: String,
    /// Used for this request only; never logged or stored.
    sudo_password: Option<String>,
}

/// Returns the shell command and whether it needs root.
fn action_command(action: &str) -> AppResult<(&'static str, bool)> {
    Ok(match action {
        "apt_update" => ("apt-get update", true),
        "apt_upgrade" => ("DEBIAN_FRONTEND=noninteractive apt-get upgrade -y", true),
        "apt_list_upgradable" => ("apt list --upgradable", false),
        "docker_prune" => ("docker system prune -f", false),
        _ => {
            return invalid(
                "Action must be apt_update, apt_upgrade, apt_list_upgradable or docker_prune",
            )
        }
    })
}

async fn run_command(
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
    Json(payload): Json<CommandRequest>,
) -> AppResult<Json<Value>> {
    require_manage_servers(&state, &user).await?;
    let (command, needs_root) = action_command(payload.action.trim())?;
    let server = state.db.get_node(&id).await?;
    let password = payload
        .sudo_password
        .filter(|p| needs_root && !p.is_empty());
    let script = match (needs_root, &password) {
        (false, _) => command.to_string(),
        (true, Some(_)) => format!("sudo -S -p '' sh -c {}", shell_quote(command)),
        // Without a password, fail with a clear message instead of waiting for one.
        (true, None) => format!("sudo -n sh -c {}", shell_quote(command)),
    };

    // Kept until the command is done: it owns the temporary key file.
    let ssh = is_remote(&server)
        .then(|| SshTarget::new(&state, &server))
        .transpose()?;
    let mut command = match &ssh {
        Some(ssh) => ssh.command(),
        None => {
            let mut sh = Command::new("sh");
            sh.arg("-c");
            sh
        }
    };
    let mut child = command
        .arg(&script)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()?;
    if let (Some(mut stdin), Some(password)) = (child.stdin.take(), password) {
        // If sudo does not ask, it never reads this; the exit code tells whether it worked.
        let _ = stdin.write_all(format!("{password}\n").as_bytes()).await;
    }
    let output = child.wait_with_output().await?;
    let mut text = String::from_utf8_lossy(&output.stdout).into_owned();
    if !output.stderr.is_empty() {
        text.push('\n');
        text.push_str(&String::from_utf8_lossy(&output.stderr));
    }
    Ok(Json(json!({
        "output": text,
        "exit_code": output.status.code().unwrap_or(-1),
    })))
}

// ---- Terminal ----

async fn terminal(
    ws: WebSocketUpgrade,
    State(state): State<AppState>,
    user: CurrentUser,
    Path(id): Path<String>,
) -> AppResult<Response> {
    require_terminal(&state, &user).await?;
    let server = state.db.get_node(&id).await?;
    let ssh = is_remote(&server)
        .then(|| SshTarget::new(&state, &server))
        .transpose()?;
    Ok(ws.on_upgrade(move |mut socket| async move {
        if let Err(e) = run_terminal(&mut socket, ssh).await {
            let _ = socket.send(Message::Text(format!("\r\n{e}\r\n"))).await;
        }
    }))
}

/// `{"type":"resize","rows":..,"cols":..}`; any other text is keyboard input.
fn parse_resize(text: &str) -> Option<Size> {
    #[derive(Deserialize)]
    struct Resize {
        r#type: String,
        rows: u16,
        cols: u16,
    }
    let resize: Resize = serde_json::from_str(text).ok()?;
    (resize.r#type == "resize" && resize.rows > 0 && resize.cols > 0)
        .then(|| Size::new(resize.rows, resize.cols))
}

/// Connect the socket to a login shell, on this machine or through `ssh`.
async fn run_terminal(socket: &mut WebSocket, ssh: Option<SshTarget>) -> AppResult<()> {
    let failed = |e: pty_process::Error| Error::Failed(format!("Could not start the shell: {e}"));
    let (mut pty, pts) = pty_process::open().map_err(failed)?;
    pty.resize(Size::new(24, 80)).map_err(failed)?;
    let command = match &ssh {
        Some(ssh) => pty_process::Command::new("ssh").args(ssh.args(true)),
        None => pty_process::Command::new("bash").args(["-l", "-i"]),
    };
    let mut child = command
        .env("TERM", "xterm-256color")
        .kill_on_drop(true)
        .spawn(pts)
        .map_err(failed)?;

    let mut buf = [0u8; 4096];
    loop {
        tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Text(text))) => match parse_resize(&text) {
                    Some(size) => pty.resize(size).map_err(failed)?,
                    None => pty.write_all(text.as_bytes()).await?,
                },
                None | Some(Err(_) | Ok(Message::Close(_))) => break,
                Some(Ok(_)) => {}
            },
            // Reading fails once the shell has exited.
            read = pty.read(&mut buf) => match read {
                Ok(n) if n > 0 => {
                    // Binary, because a read may end in the middle of a UTF-8 character.
                    let output = Message::Binary(buf[..n].to_vec());
                    if socket.send(output).await.is_err() {
                        break;
                    }
                }
                _ => break,
            },
        }
    }
    let _ = child.kill().await;
    Ok(())
}
