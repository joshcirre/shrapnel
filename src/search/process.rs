//! Run host-selected, trusted local tools with fixed arguments. No shell,
//! inherited secrets, interactive prompts or stderr in the checkpoint.
use anyhow::{Context, Result, ensure};
use std::{
    io::Read,
    path::Path,
    process::{Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const TIMEOUT: Duration = Duration::from_secs(20);

pub(super) fn isolated(program: &Path, cwd: &Path, home: &Path) -> Command {
    let mut command = Command::new(program);
    command
        .current_dir(cwd)
        .env_clear()
        .env("HOME", home)
        .env("TMPDIR", home)
        .env("PATH", "/usr/bin:/bin")
        .env("LC_ALL", "C")
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .stdout(Stdio::piped());
    command
}

pub(super) fn output(
    command: &mut Command,
    max: usize,
    label: &str,
    allow_empty: bool,
) -> Result<(i32, Vec<u8>)> {
    let mut child = command
        .spawn()
        .with_context(|| format!("Cannot start {label}"))?;
    let deadline = Instant::now() + TIMEOUT;
    let stdout = child.stdout.take().unwrap();
    let (send, receive) = mpsc::channel();
    // Drain as the process runs, stopping at one byte past the limit. A
    // descendant retaining stdout cannot hold the parent open indefinitely.
    thread::spawn(move || {
        let mut bytes = Vec::new();
        let result = stdout.take(max as u64 + 1).read_to_end(&mut bytes);
        let _ = send.send(result.map(|_| bytes));
    });
    let mut collect = || -> Result<_> {
        let bytes = receive
            .recv_timeout(TIMEOUT)
            .context("Timed out waiting for output")??;
        ensure!(
            bytes.len() <= max,
            "Output exceeds {max} bytes. Narrow the search."
        );
        loop {
            if let Some(status) = child.try_wait()? {
                let code = status.code().context("Process terminated")?;
                ensure!(
                    code == 0 || (allow_empty && code == 1),
                    "Exited with status {code}"
                );
                return Ok((code, bytes));
            }
            ensure!(Instant::now() < deadline, "Timed out waiting for exit");
            thread::sleep(Duration::from_millis(3));
        }
    };
    let result = collect();
    if result.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    result.with_context(|| label.to_owned())
}
