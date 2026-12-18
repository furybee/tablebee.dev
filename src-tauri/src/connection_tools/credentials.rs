use crate::issue::{Issue, IssueCode};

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
fn credential_service(input: &crate::database::ConnectionInput) -> &'static str {
    match input.engine {
        crate::database::DatabaseEngine::Mysql => "com.furybee.tablebee.mysql",
        crate::database::DatabaseEngine::SingleStore => "com.furybee.tablebee.singlestore",
        crate::database::DatabaseEngine::Postgres => "com.furybee.tablebee.postgres",
        crate::database::DatabaseEngine::Sqlite => "com.furybee.tablebee.sqlite",
    }
}

#[cfg(target_os = "macos")]
pub fn read_credential(
    profile: &str,
    input: &crate::database::ConnectionInput,
) -> Result<Option<String>, Issue> {
    match security_framework::passwords::get_generic_password(
        credential_service(input),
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
            credential_service(input),
            &account,
            input.password.as_bytes(),
        )
    } else {
        delete_generic_password(credential_service(input), &account)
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

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn credential_identity_depends_on_endpoint_and_profile_without_using_the_password() {
        let mut input: crate::database::ConnectionInput =
            serde_json::from_value(serde_json::json!({
                "name": "Fixture", "host": " db.test ", "port": 3306, "user": " app ",
                "password": "synthetic-1", "database": "fixture", "tls": true,
            }))
            .unwrap();
        let identity = credential_account("profile", &input);
        assert_eq!(identity, "profile|db.test|3306|app|None");
        input.password = "synthetic-2".into();
        input.database = "archive".into();
        assert_eq!(credential_account("profile", &input), identity);
        assert_ne!(credential_account("other-profile", &input), identity);
    }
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
