//! Streams between `docker` commands and compressed files. Everything here blocks.

use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use flate2::{read::GzDecoder, write::GzEncoder, Compression};

use crate::{AppResult, Error};

/// Small, and has the few tools needed to copy a volume.
const HELPER_IMAGE: &str = "alpine:3.20";

/// Read a volume as a tar archive.
pub fn save_volume(volume: &str, target: &Path) -> AppResult<()> {
    let mut command = helper(volume, ":ro");
    save(
        command.args(["tar", "-cf", "-", "-C", "/volume", "."]),
        target,
    )
}

/// Replace the content of a volume.
pub fn load_volume(volume: &str, source: &Path) -> AppResult<()> {
    let script = "find /volume -mindepth 1 -delete && tar -xpf - -C /volume";
    let mut command = helper(volume, "");
    load(command.args(["sh", "-c", script]), source)
}

/// Fixed, so that a helper left behind by a crash can be found.
pub fn helper_name(volume: &str) -> String {
    format!("lightpup-helper-{volume}")
}

fn helper(volume: &str, options: &str) -> Command {
    let mount = format!("{volume}:/volume{options}");
    let name = helper_name(volume);
    let mut command = Command::new("docker");
    command.args(["run", "--rm", "-i", "--network", "none", "--name", &name]);
    command.args(["-v", &mount, HELPER_IMAGE]);
    command
}

/// Run a shell script in a running container.
pub fn exec(container: &str, script: &str) -> Command {
    let mut command = Command::new("docker");
    command.args(["exec", "-i", container, "sh", "-c", script]);
    command
}

/// Compress the output of a command into a new file that only its owner can read.
pub fn save(command: &mut Command, target: &Path) -> AppResult<()> {
    let mut errors = tempfile::tempfile()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(errors.try_clone()?)
        .spawn()?;
    let file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(target)?;
    let mut encoder = GzEncoder::new(file, Compression::fast());
    let copied = match child.stdout.take() {
        Some(mut output) => io::copy(&mut output, &mut encoder),
        None => Ok(0),
    };
    // Dropping the pipe above ends the command if writing failed, e.g. on a full disk.
    let status = child.wait()?;
    copied.map_err(|e| Error::Failed(format!("Writing the backup failed: {e}")))?;
    if !status.success() {
        return Err(failure(&mut errors));
    }
    encoder.finish()?.sync_all()?;
    Ok(())
}

/// Send the decompressed content of a file to a command.
pub fn load(command: &mut Command, source: &Path) -> AppResult<()> {
    let mut errors = tempfile::tempfile()?;
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(errors.try_clone()?)
        .spawn()?;
    let mut content = GzDecoder::new(File::open(source)?);
    let sent = match child.stdin.take() {
        Some(mut input) => io::copy(&mut content, &mut input).and_then(|_| input.flush()),
        None => Ok(()),
    };
    // The reason the command gives says more than the broken pipe it causes.
    if !child.wait()?.success() {
        return Err(failure(&mut errors));
    }
    sent.map_err(|e| Error::Failed(format!("Reading the backup failed: {e}")))
}

/// Check that a file is complete, before anything is overwritten with it.
pub fn verify(source: &Path) -> AppResult<()> {
    let mut content = GzDecoder::new(File::open(source)?);
    io::copy(&mut content, &mut io::sink())
        .map(drop)
        .map_err(|e| Error::Failed(format!("The backup is damaged: {e}")))
}

fn failure(errors: &mut File) -> Error {
    let mut text = Vec::new();
    let _ = errors.rewind();
    let _ = errors.take(64 * 1024).read_to_end(&mut text);
    let text = String::from_utf8_lossy(&text);
    let lines: Vec<&str> = text.trim().lines().collect();
    let last = lines[lines.len().saturating_sub(10)..].join("\n");
    Error::Failed(match last.is_empty() {
        true => "The command failed without a message".into(),
        false => last,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sh(script: &str) -> Command {
        let mut command = Command::new("sh");
        command.args(["-c", script]);
        command
    }

    #[test]
    fn round_trip_and_failures() {
        let dir = tempfile::tempdir().unwrap();
        let (file, copy) = (dir.path().join("a.gz"), dir.path().join("copy"));
        save(&mut sh("seq 1 100000"), &file).unwrap();
        verify(&file).unwrap();
        load(&mut sh(&format!("cat > '{}'", copy.display())), &file).unwrap();
        let copied = std::fs::read_to_string(&copy).unwrap();
        assert!(copied.starts_with("1\n2\n") && copied.ends_with("\n100000\n"));

        // Output followed by an error is not a backup.
        let error = save(
            &mut sh("echo x; echo boom >&2; exit 1"),
            &copy.with_extension("b"),
        );
        assert_eq!(error.unwrap_err().to_string(), "boom");
        // The reader gives up early: its own message is reported.
        let error = load(&mut sh("echo nope >&2; exit 1"), &file);
        assert_eq!(error.unwrap_err().to_string(), "nope");

        let content = std::fs::read(&file).unwrap();
        std::fs::write(&file, &content[..content.len() / 2]).unwrap();
        assert!(verify(&file).is_err());
    }
}
