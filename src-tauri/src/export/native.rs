use std::{
    fs::File,
    io::{Read, Seek, Write},
    process::Stdio,
};

use tokio::process::Command;

use super::{Job, SqlMode};
use crate::{
    catalog::TableRef,
    database::{postgres, DatabaseEngine},
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

pub(super) async fn dump(
    workspace: &Workspace,
    session: u64,
    database: Option<&str>,
    tables: &[TableRef],
    mode: SqlMode,
    target: File,
    job: &Job,
) -> Result<(), Issue> {
    let (info, port, password) = workspace.dump_endpoint(session)?;
    let database = database.filter(|name| !name.is_empty()).unwrap_or_else(|| {
        if info.engine == DatabaseEngine::Postgres {
            &info.database
        } else {
            info.namespace()
        }
    });
    if database.is_empty() || tables.len() > 500 {
        return Err(IssueCode::ExportUnavailable.into());
    }
    let mut credentials = tempfile::NamedTempFile::new()?;
    let executable;
    let mut command;
    if info.engine == DatabaseEngine::Postgres {
        if database != info.database
            || tables
                .iter()
                .any(|table| table.schema.is_empty() || table.name.is_empty())
        {
            return Err(IssueCode::ExportUnavailable.into());
        }
        executable = "pg_dump";
        command = client_command(executable);
        clear_client_environment(&mut command);
        command.args([
            "--no-password",
            "--no-owner",
            "--no-privileges",
            "--quote-all-identifiers",
            "--column-inserts",
        ]);
        if mode == SqlMode::Structure {
            command.arg("--schema-only");
        }
        if mode == SqlMode::Data {
            command.arg("--data-only");
        }
        if !tables.is_empty() {
            command.arg("--strict-names");
        }
        for table in tables {
            command.arg(format!(
                "--table={}.{}",
                postgres::identifier(&table.schema),
                postgres::identifier(&table.name)
            ));
        }
        if let Some(password) = &password {
            if password.contains(['\n', '\r', '\0']) {
                return Err(IssueCode::ExportUnavailable.into());
            }
            writeln!(
                credentials,
                "*:*:*:*:{}",
                password.replace('\\', "\\\\").replace(':', "\\:")
            )?;
        }
        command
            .env("PGHOST", info.host.trim_matches(['[', ']']))
            .env("PGPORT", port.to_string())
            .env("PGUSER", &info.user)
            .env("PGDATABASE", database)
            .env("PGPASSFILE", credentials.path())
            .env(
                "PGSSLMODE",
                if info.tls { "verify-full" } else { "disable" },
            );
        if info.ssh.is_some() {
            command.env("PGHOSTADDR", "127.0.0.1");
        }
        if info.tls {
            command.env(
                "PGSSLROOTCERT",
                info.tls_ca
                    .as_deref()
                    .filter(|path| !path.is_empty())
                    .unwrap_or("system"),
            );
        }
    } else {
        if (info.tls && info.ssh.is_some())
            || tables
                .iter()
                .any(|table| table.schema != database || table.name.is_empty())
        {
            return Err(IssueCode::ExportUnavailable.into());
        }
        executable = "mysqldump";
        command = client_command(executable);
        clear_client_environment(&mut command);
        writeln!(
            credentials,
            "[client]\npassword=\"{}\"",
            password
                .as_deref()
                .unwrap_or_default()
                .replace('\\', "\\\\")
                .replace('"', "\\\"")
                .replace('\n', "\\n")
                .replace('\r', "\\r")
        )?;
        command
            .env(
                "MYSQL_TEST_LOGIN_FILE",
                credentials.path().with_extension("unused-login"),
            )
            .arg(format!("--defaults-file={}", credentials.path().display()))
            .args([
                "--protocol=TCP",
                "--quick",
                "--skip-lock-tables",
                "--skip-add-locks",
                "--skip-add-drop-table",
                "--no-tablespaces",
                "--column-statistics=0",
                "--set-gtid-purged=OFF",
                "--hex-blob",
            ])
            .arg(format!(
                "--host={}",
                if info.ssh.is_some() {
                    "127.0.0.1"
                } else {
                    &info.host
                }
            ))
            .arg(format!("--port={port}"))
            .arg(format!("--user={}", info.user))
            .arg(if info.tls {
                "--ssl-mode=VERIFY_IDENTITY"
            } else {
                "--ssl-mode=DISABLED"
            });
        if info.tls {
            if let Some(ca) = info.tls_ca.as_deref().filter(|path| !path.is_empty()) {
                command.arg(format!("--ssl-ca={ca}"));
            }
        }
        if mode == SqlMode::Structure {
            command.arg("--no-data");
        }
        if mode == SqlMode::Data {
            command.args(["--no-create-info", "--skip-triggers"]);
        }
        if info.engine == DatabaseEngine::SingleStore {
            command.args(["--skip-triggers", "--skip-set-charset", "--skip-tz-utc"]);
        } else {
            command.arg("--single-transaction");
            if tables.is_empty() && mode != SqlMode::Data {
                command.args(["--routines", "--events"]);
            }
        }
        command
            .arg("--")
            .arg(database)
            .args(tables.iter().map(|table| &table.name));
    }
    credentials.flush()?;
    let mut errors = tempfile::tempfile()?;
    let size = target.try_clone()?;
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::from(target))
        .stderr(Stdio::from(errors.try_clone()?))
        .kill_on_drop(true)
        .spawn()
        .map_err(|error| {
            if error.kind() == std::io::ErrorKind::NotFound {
                Issue::detail(IssueCode::DumpUtility, executable)
            } else {
                Issue::detail(IssueCode::DumpFailed, executable)
            }
        })?;
    let mut timer = tokio::time::interval(std::time::Duration::from_millis(250));
    let status = loop {
        tokio::select! {
            result = child.wait() => break result?,
            _ = timer.tick() => { job.status.lock().unwrap().bytes = Some(size.metadata()?.len()); }
        }
    };
    if !status.success() {
        errors.rewind()?;
        let mut detail = Vec::new();
        errors.take(2048).read_to_end(&mut detail)?;
        let detail = String::from_utf8_lossy(&detail);
        let clean = password
            .as_ref()
            .filter(|value| !value.is_empty())
            .map(|value| detail.replace(value, "[REDACTED]"))
            .unwrap_or_else(|| detail.into_owned());
        return Err(Issue::detail(
            IssueCode::DumpFailed,
            format!("{executable} · {}", clean.trim()),
        ));
    }
    job.status.lock().unwrap().bytes = Some(size.metadata()?.len());
    Ok(())
}

fn clear_client_environment(command: &mut Command) {
    for (key, _) in std::env::vars_os() {
        let name = key.to_string_lossy();
        if name.starts_with("PG") || name.starts_with("MYSQL") {
            command.env_remove(key);
        }
    }
}

fn client_command(executable: &str) -> Command {
    if let Some(path) = std::env::var_os("PATH") {
        if let Some(candidate) = std::env::split_paths(&path)
            .map(|path| path.join(executable))
            .find(|path| path.is_file())
        {
            return Command::new(candidate);
        }
    }
    #[cfg(target_os = "macos")]
    {
        let package = if executable == "pg_dump" {
            "libpq"
        } else {
            "mysql-client"
        };
        for prefix in ["/opt/homebrew", "/usr/local"] {
            for path in [
                format!("{prefix}/bin/{executable}"),
                format!("{prefix}/opt/{package}/bin/{executable}"),
            ] {
                if std::path::Path::new(&path).is_file() {
                    return Command::new(path);
                }
            }
        }
    }
    Command::new(executable)
}
