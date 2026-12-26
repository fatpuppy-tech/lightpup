use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncWriteExt, BufReader};
use tokio::process::Command;
use tokio::sync::mpsc;

use crate::{AppResult, Database, Error};

const FLUSH_INTERVAL: Duration = Duration::from_secs(1);
const COMMAND_TIMEOUT: Duration = Duration::from_secs(60 * 60);

/// Where a log is saved.
enum Target {
    Memory,
    Deployment(String),
    Preview(String),
}

/// Log of one deployment, saved to the database as it grows so the UI can follow along.
pub struct DeployLog {
    db: Arc<Database>,
    target: Target,
    text: String,
    last_flush: Option<Instant>,
}

impl DeployLog {
    /// Without a deployment, the log is only kept in memory.
    pub fn new(db: Arc<Database>, deployment_id: Option<String>) -> Self {
        Self::with_target(db, deployment_id.map_or(Target::Memory, Target::Deployment))
    }

    pub fn for_preview(db: Arc<Database>, preview_id: String) -> Self {
        Self::with_target(db, Target::Preview(preview_id))
    }

    fn with_target(db: Arc<Database>, target: Target) -> Self {
        Self {
            db,
            target,
            text: String::new(),
            last_flush: None,
        }
    }

    pub async fn line(&mut self, message: &str) {
        let time = chrono::Utc::now().format("%H:%M:%S");
        self.raw(&format!("[{time}] {message}")).await;
    }

    async fn raw(&mut self, line: &str) {
        self.text.push_str(line);
        self.text.push('\n');
        if !matches!(self.last_flush, Some(t) if t.elapsed() < FLUSH_INTERVAL) {
            self.save("running").await;
        }
    }

    async fn save(&mut self, status: &str) {
        self.last_flush = Some(Instant::now());
        let text = Some(self.text.as_str());
        let result = match &self.target {
            Target::Memory => return,
            Target::Deployment(id) => self.db.update_deployment_status(id, status, text).await,
            Target::Preview(id) => {
                let status = match status {
                    "running" => "building",
                    "success" => "running",
                    other => other,
                };
                self.db.update_preview_status(id, status, text).await
            }
        };
        if let Err(e) = result {
            tracing::error!("Saving a deployment log: {e}");
        }
    }

    pub async fn finish(mut self, result: AppResult<()>) {
        let status = match result {
            Ok(()) => {
                self.line("Deployment completed").await;
                "success"
            }
            Err(e) => {
                self.line(&format!("Deployment failed: {e}")).await;
                "failed"
            }
        };
        self.save(status).await;
    }

    pub fn into_text(self) -> String {
        self.text
    }

    /// Run a command, copying its output into the log. `what` names it in error messages.
    pub async fn run(
        &mut self,
        what: &str,
        command: &mut Command,
        stdin: Option<&str>,
    ) -> AppResult<()> {
        let mut child = command
            .stdin(if stdin.is_some() {
                Stdio::piped()
            } else {
                Stdio::null()
            })
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .map_err(|e| Error::Failed(format!("{what}: {e}")))?;
        if let (Some(input), Some(mut pipe)) = (stdin, child.stdin.take()) {
            // A command that exits early closes the pipe; its exit status tells the story.
            let _ = pipe.write_all(input.as_bytes()).await;
        }

        let (tx, mut lines) = mpsc::channel(100);
        forward_lines(child.stdout.take(), tx.clone());
        forward_lines(child.stderr.take(), tx);
        let finished = tokio::time::timeout(COMMAND_TIMEOUT, async {
            while let Some(line) = lines.recv().await {
                self.raw(&line).await;
            }
            child.wait().await
        })
        .await;
        match finished {
            Err(_) => Err(Error::Failed(format!("{what} timed out"))),
            Ok(Err(e)) => Err(Error::Failed(format!("{what}: {e}"))),
            Ok(Ok(status)) if status.success() => Ok(()),
            Ok(Ok(status)) => Err(Error::Failed(format!("{what} failed ({status})"))),
        }
    }
}

fn forward_lines(
    source: Option<impl AsyncRead + Unpin + Send + 'static>,
    tx: mpsc::Sender<String>,
) {
    let Some(source) = source else { return };
    tokio::spawn(async move {
        let mut reader = BufReader::new(source);
        let mut buf = Vec::new();
        // Bytes, not `lines()`: build output is not always valid UTF-8.
        while matches!(reader.read_until(b'\n', &mut buf).await, Ok(n) if n > 0) {
            let line = String::from_utf8_lossy(&buf).trim_end().to_string();
            buf.clear();
            if tx.send(line).await.is_err() {
                break;
            }
        }
    });
}
