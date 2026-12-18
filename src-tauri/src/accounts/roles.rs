use std::collections::BTreeSet;

use mysql_async::{prelude::Queryable, Conn};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use tokio_postgres::GenericClient;

use super::{
    directory,
    edits::execute_statements,
    planning::{account_sql, plan_grants, quote, valid_account, Statement},
    postgres, singlestore, Account, AccountDetail, AccountOutcome, GrantEdit, PrivilegeInfo,
    DEADLINE, PRIVILEGES,
};
use crate::{
    database::DatabaseEngine,
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

const PAGE_SIZE: usize = 50;
const MEMBER_LIMIT: usize = 2000;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum AccessKind {
    Role,
    Group,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum AccessEdit {
    Create {
        principal: Account,
    },
    Delete {
        principal: Account,
    },
    Membership {
        principal: Account,
        member: Account,
        enabled: bool,
    },
    Grants {
        principal: Account,
        grants: Vec<GrantEdit>,
    },
}

impl AccessEdit {
    fn principal(&self) -> &Account {
        match self {
            Self::Create { principal }
            | Self::Delete { principal }
            | Self::Membership { principal, .. }
            | Self::Grants { principal, .. } => principal,
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AccessList {
    entries: Vec<Account>,
    has_next: bool,
}

#[derive(Serialize)]
pub struct AccessDetail {
    members: Vec<Account>,
    roles: Vec<String>,
    permissions: Option<AccountDetail>,
    privileges: Vec<PrivilegeInfo>,
}

fn check_kind(engine: DatabaseEngine, kind: AccessKind) -> Result<(), Issue> {
    if engine == DatabaseEngine::Sqlite
        || (kind == AccessKind::Group && engine != DatabaseEngine::SingleStore)
    {
        return Err(IssueCode::AccountsUnavailable.into());
    }
    Ok(())
}

pub async fn list_access(
    state: &Workspace,
    session: u64,
    kind: AccessKind,
    search: String,
    page: u32,
) -> Result<AccessList, Issue> {
    let engine = state.engine(session)?;
    check_kind(engine, kind)?;
    if search.len() > 1024 {
        return Err(IssueCode::InvalidAccount.into());
    }
    let entries = tokio::time::timeout(DEADLINE, async {
        let offset = i64::from(page) * PAGE_SIZE as i64;
        if engine == DatabaseEngine::Postgres {
            let conn = state.open_postgres(session).await?;
            let rows = conn.client.query(
                "SELECT rolname::text FROM pg_catalog.pg_roles WHERE NOT rolcanlogin
                 AND pg_catalog.strpos(lower(rolname::text), lower($1)) > 0 ORDER BY rolname LIMIT 51 OFFSET $2",
                &[&search, &offset],
            ).await?;
            return Ok::<Vec<Account>, Issue>(rows.into_iter().map(|row| named(row.get(0))).collect());
        }
        let mut conn = directory::open(state, session).await?;
        if engine == DatabaseEngine::Mysql {
            let rows: Vec<(String, String)> = conn.exec(
                "SELECT User, Host FROM mysql.user WHERE account_locked = 'Y' AND authentication_string = ''
                 AND User <> '' AND LOCATE(LOWER(?), LOWER(User)) > 0 ORDER BY User, Host LIMIT 51 OFFSET ?",
                (&search, offset),
            ).await?;
            return Ok(rows.into_iter().map(|(user, host)| Account { user, host }).collect());
        }
        let search = search.to_lowercase();
        let mut names = conn
            .query_iter(show_single_principals(kind))
            .await?
            .reduce_and_drop(Vec::new(), |mut names, name: String| {
                if name.to_lowercase().contains(&search) {
                    names.push(name);
                }
                names
            })
            .await?;
        names.sort_unstable();
        Ok(names
            .into_iter()
            .skip(usize::try_from(offset).unwrap_or(usize::MAX))
            .take(PAGE_SIZE + 1)
            .map(named)
            .collect())
    }).await.map_err(|_| IssueCode::ExplorerTimeout)??;
    let has_next = entries.len() > PAGE_SIZE;
    Ok(AccessList {
        entries: entries.into_iter().take(PAGE_SIZE).collect(),
        has_next,
    })
}

fn named(user: String) -> Account {
    Account {
        user,
        host: String::new(),
    }
}

fn show_single_principals(kind: AccessKind) -> &'static str {
    match kind {
        AccessKind::Role => "SHOW ROLES",
        AccessKind::Group => "SHOW GROUPS",
    }
}

fn overview(
    members: Vec<Account>,
    roles: Vec<String>,
    permissions: Option<AccountDetail>,
    rights: &[super::Privilege],
) -> Result<AccessDetail, Issue> {
    if members.len() > MEMBER_LIMIT || roles.len() > MEMBER_LIMIT {
        return Err(IssueCode::AccountGrantLimit.into());
    }
    Ok(AccessDetail {
        members,
        roles,
        permissions,
        privileges: rights
            .iter()
            .map(|privilege| PrivilegeInfo {
                name: privilege.name,
                group: privilege.group,
                schema: privilege.schema,
            })
            .collect(),
    })
}

pub async fn access_detail(
    state: &Workspace,
    session: u64,
    kind: AccessKind,
    principal: Account,
) -> Result<AccessDetail, Issue> {
    let engine = state.engine(session)?;
    check_kind(engine, kind)?;
    tokio::time::timeout(DEADLINE, async {
        if engine == DatabaseEngine::Postgres {
            let conn = state.open_postgres(session).await?;
            return postgres_detail(&conn.client, &principal).await;
        }
        mysql_protocol_detail(
            &mut directory::open(state, session).await?,
            engine,
            kind,
            &principal,
        )
        .await
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

async fn postgres_detail(
    client: &(impl GenericClient + Sync),
    principal: &Account,
) -> Result<AccessDetail, Issue> {
    let permissions = postgres::detail(client, principal).await?;
    if !permissions.options.locked {
        return Err(IssueCode::AccountUnavailable.into());
    }
    let rows = client
        .query(
            "SELECT DISTINCT member.rolname::text FROM pg_catalog.pg_auth_members m
         JOIN pg_catalog.pg_roles parent ON parent.oid = m.roleid
         JOIN pg_catalog.pg_roles member ON member.oid = m.member
         WHERE parent.rolname = $1 ORDER BY 1 LIMIT 2001",
            &[&principal.user],
        )
        .await?;
    overview(
        rows.iter().map(|row| named(row.get(0))).collect(),
        Vec::new(),
        Some(permissions),
        postgres::RIGHTS,
    )
}

async fn mysql_protocol_detail(
    conn: &mut Conn,
    engine: DatabaseEngine,
    kind: AccessKind,
    principal: &Account,
) -> Result<AccessDetail, Issue> {
    if engine == DatabaseEngine::Mysql {
        ensure_mysql_role(conn, principal).await?;
        let partial = directory::partial_revokes(conn).await?;
        let permissions = directory::detail(conn, principal, partial).await?;
        let rows: Vec<(String, String)> = conn.exec(
            "SELECT TO_USER, TO_HOST FROM mysql.role_edges WHERE BINARY FROM_USER = BINARY ? AND FROM_HOST = ?
             ORDER BY TO_USER, TO_HOST LIMIT 2001", (&principal.user, &principal.host),
        ).await?;
        return overview(
            rows.into_iter()
                .map(|(user, host)| Account { user, host })
                .collect(),
            Vec::new(),
            Some(permissions),
            PRIVILEGES,
        );
    }
    ensure_single_principal(conn, kind, principal).await?;
    match kind {
        AccessKind::Role => {
            let members: Vec<String> = singlestore::select(conn,
                "SELECT `GROUP` FROM information_schema.GROUPS_ROLES WHERE BINARY `ROLE` = BINARY :name ORDER BY 1 LIMIT 2001",
                [("name", principal.user.clone())],
            ).await?;
            let permissions = singlestore::role_detail(conn, &principal.user).await?;
            overview(
                members.into_iter().map(named).collect(),
                Vec::new(),
                Some(permissions),
                singlestore::RIGHTS,
            )
        }
        AccessKind::Group => {
            let members: Vec<(String, String)> = singlestore::select(conn,
                "SELECT u.USER, u.HOST FROM information_schema.USERS_GROUPS g JOIN information_schema.USERS u
                 ON BINARY CONCAT(CHAR(39), u.USER, CHAR(39), '@', CHAR(39), u.HOST, CHAR(39)) = BINARY g.USER
                 WHERE BINARY g.`GROUP` = BINARY :name AND u.IS_DELETED = 0 ORDER BY u.USER, u.HOST LIMIT 2001",
                [("name", principal.user.clone())],
            ).await?;
            let roles = singlestore::select(conn,
                "SELECT `ROLE` FROM information_schema.GROUPS_ROLES WHERE BINARY `GROUP` = BINARY :name ORDER BY 1 LIMIT 2001",
                [("name", principal.user.clone())],
            ).await?;
            overview(
                members
                    .into_iter()
                    .map(|(user, host)| Account { user, host })
                    .collect(),
                roles,
                None,
                &[],
            )
        }
    }
}

async fn ensure_mysql_role(conn: &mut Conn, principal: &Account) -> Result<(), Issue> {
    let row: Option<u8> = conn
        .exec_first(
            "SELECT 1 FROM mysql.user WHERE BINARY User = BINARY ? AND Host = ?
         AND account_locked = 'Y' AND authentication_string = ''",
            (&principal.user, &principal.host),
        )
        .await?;
    row.map(|_| ())
        .ok_or_else(|| IssueCode::AccountUnavailable.into())
}

fn single_name(principal: &Account, no_backslash: bool) -> Result<String, Issue> {
    if !principal.host.is_empty()
        || principal.user.trim().is_empty()
        || principal.user.len() > 255
        || principal.user.chars().any(char::is_control)
    {
        return Err(IssueCode::InvalidAccount.into());
    }
    Ok(quote(&principal.user, no_backslash))
}

async fn ensure_single_principal(
    conn: &mut Conn,
    kind: AccessKind,
    principal: &Account,
) -> Result<(), Issue> {
    single_name(principal, false)?;
    let found = conn
        .query_iter(show_single_principals(kind))
        .await?
        .reduce_and_drop(false, |found, name: String| found || name == principal.user)
        .await?;
    if !found {
        return Err(IssueCode::AccountUnavailable.into());
    }
    Ok(())
}

pub async fn edit_access(
    state: &Workspace,
    session: u64,
    kind: AccessKind,
    edit: AccessEdit,
) -> Result<AccountOutcome, Issue> {
    let _operation = state.begin_write(session)?;
    let engine = state.engine(session)?;
    check_kind(engine, kind)?;
    if engine == DatabaseEngine::Postgres {
        return edit_postgres(state.open_postgres(session).await?, edit).await;
    }
    let mut conn = directory::open(state, session).await?;
    let (original, statements) =
        tokio::time::timeout(DEADLINE, plan_mysql_protocol(&mut conn, engine, kind, edit))
            .await
            .map_err(|_| IssueCode::ExplorerTimeout)??;
    Ok(execute_statements(&mut conn, original, statements).await)
}

fn membership(members: &[Account], member: &Account, enabled: bool) -> Result<(), Issue> {
    if members.contains(member) == enabled {
        return Err(IssueCode::AccountConflict.into());
    }
    Ok(())
}

async fn edit_postgres(
    mut conn: crate::database::postgres::Connection,
    edit: AccessEdit,
) -> Result<AccountOutcome, Issue> {
    let principal = edit.principal().clone();
    let target = postgres::name(&principal)?;
    let tx = conn.client.transaction().await?;
    tx.batch_execute("SET LOCAL statement_timeout = '10s'; SET LOCAL lock_timeout = '4s'")
        .await?;
    let (original, saved, statements) = match edit {
        AccessEdit::Create { .. } => (
            None,
            Some(principal),
            vec![Statement::new(format!("CREATE ROLE {target} NOLOGIN"))],
        ),
        AccessEdit::Delete { .. } => {
            postgres_detail(&tx, &principal).await?;
            (
                Some(principal),
                None,
                vec![Statement::new(format!("DROP ROLE {target}"))],
            )
        }
        AccessEdit::Membership {
            member, enabled, ..
        } => {
            if principal == member {
                return Err(IssueCode::InvalidAccount.into());
            }
            let current = postgres_detail(&tx, &principal).await?;
            membership(&current.members, &member, enabled)?;
            let member = postgres::name(&member)?;
            let statement = if enabled {
                format!("GRANT {target} TO {member}")
            } else {
                format!("REVOKE {target} FROM {member}")
            };
            (
                Some(principal.clone()),
                Some(principal),
                vec![Statement::new(statement)],
            )
        }
        AccessEdit::Grants { grants, .. } => {
            let current = postgres_detail(&tx, &principal).await?;
            let statements = postgres::plan_grants(&grants, current.permissions.as_ref(), &target)?;
            (Some(principal.clone()), Some(principal), statements)
        }
    };
    postgres::run(tx, original, saved, statements).await
}

async fn plan_mysql_protocol(
    conn: &mut Conn,
    engine: DatabaseEngine,
    kind: AccessKind,
    edit: AccessEdit,
) -> Result<(Option<Account>, Vec<Statement>), Issue> {
    let principal = edit.principal().clone();
    let no_backslash = crate::query_tools::no_backslash(conn).await?;
    let mysql = engine == DatabaseEngine::Mysql;
    let target = if mysql {
        if !valid_account(&principal) {
            return Err(IssueCode::InvalidAccount.into());
        }
        account_sql(&principal, no_backslash)
    } else {
        single_name(&principal, no_backslash)?
    };
    let noun = if kind == AccessKind::Group {
        "GROUP"
    } else {
        "ROLE"
    };
    match edit {
        AccessEdit::Create { .. } => {
            let mut statement = Statement::new(format!("CREATE {noun} {target}"));
            statement.identity = Some(Some(principal));
            Ok((None, vec![statement]))
        }
        AccessEdit::Delete { .. } => {
            mysql_protocol_detail(conn, engine, kind, &principal).await?;
            let mut statement = Statement::new(format!("DROP {noun} {target}"));
            statement.identity = Some(None);
            Ok((Some(principal), vec![statement]))
        }
        AccessEdit::Membership {
            member, enabled, ..
        } => {
            if mysql && principal == member {
                return Err(IssueCode::InvalidAccount.into());
            }
            let current = mysql_protocol_detail(conn, engine, kind, &principal).await?;
            membership(&current.members, &member, enabled)?;
            let member = if !mysql && kind == AccessKind::Role {
                ensure_single_principal(conn, AccessKind::Group, &member).await?;
                single_name(&member, no_backslash)?
            } else {
                if !valid_account(&member) {
                    return Err(IssueCode::InvalidAccount.into());
                }
                account_sql(&member, no_backslash)
            };
            let target = if mysql {
                target
            } else {
                format!("{noun} {target}")
            };
            let sql = if enabled {
                format!("GRANT {target} TO {member}")
            } else {
                format!("REVOKE {target} FROM {member}")
            };
            Ok((Some(principal), vec![Statement::new(sql)]))
        }
        AccessEdit::Grants { grants, .. } => {
            if kind != AccessKind::Role || grants.len() > 500 {
                return Err(IssueCode::InvalidAccountGrant.into());
            }
            let current = mysql_protocol_detail(conn, engine, kind, &principal).await?;
            let detail = current
                .permissions
                .as_ref()
                .ok_or(IssueCode::AccountUnavailable)?;
            let statements = if mysql {
                mysql_grants(conn, &grants, detail, &target).await?
            } else {
                singlestore::plan_grants(conn, Some(detail), &grants, &format!("ROLE {target}"))
                    .await?
            };
            Ok((Some(principal), statements))
        }
    }
}

async fn mysql_grants(
    conn: &mut Conn,
    grants: &[GrantEdit],
    detail: &AccountDetail,
    target: &str,
) -> Result<Vec<Statement>, Issue> {
    let partial = directory::partial_revokes(conn).await?;
    let mut statements = Vec::new();
    let mut scopes = BTreeSet::new();
    let empty = BTreeSet::new();
    for grant in grants {
        if !scopes.insert(grant.schema.as_deref())
            || grant.before.union(&grant.after).any(|right| {
                !PRIVILEGES.iter().any(|privilege| {
                    privilege.name == right && (grant.schema.is_none() || privilege.schema)
                })
            })
        {
            return Err(IssueCode::InvalidAccountGrant.into());
        }
        let current = grant.schema.as_ref().map_or(&detail.global, |db| {
            detail.schemas.get(db).unwrap_or(&empty)
        });
        if current != &grant.before {
            return Err(IssueCode::AccountConflict.into());
        }
        if let Some(schema) = &grant.schema {
            let found: Option<u8> = conn
                .exec_first(
                    "SELECT 1 FROM information_schema.SCHEMATA WHERE BINARY SCHEMA_NAME = BINARY ?",
                    (schema,),
                )
                .await?;
            if found.is_none() {
                return Err(Issue::detail(IssueCode::AccountSchemaUnavailable, schema));
            }
        }
        plan_grants(&mut statements, grant, target, partial);
    }
    Ok(statements)
}
