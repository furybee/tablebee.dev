use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::issue::{Issue, IssueCode};

#[derive(Clone, Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct SshConfig {
    host: String,
    port: u16,
    user: String,
    identity_file: Option<String>,
    known_hosts_file: Option<String>,
}

pub struct SshTunnel {
    pub port: u16,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for SshTunnel {
    fn drop(&mut self) {
        self.task.abort();
    }
}

#[cfg(unix)]
pub async fn open_tunnel(
    config: &SshConfig,
    database_host: &str,
    database_port: u16,
) -> Result<SshTunnel, Issue> {
    use std::{net::Ipv4Addr, process::Stdio, time::Duration};
    use tokio::{
        io::{copy_bidirectional, AsyncReadExt},
        net::{TcpListener, UnixStream},
        process::Command,
        task::JoinSet,
    };

    let failure = |details: &str| Issue::detail(IssueCode::SshConnection, details);
    let valid_host = |value: &str| {
        !value.is_empty()
            && !value.starts_with('-')
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b".-_:".contains(&byte))
    };
    let host = config
        .host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    let destination = database_host
        .trim()
        .trim_start_matches('[')
        .trim_end_matches(']');
    let user = config.user.trim();
    if !valid_host(host)
        || !valid_host(destination)
        || user.is_empty()
        || !user
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
        || config.port == 0
        || database_port == 0
    {
        return Err(failure("Invalid SSH host, user or port"));
    }

    // The local TCP port is reserved before SSH launches. SSH itself binds an
    // unguessable socket inside a private directory, avoiding a TCP bind race.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
    let port = listener.local_addr()?.port();
    let directory = tempfile::Builder::new()
        .prefix("tb-ssh-")
        .tempdir_in("/tmp")?;
    let socket = directory.path().join("mysql.sock");
    let destination = if destination.contains(':') {
        format!("[{destination}]")
    } else {
        destination.to_owned()
    };
    let mut command = Command::new("/usr/bin/ssh");
    command
        .args([
            "-N",
            "-T",
            "-o",
            "BatchMode=yes",
            "-o",
            "ExitOnForwardFailure=yes",
            "-o",
            "StrictHostKeyChecking=yes",
            "-o",
            "ForwardAgent=no",
            "-o",
            "ControlMaster=no",
            "-o",
            "ControlPath=none",
            "-o",
            "ConnectTimeout=8",
            "-p",
            &config.port.to_string(),
            "-l",
            user,
            "-L",
            &format!("{}:{destination}:{database_port}", socket.display()),
        ])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(identity) = config
        .identity_file
        .as_deref()
        .filter(|path| !path.trim().is_empty())
    {
        command.arg("-i").arg(identity);
    }
    if let Some(path) = config
        .known_hosts_file
        .as_deref()
        .filter(|path| !path.trim().is_empty())
    {
        command.arg("-o").arg(format!(
            "UserKnownHostsFile=\"{}\"",
            path.replace('\\', "\\\\").replace('"', "\\\"")
        ));
    }
    let mut child = command
        .arg("--")
        .arg(host)
        .spawn()
        .map_err(|error| failure(&error.to_string()))?;
    tokio::time::timeout(Duration::from_secs(10), async {
        while !socket.exists() {
            if child.try_wait()?.is_some() {
                let mut detail = String::new();
                if let Some(stderr) = child.stderr.take() {
                    let _ = stderr.take(2048).read_to_string(&mut detail).await;
                }
                return Err(failure(detail.trim()));
            }
            tokio::time::sleep(Duration::from_millis(40)).await;
        }
        Ok(())
    })
    .await
    .map_err(|_| failure("SSH forwarding timed out"))??;

    let task = tokio::spawn(async move {
        let _directory = directory;
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = child.wait() => break,
                accepted = listener.accept() => match accepted {
                    Ok((mut tcp, _)) => {
                        let socket = socket.clone();
                        connections.spawn(async move {
                            if let Ok(mut unix) = UnixStream::connect(socket).await {
                                let _ = copy_bidirectional(&mut tcp, &mut unix).await;
                            }
                        });
                    }
                    Err(_) => break,
                },
                _ = connections.join_next(), if !connections.is_empty() => {},
            }
        }
    });
    Ok(SshTunnel { port, task })
}

#[cfg(not(unix))]
pub async fn open_tunnel(_: &SshConfig, _: &str, _: u16) -> Result<SshTunnel, Issue> {
    Err(Issue::detail(
        IssueCode::SshConnection,
        "OpenSSH socket forwarding is available on macOS and Linux",
    ))
}

#[cfg(target_os = "macos")]
fn credential_account(profile: &str, input: &crate::database::ConnectionInput) -> String {
    format!(
        "{profile}|{}|{}|{}|{:?}",
        input.host.trim(),
        input.port,
        input.user.trim(),
        input.ssh
    )
}

#[cfg(target_os = "macos")]
pub fn read_credential(
    profile: &str,
    input: &crate::database::ConnectionInput,
) -> Result<Option<String>, Issue> {
    match security_framework::passwords::get_generic_password(
        "com.furybee.tablebee.mysql",
        &credential_account(profile, input),
    ) {
        Ok(bytes) => String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| Issue::detail(IssueCode::CredentialStore, error)),
        Err(error) if error.code() == -25300 => Ok(None),
        Err(error) => Err(Issue::detail(IssueCode::CredentialStore, error)),
    }
}

#[cfg(target_os = "macos")]
pub fn write_credential(
    profile: &str,
    input: &crate::database::ConnectionInput,
    keep: bool,
) -> Result<(), Issue> {
    use security_framework::passwords::{delete_generic_password, set_generic_password};
    let account = credential_account(profile, input);
    let result = if keep {
        set_generic_password(
            "com.furybee.tablebee.mysql",
            &account,
            input.password.as_bytes(),
        )
    } else {
        delete_generic_password("com.furybee.tablebee.mysql", &account)
    };
    result
        .or_else(|error| {
            if !keep && error.code() == -25300 {
                Ok(())
            } else {
                Err(error)
            }
        })
        .map_err(|error| Issue::detail(IssueCode::CredentialStore, error))
}

#[cfg(not(target_os = "macos"))]
pub fn read_credential(
    _: &str,
    _: &crate::database::ConnectionInput,
) -> Result<Option<String>, Issue> {
    Err(Issue::detail(
        IssueCode::CredentialStore,
        "System credential storage is available on macOS",
    ))
}

#[cfg(not(target_os = "macos"))]
pub fn write_credential(
    _: &str,
    _: &crate::database::ConnectionInput,
    keep: bool,
) -> Result<(), Issue> {
    if keep {
        Err(Issue::detail(
            IssueCode::CredentialStore,
            "System credential storage is available on macOS",
        ))
    } else {
        Ok(())
    }
}
