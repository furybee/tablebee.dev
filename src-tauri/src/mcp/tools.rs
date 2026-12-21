use std::sync::Arc;

use schemars::{schema_for, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};

use super::{Operation, Service};
use crate::{
    accounts::{self, AccessEdit, AccessKind, Account, AccountEdit},
    catalog::{
        self, CopyRows, CsvImport, IndexEdit, KeyValue, NewDatabase, PageInput, Routine,
        SchemaEdit, StagedChange, TableAction, TableRef,
    },
    database::DatabaseEngine,
    export::{ExportSource, SqlContents, SqlMode},
    issue::{Issue, IssueCode},
    query_tools::{self, Bindings},
    workspace,
};

#[derive(Deserialize, JsonSchema)]
struct Empty {}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct ProfileId {
    profile_id: String,
}

#[derive(Deserialize, JsonSchema)]
struct Schema {
    schema: String,
}

#[derive(Deserialize, JsonSchema)]
struct ListObjects {
    schema: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
struct Table {
    table: TableRef,
}

#[derive(Deserialize, JsonSchema)]
struct RoutineArgs {
    routine: Routine,
}

#[derive(Deserialize, JsonSchema)]
struct TablePageArgs {
    request: PageInput,
}

#[derive(Deserialize, JsonSchema)]
struct Query {
    sql: String,
    parameters: Option<Bindings>,
}

#[derive(Deserialize, JsonSchema)]
struct QueryId {
    id: u64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct QueryStatus {
    id: u64,
    #[serde(default)]
    after_revision: u64,
}

#[derive(Deserialize, JsonSchema)]
struct QueryPage {
    id: u64,
    set: usize,
    page: u64,
}

#[derive(Deserialize, JsonSchema)]
struct QuerySort {
    id: u64,
    set: usize,
    column: Option<usize>,
    #[serde(default)]
    descending: bool,
}

#[derive(Deserialize, JsonSchema)]
struct Changes {
    changes: Vec<StagedChange>,
}

#[derive(Deserialize, JsonSchema)]
struct AccountList {
    #[serde(default)]
    search: String,
    #[serde(default)]
    page: u32,
}

#[derive(Deserialize, JsonSchema)]
struct AccountArgs {
    account: Account,
}

#[derive(Deserialize, JsonSchema)]
struct EditAccount {
    edit: AccountEdit,
}

#[derive(Deserialize, JsonSchema)]
struct AccessSearch {
    kind: AccessKind,
    #[serde(default)]
    search: String,
    #[serde(default)]
    page: u32,
}

#[derive(Deserialize, JsonSchema)]
struct AccessArgs {
    kind: AccessKind,
    principal: Account,
}

#[derive(Deserialize, JsonSchema)]
struct EditAccess {
    kind: AccessKind,
    edit: AccessEdit,
}

#[derive(Deserialize, JsonSchema)]
struct EditIndex {
    table: TableRef,
    edit: IndexEdit,
}

#[derive(Deserialize, JsonSchema)]
struct EditTable {
    table: TableRef,
    edit: TableAction,
}

#[derive(Deserialize, JsonSchema)]
struct EditSchema {
    table: TableRef,
    edit: SchemaEdit,
}

#[derive(Deserialize, JsonSchema)]
struct TableCell {
    table: TableRef,
    column: String,
    key: Vec<KeyValue>,
}

#[derive(Deserialize, JsonSchema)]
struct TableRow {
    table: TableRef,
    key: Vec<KeyValue>,
}

#[derive(Deserialize, JsonSchema)]
struct CsvRequest {
    source: ExportSource,
}
#[derive(Deserialize, JsonSchema)]
struct SqlTableArgs {
    request: PageInput,
    #[serde(flatten)]
    contents: SqlContents,
}

#[derive(Deserialize, JsonSchema)]
struct DumpArgs {
    database: Option<String>,
    #[serde(default)]
    tables: Vec<TableRef>,
    mode: SqlMode,
}

#[derive(Deserialize, JsonSchema)]
struct CsvId {
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct ReviewId {
    pub(super) review_id: String,
}

fn args<T: DeserializeOwned>(input: Value) -> Result<T, Issue> {
    serde_json::from_value(input).map_err(|error| {
        // serde errors can include the supplied value. Tool inputs may contain credentials.
        Issue::detail(
            IssueCode::AppError,
            format!(
                "Invalid tool arguments at line {}, column {}",
                error.line(),
                error.column()
            ),
        )
    })
}

pub(super) fn result<T: Serialize>(value: T) -> Result<Value, Issue> {
    serde_json::to_value(value).map_err(|error| Issue::detail(IssueCode::AppError, error))
}

#[derive(Clone, Copy)]
enum Permission {
    Scoped,
    Write,
}

macro_rules! define_tools {
    ($($name:ident($input:ty), $read:literal, $permission:ident, $description:literal;)+) => {
        pub(super) fn tools(service: &Service) -> Vec<Value> {
            [$(service.allows(Permission::$permission, true).then(|| json!({
                "name": stringify!($name), "description": $description,
                "inputSchema": schema_for!($input),
                "annotations": { "readOnlyHint": $read, "openWorldHint": true }
            }))),+].into_iter().flatten().collect()
        }

        impl Service {
            pub(super) async fn call(self: &Arc<Self>, session: &str, name: &str, arguments: Value) -> Result<Value, Issue> {
                let _call = self.calls.try_lock().map_err(|_| IssueCode::Busy)?;
                if self.revoked.load(std::sync::atomic::Ordering::Acquire) {
                    return Err(IssueCode::McpProfileDenied.into());
                }
                match name {
                    $(stringify!($name) => {
                        if !self.allows(Permission::$permission, false) { return Err(IssueCode::McpProfileDenied.into()); }
                        self.$name(session, args::<$input>(arguments)?).await
                    },)+
                    _ => Err(Issue::detail(IssueCode::AppError, "Unknown TableBee tool")),
                }
            }
        }
    };
}

define_tools! {
    connection_info(Empty), true, Scoped, "Get the current database connection, active namespace, and environment for the current MCP session.";
    list_profiles(Empty), true, Scoped, "List the saved connections granted to this MCP profile, without credentials.";
    activate_profile(ProfileId), false, Scoped, "Activate an available connection by profileId.";
    disconnect(Empty), false, Scoped, "Disconnect the active database session for the current MCP session.";
    activate_database(Schema), false, Scoped, "Select a database, or a schema within the active PostgreSQL database.";
    database_options(Empty), true, Write, "List encodings and collations that can be chosen for a new database on the active server.";
    prepare_database(NewDatabase), true, Write, "Review creating a database on MySQL, SingleStore or PostgreSQL. Omit encoding and collation to use the server defaults.";
    list_objects(ListObjects), true, Scoped, "List namespaces, tables, views and routines. Omit schema to use the active namespace. SQLite files use main.";
    list_columns(Table), true, Scoped, "List column names and types for a table.";
    table_structure(Table), true, Scoped, "Inspect column definitions, indexes, engine and CREATE TABLE or VIEW SQL.";
    table_page(TablePageArgs), true, Scoped, "Browse a bounded page of table rows, with optional column selection, filters and sorting. Keys and editable cells are included.";
    routine_definition(RoutineArgs), true, Scoped, "Get the SQL definition of a procedure or function.";
    prepare_query(Query), true, Scoped, "Review a SQL statement or script and its destination before running it. For read-only SQL the client can apply the review directly.";
    list_queries(Empty), true, Scoped, "List query IDs and cached results in the current MCP session.";
    query_status(QueryStatus), true, Scoped, "Poll the state and available row counts of a running or completed query. With afterRevision, null means the status did not change.";
    query_page(QueryPage), true, Scoped, "Read up to 100 available rows. The result set and page are zero-based.";
    sort_query(QuerySort), false, Scoped, "Sort a finished result set's local index. Set column to null to restore original order. Indexes are zero-based.";
    cancel_query(QueryId), false, Scoped, "Interrupt the running query identified by id.";
    release_query(QueryId), false, Scoped, "Release the local cache for a finished query.";
    query_journal(Empty), true, Scoped, "Read recent statements recorded through this MCP server for the active connection. Account credentials are masked.";
    prepare_table_changes(Changes), true, Write, "Review grid inserts, updates and deletes before applying them in one transaction. Reuse typed keys from table_page.";
    preview_csv_import(CsvImport), true, Write, "Validate CSV supplied as text, with a header, separator and optional mapping. Inspect rejected records before preparing an import.";
    prepare_csv_import(CsvImport), true, Write, "Review validated CSV inserts into a table. Use apply_review after approval to apply the complete batch in a transaction.";
    list_accounts(AccountList), true, Write, "Search and page server users and discover the available direct privileges.";
    account_schemas(Empty), true, Write, "List databases that are visible for account grants.";
    account_detail(AccountArgs), true, Write, "Inspect a server account and its direct privileges, with engine-specific login settings.";
    prepare_account(EditAccount), true, Write, "Review an account change on the active MySQL, SingleStore or PostgreSQL connection. Passwords are excluded from the review.";
    list_access(AccessSearch), true, Write, "Search roles on MySQL, PostgreSQL and SingleStore, or native groups on SingleStore.";
    access_detail(AccessArgs), true, Write, "Read direct membership and role privileges for a role or SingleStore group.";
    prepare_access(EditAccess), true, Write, "Review role or group creation, deletion, membership, or direct privilege changes before applying them.";
    prepare_index(EditIndex), true, Write, "Validate and review creating, renaming or dropping a secondary index.";
    prepare_table_action(EditTable), true, Write, "Review dropping a table or view, emptying a table, or cloning its columns and optionally rows. Cloning uses CREATE TABLE AS SELECT.";
    prepare_schema(EditSchema), true, Write, "Review creating a table or adding, modifying or dropping columns and foreign keys.";
    explain_query(Query), true, Scoped, "Get the JSON EXPLAIN plan for a single SELECT without executing it.";
    table_cell(TableCell), true, Scoped, "Inspect a text or binary value by primary key, with a bounded preview and truncation flag.";
    copy_rows(CopyRows), true, Scoped, "Format full rows as JSON, CSV or INSERT using the keys returned by table_page. Values reflect the server, including cells clipped in the grid.";
    duplicate_row_values(TableRow), true, Write, "Read insertable values of a row by primary key. Supply a new key and use prepare_table_changes to review the insert.";
    export_csv(CsvRequest), false, Scoped, "Open TableBee's local save dialog to export a table, SQL query or cached result as CSV.";
    export_json(TablePageArgs), false, Scoped, "Stream a table as a JSON array to a file selected in TableBee. Row filters, sort and column selection apply.";
    export_sql(SqlTableArgs), false, Scoped, "Export a table as SQL through the local save dialog. Choose structure, data, or both. Set dropExisting to include DROP IF EXISTS in the file, with mode omitted for DROP only. Row filters and sort apply to data.";
    dump_database(DumpArgs), false, Scoped, "Save a restorable database dump, optionally with selected tables. A complete SQLite dump is a database file; other dumps are SQL. Use both for complete SQLite backups.";
    export_status(Empty), true, Scoped, "Get the current CSV export status and completed row count.";
    cancel_export(CsvId), false, Scoped, "Cancel an in-progress CSV export.";
    apply_review(ReviewId), false, Scoped, "Apply the previously reviewed operation on the same connection. For any database change obtain user approval before calling this tool.";
}

impl Service {
    fn allows(&self, permission: Permission, discovery: bool) -> bool {
        match permission {
            Permission::Scoped => true,
            // Clients may discover tools only once, before activating a connection.
            Permission::Write if discovery => self.scope.has_writable_connections(),
            Permission::Write => self
                .workspace
                .current_connection()
                .is_ok_and(|info| !info.read_only),
        }
    }

