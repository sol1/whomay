//! Spawning a Baton connector binary in its gRPC service mode, the way the
//! SDK's own wrapper does (`internal/connector/connector.go`):
//!
//! 1. bind a loopback TCP listener on an ephemeral port;
//! 2. run `<binary> <args…> _connector-service` with the listener inherited
//!    as file descriptor 3 and `BATON_CONNECTOR_SERVICE_LISTENER_FD=3`;
//! 3. write one line to its stdin: base64 of a `ServerConfig` protobuf
//!    carrying the TLS material and the port;
//! 4. keep stdin open. The child exits when it closes.
//!
//! The config also names the port of our session-store server, which the
//! child dials with the same credentials when a connector wants to cache
//! lookups across calls.

use std::collections::VecDeque;
use std::os::fd::AsRawFd;
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use base64::Engine;
use prost::Message;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::{Child, ChildStdin, Command};

use super::proto::c1::connector_wrapper::v1::ServerConfig;
use super::proto::c1::utls::v1::Credential;
use super::tls::SessionCredentials;
use crate::Error;

const LISTENER_FD_ENV: &str = "BATON_CONNECTOR_SERVICE_LISTENER_FD";
const LISTENER_FD: i32 = 3;
const OUTPUT_TAIL_LINES: usize = 40;

type OutputTail = Arc<Mutex<VecDeque<String>>>;

pub struct ConnectorProcess {
    child: Child,
    /// Held open for the life of the session; see module docs.
    stdin: Option<ChildStdin>,
    /// The child's most recent output lines, for error reports.
    tail: OutputTail,
    pub port: u16,
}

impl std::fmt::Debug for ConnectorProcess {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConnectorProcess")
            .field("pid", &self.child.id())
            .field("port", &self.port)
            .finish()
    }
}

/// `session_port` is where this process serves the Baton session store
/// (see `super::session`); the child dials back to it with the same TLS
/// material.
pub async fn spawn(
    binary: &Path,
    args: &[String],
    env: &[(String, String)],
    credentials: &SessionCredentials,
    session_port: u16,
) -> Result<ConnectorProcess, Error> {
    let listener = std::net::TcpListener::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let port = listener.local_addr()?.port();
    let listener_fd = listener.as_raw_fd();

    let config = ServerConfig {
        credential: Some(Credential {
            ca_cert: credentials.ca_cert_der.clone(),
            key: credentials.server.key_go.clone(),
            cert: credentials.server.cert_der.clone(),
        }),
        rate_limiter_config: None,
        listen_port: u32::from(port),
        session_store_listen_port: u32::from(session_port),
    };
    let config_line = base64::engine::general_purpose::STANDARD.encode(config.encode_to_vec());

    let mut command = Command::new(binary);
    command
        .args(args)
        .arg("_connector-service")
        .envs(env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .env(LISTENER_FD_ENV, LISTENER_FD.to_string())
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    inherit_listener(&mut command, listener_fd);

    let mut child = command
        .spawn()
        .map_err(|e| Error::Process(format!("spawn {}: {e}", binary.display())))?;
    // The child has exec'd with its own copy of the socket.
    drop(listener);

    let mut stdin = child
        .stdin
        .take()
        .ok_or_else(|| Error::Process("child stdin not piped".into()))?;
    stdin.write_all(config_line.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;

    let name = binary
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tail: OutputTail = Arc::default();
    if let Some(out) = child.stdout.take() {
        tokio::spawn(forward_lines(name.clone(), "stdout", out, tail.clone()));
    }
    if let Some(err) = child.stderr.take() {
        tokio::spawn(forward_lines(name, "stderr", err, tail.clone()));
    }

    Ok(ConnectorProcess {
        child,
        stdin: Some(stdin),
        tail,
        port,
    })
}

/// Makes the listener socket appear as fd 3 in the child. `dup2` clears
/// close-on-exec on the target descriptor, which is what lets it survive
/// exec. Runs between fork and exec, so only async-signal-safe calls.
#[allow(unsafe_code)]
fn inherit_listener(command: &mut Command, listener_fd: i32) {
    // SAFETY: the closure only calls dup2/fcntl, which are async-signal-safe,
    // and captures a plain integer.
    unsafe {
        command.pre_exec(move || {
            let rc = if listener_fd == LISTENER_FD {
                libc::fcntl(LISTENER_FD, libc::F_SETFD, 0)
            } else {
                libc::dup2(listener_fd, LISTENER_FD)
            };
            if rc < 0 {
                return Err(std::io::Error::last_os_error());
            }
            Ok(())
        });
    }
}

async fn forward_lines(
    name: String,
    stream: &'static str,
    reader: impl tokio::io::AsyncRead + Unpin,
    tail: OutputTail,
) {
    let mut lines = BufReader::new(reader).lines();
    while let Ok(Some(line)) = lines.next_line().await {
        if line.contains("\"level\":\"error\"") || line.contains("\"level\":\"warn\"") {
            tracing::warn!(connector = %name, %stream, "{line}");
        } else {
            tracing::debug!(connector = %name, %stream, "{line}");
        }
        if let Ok(mut tail) = tail.lock() {
            if tail.len() == OUTPUT_TAIL_LINES {
                tail.pop_front();
            }
            tail.push_back(line);
        }
    }
}

impl ConnectorProcess {
    /// `Some(status)` once the child has exited.
    pub fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        self.child.try_wait()
    }

    /// The child's last output lines, newline-joined.
    pub fn output_tail(&self) -> String {
        self.tail
            .lock()
            .map(|t| t.iter().cloned().collect::<Vec<_>>().join("\n"))
            .unwrap_or_default()
    }

    /// Closes stdin so the child exits on its own, then kills it if it has
    /// not gone within a few seconds.
    pub async fn shutdown(mut self) {
        drop(self.stdin.take());
        match tokio::time::timeout(Duration::from_secs(5), self.child.wait()).await {
            Ok(Ok(status)) => tracing::debug!(%status, "connector exited"),
            Ok(Err(error)) => tracing::warn!(%error, "waiting for connector"),
            Err(_) => {
                tracing::warn!("connector did not exit on stdin close; killing it");
                let _ = self.child.kill().await;
            }
        }
    }
}