    pub(super) fn journal(&self, session_id: u64, source: &str, statements: Value) {
        let mut journal = self.journal.lock().unwrap();
        for statement in statements.as_array().into_iter().flatten() {
            if journal.len() == 60 {
                journal.pop_front();
            }
            journal.push_back(
                json!({ "sessionId": session_id, "source": source, "statement": statement }),
            );
        }
    }

    async fn connection_info(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.workspace.current_connection()?)
    }

    async fn list_profiles(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        Ok(self.scope.available_connections())
    }

    async fn activate_profile(&self, _: &str, input: ProfileId) -> Result<Value, Issue> {
        let connection = self
            .scope
            .grant(&input.profile_id)?
            .input(&self.desktop)
            .await?;
        let info = workspace::connect(&self.workspace, connection, input.profile_id).await?;
        result(info)
    }

    async fn disconnect(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        workspace::disconnect(&self.workspace).await?;
        Ok(json!({}))
    }

    async fn activate_database(&self, _: &str, input: Schema) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        workspace::activate_database(&self.workspace, id, input.schema).await?;
        result(self.workspace.current_connection()?)
    }

    async fn list_objects(&self, _: &str, input: ListObjects) -> Result<Value, Issue> {
        result(workspace::list_objects(&self.workspace, input.schema).await?)
    }

    async fn database_options(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(catalog::database_options(&self.workspace, id).await?)
    }

    async fn prepare_database(&self, session: &str, database: NewDatabase) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let sql = catalog::prepare_database(&self.workspace, target.session_id, &database).await?;
        let preview = json!({ "sql": sql });
        self.prepare(
            session,
            target,
            Operation::CreateDatabase { database, sql },
            preview,
        )
    }

    async fn list_columns(&self, _: &str, input: Table) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(workspace::browser_columns(&self.workspace, id, input.table).await?)
    }

    async fn table_structure(&self, _: &str, input: Table) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(catalog::table_structure(&self.workspace, id, input.table).await?)
    }

    async fn table_page(&self, _: &str, input: TablePageArgs) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        let page = result(catalog::table_page(&self.workspace, id, input.request).await?)?;
        self.journal(
            id,
            "tableRead",
            json!([{ "sql": page["sql"], "elapsedMs": page["elapsedMs"], "state": "complete" }]),
        );
        Ok(page)
    }

    async fn routine_definition(&self, _: &str, input: RoutineArgs) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(catalog::routine_definition(&self.workspace, id, input.routine).await?)
    }

    async fn prepare_query(&self, session: &str, input: Query) -> Result<Value, Issue> {
        if input.sql.trim().is_empty() {
            return Err(IssueCode::SqlEmpty.into());
        }
        if input.sql.len() > 1024 * 1024 {
            return Err(IssueCode::SqlTooLong.into());
        }
        let target = workspace::query_target(&self.workspace).await?;
        if target.read_only {
            query_tools::check_mcp_read(&input.sql, target.engine)?;
        }
        let preview = json!({ "sql": input.sql, "parameters": input.parameters.as_ref().map(|parameters| parameters.keys().collect::<Vec<_>>()) });
        self.prepare(
            session,
            target,
            Operation::Query {
                sql: input.sql,
                parameters: input.parameters,
            },
            preview,
        )
    }

    async fn query_status(&self, _: &str, input: QueryStatus) -> Result<Value, Issue> {
        result(workspace::query_status(
            &self.workspace,
            input.id,
            input.after_revision,
        )?)
    }

    async fn list_queries(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.workspace.queries())
    }

    async fn query_journal(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        let journal = self.journal.lock().unwrap();
        let entries: Vec<_> = journal
            .iter()
            .filter(|entry| entry["sessionId"].as_u64() == Some(id))
            .collect();
        Ok(json!({ "entries": entries }))
    }

    async fn query_page(&self, _: &str, input: QueryPage) -> Result<Value, Issue> {
        let bytes = workspace::read_page(&self.workspace, input.id, input.set, input.page).await?;
        let rows: Value = serde_json::from_slice(&bytes)
            .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
        Ok(json!({ "id": input.id, "set": input.set, "page": input.page, "rows": rows }))
    }

    async fn sort_query(&self, _: &str, input: QuerySort) -> Result<Value, Issue> {
        workspace::sort_query(
            &self.workspace,
            input.id,
            input.set,
            input.column,
            input.descending,
        )
        .await?;
        Ok(json!({}))
    }

    async fn cancel_query(&self, _: &str, input: QueryId) -> Result<Value, Issue> {
        workspace::cancel_query(&self.workspace, input.id)?;
        Ok(json!({}))
    }

    async fn release_query(&self, _: &str, input: QueryId) -> Result<Value, Issue> {
        workspace::release_query(&self.workspace, input.id);
        Ok(json!({}))
    }

    async fn prepare_table_changes(&self, session: &str, input: Changes) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        if target.read_only {
            return Err(IssueCode::ReadOnlyConnection.into());
        }
        let preview = json!({ "changes": input.changes });
        self.prepare(session, target, Operation::Changes(input.changes), preview)
    }

    async fn preview_csv_import(&self, _: &str, input: CsvImport) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        let preview = catalog::preview_csv_import(&self.workspace, id, input).await?;
        Ok(json!({
            "headers": preview.headers, "mapping": preview.mapping, "rowCount": preview.row_count,
            "sample": preview.sample, "rejected": preview.rejected
        }))
    }

    async fn prepare_csv_import(&self, session: &str, input: CsvImport) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let table = input.table.clone();
        let preview =
            catalog::preview_csv_import(&self.workspace, target.session_id, input).await?;
        let changes = preview.changes(&table)?;
        let brief =
            json!({ "table": table, "rowCount": preview.row_count, "sample": preview.sample });
        self.prepare(session, target, Operation::Changes(changes), brief)
    }

    async fn list_accounts(&self, _: &str, input: AccountList) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(accounts::list_accounts(&self.workspace, id, input.search, input.page).await?)
    }

    async fn account_schemas(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(accounts::account_schemas(&self.workspace, id).await?)
    }

    async fn account_detail(&self, _: &str, input: AccountArgs) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(accounts::account_detail(&self.workspace, id, input.account).await?)
    }

    async fn prepare_account(&self, session: &str, input: EditAccount) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        if target.read_only {
            return Err(IssueCode::ReadOnlyConnection.into());
        }
        if target.engine == DatabaseEngine::Sqlite {
            return Err(IssueCode::AccountsUnavailable.into());
        }
        let preview = input.edit.review();
        self.prepare(
            session,
            target,
            Operation::Account(Box::new(input.edit)),
            preview,
        )
    }

    async fn list_access(&self, _: &str, input: AccessSearch) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(
            accounts::list_access(&self.workspace, id, input.kind, input.search, input.page)
                .await?,
        )
    }

    async fn access_detail(&self, _: &str, input: AccessArgs) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(accounts::access_detail(&self.workspace, id, input.kind, input.principal).await?)
    }

    async fn prepare_access(&self, session: &str, input: EditAccess) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        if target.read_only {
            return Err(IssueCode::ReadOnlyConnection.into());
        }
        if target.engine == DatabaseEngine::Sqlite
            || (input.kind == AccessKind::Group && target.engine != DatabaseEngine::SingleStore)
        {
            return Err(IssueCode::AccountsUnavailable.into());
        }
        let preview = json!({ "kind": input.kind, "edit": input.edit });
        self.prepare(
            session,
            target,
            Operation::Access(input.kind, Box::new(input.edit)),
            preview,
        )
    }

    async fn prepare_index(&self, session: &str, input: EditIndex) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let preview = catalog::prepare_index(
            &self.workspace,
            target.session_id,
            input.table.clone(),
            &input.edit,
        )
        .await?;
        let brief = json!({ "sql": preview.sql, "table": input.table });
        self.prepare(
            session,
            target,
            Operation::Index {
                table: input.table,
                edit: input.edit,
                preview,
            },
            brief,
        )
    }

    async fn prepare_table_action(&self, session: &str, input: EditTable) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let preview = catalog::prepare_table_action(
            &self.workspace,
            target.session_id,
            input.table.clone(),
            &input.edit,
        )
        .await?;
        let brief = json!({ "sql": preview.sql, "table": input.table });
        self.prepare(
            session,
            target,
            Operation::Table {
                table: input.table,
                edit: input.edit,
                preview,
            },
            brief,
        )
    }

    async fn prepare_schema(&self, session: &str, input: EditSchema) -> Result<Value, Issue> {
        let target = self.workspace.current_connection()?;
        let preview = catalog::prepare_schema(
            &self.workspace,
            target.session_id,
            input.table.clone(),
            &input.edit,
        )
        .await?;
        let brief = json!({ "sql": preview.sql, "table": input.table });
        self.prepare(
            session,
            target,
            Operation::Schema {
                table: input.table,
                edit: input.edit,
                preview,
            },
            brief,
        )
    }

    async fn explain_query(&self, _: &str, input: Query) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        query_tools::explain(
            &self.workspace,
            id,
            input.sql,
            input.parameters.unwrap_or_default(),
        )
        .await
    }

    async fn table_cell(&self, _: &str, input: TableCell) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(
            catalog::table_cell(&self.workspace, id, input.table, input.column, input.key).await?,
        )
    }

    async fn duplicate_row_values(&self, _: &str, input: TableRow) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(catalog::duplicate_row_values(&self.workspace, id, input.table, input.key).await?)
    }

    async fn copy_rows(&self, _: &str, input: CopyRows) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        Ok(json!({ "text": catalog::copy_rows(&self.workspace, id, input).await? }))
    }

    async fn export_csv(&self, _: &str, input: CsvRequest) -> Result<Value, Issue> {
        let app = self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?;
        let id = self.workspace.current_connection()?.session_id;
        result(
            self.exports
                .pick(app, self.workspace.clone(), id, input.source)
                .await?,
        )
    }

    async fn export_json(&self, session: &str, input: TablePageArgs) -> Result<Value, Issue> {
        self.export_csv(
            session,
            CsvRequest {
                source: ExportSource::JsonTable {
                    request: input.request,
                },
            },
        )
        .await
    }

    async fn export_sql(&self, session: &str, input: SqlTableArgs) -> Result<Value, Issue> {
        self.export_csv(
            session,
            CsvRequest {
                source: ExportSource::SqlTable {
                    request: input.request,
                    contents: input.contents,
                },
            },
        )
        .await
    }

    async fn dump_database(&self, session: &str, input: DumpArgs) -> Result<Value, Issue> {
        self.export_csv(
            session,
            CsvRequest {
                source: ExportSource::Dump {
                    database: input.database,
                    tables: input.tables,
                    mode: input.mode,
                },
            },
        )
        .await
    }

    async fn export_status(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.exports.status())
    }

    async fn cancel_export(&self, _: &str, input: CsvId) -> Result<Value, Issue> {
        self.exports.cancel(&input.id)?;
        Ok(json!({}))
    }
}
