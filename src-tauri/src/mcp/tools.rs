use std::sync::Arc;

use schemars::{schema_for, JsonSchema};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use serde_json::{json, Value};
use tauri::{Emitter, Manager};

use super::{Operation, Service};
use crate::{
    accounts::{self, AccessEdit, AccessKind, Account, AccountEdit},
    catalog::{
        self, CopyRows, CsvImport, IndexEdit, KeyValue, NewDatabase, PageInput, Routine,
        SchemaEdit, StagedChange, TableAction, TableRef,
    },
    database::{ConnectionInfo, ConnectionInput, DatabaseEngine},
    export::{CsvExports, ExportSource, SqlContents, SqlMode},
    issue::{Issue, IssueCode},
    query_tools::{self, Bindings},
    table_views::{self, SavedView},
    workspace,
};

#[derive(Deserialize, JsonSchema)]
struct Empty {}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
struct Connect {
    profile_id: String,
    connection: ConnectionInput,
}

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
struct DeleteView {
    table: TableRef,
    name: String,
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

macro_rules! define_tools {
    ($($name:ident($input:ty), $read:literal, $description:literal;)+) => {
        pub(super) fn tools() -> Vec<Value> {
            vec![$(json!({
                "name": stringify!($name), "description": $description,
                "inputSchema": schema_for!($input),
                "annotations": { "readOnlyHint": $read, "openWorldHint": true }
            })),+]
        }

        impl Service {
            pub(super) async fn call(self: &Arc<Self>, session: &str, name: &str, arguments: Value) -> Result<Value, Issue> {
                match name {
                    $(stringify!($name) => self.$name(session, args::<$input>(arguments)?).await,)+
                    _ => Err(Issue::detail(IssueCode::AppError, "Unknown TableBee tool")),
                }
            }
        }
    };
}

define_tools! {
    connection_info(Empty), true, "Get the current database connection, active namespace, and environment in the TableBee window.";
    list_profiles(Empty), true, "List connection profiles available during this TableBee session, without credentials.";
    test_connection(Connect), true, "Test a named MySQL connection without switching the window.";
    connect(Connect), false, "Open a database connection and remember the profile for this app session. For SQLite, set engine to sqlite and database to an absolute file path. Set createFile only to create a new file.";
    activate_profile(ProfileId), false, "Switch the TableBee window to a cached profile by profileId.";
    disconnect(Empty), false, "Disconnect the active database session in the TableBee window.";
    activate_database(Schema), false, "Select a database, or a schema within the active PostgreSQL database.";
    database_options(Empty), true, "List encodings and collations that can be chosen for a new database on the active server.";
    prepare_database(NewDatabase), true, "Review creating a database on MySQL, SingleStore or PostgreSQL. Omit encoding and collation to use the server defaults. For a new SQLite file, use connect with createFile.";
    list_objects(ListObjects), true, "List namespaces, tables, views and routines. Omit schema to use the active namespace. SQLite files use main.";
    list_columns(Table), true, "List column names and types for a table.";
    table_structure(Table), true, "Inspect column definitions, indexes, engine and CREATE TABLE or VIEW SQL.";
    table_page(TablePageArgs), true, "Browse a bounded page of table rows, with optional column selection, filters and sorting. Keys and editable cells are included.";
    routine_definition(RoutineArgs), true, "Get the SQL definition of a procedure or function.";
    prepare_query(Query), true, "Review a SQL statement or script and its destination before running it. For read-only SQL the client can apply the review directly.";
    list_queries(Empty), true, "List query IDs and cached results in the active TableBee connection.";
    query_status(QueryStatus), true, "Poll the state and available row counts of a running or completed query. With afterRevision, null means the status did not change.";
    query_page(QueryPage), true, "Read up to 100 available rows. The result set and page are zero-based.";
    sort_query(QuerySort), false, "Sort a finished result set's local index. Set column to null to restore original order. Indexes are zero-based.";
    cancel_query(QueryId), false, "Interrupt the running query identified by id.";
    release_query(QueryId), false, "Release the local cache for a finished query.";
    query_journal(Empty), true, "Read recent statements recorded through this MCP server for the active connection. Account credentials are masked.";
    prepare_table_changes(Changes), true, "Review grid inserts, updates and deletes before applying them in one transaction. Reuse typed keys from table_page.";
    preview_csv_import(CsvImport), true, "Validate CSV supplied as text, with a header, separator and optional mapping. Inspect rejected records before preparing an import.";
    prepare_csv_import(CsvImport), true, "Review validated CSV inserts into a table. Use apply_review after approval to apply the complete batch in a transaction.";
    list_accounts(AccountList), true, "Search and page server users and discover the available direct privileges.";
    account_schemas(Empty), true, "List databases that are visible for account grants.";
    account_detail(AccountArgs), true, "Inspect a server account and its direct privileges, with engine-specific login settings.";
    prepare_account(EditAccount), true, "Review an account change on the active MySQL, SingleStore or PostgreSQL connection. Passwords are excluded from the review.";
    list_access(AccessSearch), true, "Search roles on MySQL, PostgreSQL and SingleStore, or native groups on SingleStore.";
    access_detail(AccessArgs), true, "Read direct membership and role privileges for a role or SingleStore group.";
    prepare_access(EditAccess), true, "Review role or group creation, deletion, membership, or direct privilege changes before applying them.";
    prepare_index(EditIndex), true, "Validate and review creating, renaming or dropping a secondary index.";
    prepare_table_action(EditTable), true, "Review dropping a table or view, emptying a table, or cloning its columns and optionally rows. Cloning uses CREATE TABLE AS SELECT.";
    prepare_schema(EditSchema), true, "Review creating a table or adding, modifying or dropping columns and foreign keys.";
    explain_query(Query), true, "Get the JSON EXPLAIN plan for a single SELECT without executing it.";
    table_cell(TableCell), true, "Inspect a text or binary value by primary key, with a bounded preview and truncation flag.";
    copy_rows(CopyRows), true, "Format full rows as JSON, CSV or INSERT using the keys returned by table_page. Values reflect the server, including cells clipped in the grid.";
    duplicate_row_values(TableRow), true, "Read insertable values of a row by primary key. Supply a new key and use prepare_table_changes to review the insert.";
    export_csv(CsvRequest), false, "Open TableBee's local save dialog to export a table, SQL query or cached result as CSV.";
    export_json(TablePageArgs), false, "Stream a table as a JSON array to a file selected in TableBee. Row filters, sort and column selection apply.";
    export_sql(SqlTableArgs), false, "Export a table as SQL through the local save dialog. Choose structure, data, or both. Set dropExisting to include DROP IF EXISTS in the file, with mode omitted for DROP only. Row filters and sort apply to data.";
    dump_database(DumpArgs), false, "Save a restorable database dump, optionally with selected tables. A complete SQLite dump is a database file; other dumps are SQL. Use both for complete SQLite backups.";
    list_table_views(Table), true, "List saved filters, sort order and visible columns for the specified table.";
    save_table_view(SavedView), false, "Save or replace a named table view without changing database rows.";
    delete_table_view(DeleteView), false, "Remove a named table view.";
    export_status(Empty), true, "Get the current CSV export status and completed row count.";
    cancel_export(CsvId), false, "Cancel an in-progress CSV export.";
    apply_review(ReviewId), false, "Apply the previously reviewed operation on the same connection. For any database change obtain user approval before calling this tool.";
}

#[derive(Clone, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub(super) enum ConnectionEvent {
    Connected {
        info: ConnectionInfo,
        #[serde(rename = "profileId")]
        profile_id: String,
    },
    Disconnected,
    Database {
        #[serde(rename = "sessionId")]
        session_id: u64,
        schema: String,
    },
    Catalog {
        #[serde(rename = "sessionId")]
        session_id: u64,
    },
}

impl Service {
    pub(super) fn emit(&self, name: &str, payload: impl Serialize + Clone) {
        if let Some(app) = &self.app {
            let _ = app.emit(name, payload);
        }
    }

    pub(super) fn journal(&self, session_id: u64, source: &str, statements: Value) {
        {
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
        self.emit(
            "tablebee:mcp-journal",
            json!({ "sessionId": session_id, "source": source, "statements": statements }),
        );
    }

    async fn connection_info(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.workspace.current_connection()?)
    }

    async fn list_profiles(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        result(self.workspace.profiles())
    }

    async fn test_connection(&self, _: &str, input: Connect) -> Result<Value, Issue> {
        result(json!({ "version": workspace::test_connection(input.connection).await? }))
    }

    async fn connect(&self, _: &str, input: Connect) -> Result<Value, Issue> {
        if input.profile_id.trim().is_empty() || input.profile_id.len() > 255 {
            return Err(IssueCode::InvalidConnection.into());
        }
        let info =
            workspace::connect(&self.workspace, input.connection, input.profile_id.clone()).await?;
        self.emit(
            "tablebee:mcp-connection",
            ConnectionEvent::Connected {
                info: info.clone(),
                profile_id: input.profile_id,
            },
        );
        result(info)
    }

    async fn activate_profile(&self, _: &str, input: ProfileId) -> Result<Value, Issue> {
        let info = workspace::activate_profile(&self.workspace, input.profile_id.clone())
            .await?
            .ok_or(IssueCode::NotConnected)?;
        self.emit(
            "tablebee:mcp-connection",
            ConnectionEvent::Connected {
                info: info.clone(),
                profile_id: input.profile_id,
            },
        );
        result(info)
    }

    async fn disconnect(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        workspace::disconnect(&self.workspace).await?;
        self.emit("tablebee:mcp-connection", ConnectionEvent::Disconnected);
        Ok(json!({}))
    }

    async fn activate_database(&self, _: &str, input: Schema) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        workspace::activate_database(&self.workspace, id, input.schema.clone()).await?;
        self.emit(
            "tablebee:mcp-connection",
            ConnectionEvent::Database {
                session_id: id,
                schema: input.schema,
            },
        );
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
            app.state::<CsvExports>()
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

    async fn list_table_views(&self, _: &str, input: Table) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        result(table_views::list(
            self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?,
            &self.workspace,
            id,
            input.table,
        )?)
    }

    async fn save_table_view(&self, _: &str, input: SavedView) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        table_views::save(
            self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?,
            &self.workspace,
            id,
            input,
        )?;
        Ok(json!({}))
    }

    async fn delete_table_view(&self, _: &str, input: DeleteView) -> Result<Value, Issue> {
        let id = self.workspace.current_connection()?.session_id;
        table_views::delete(
            self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?,
            &self.workspace,
            id,
            input.table,
            &input.name,
        )?;
        Ok(json!({}))
    }

    async fn export_status(&self, _: &str, _: Empty) -> Result<Value, Issue> {
        let app = self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?;
        result(app.state::<CsvExports>().status())
    }

    async fn cancel_export(&self, _: &str, input: CsvId) -> Result<Value, Issue> {
        let app = self.app.as_ref().ok_or(IssueCode::ExportUnavailable)?;
        app.state::<CsvExports>().cancel(&input.id)?;
        Ok(json!({}))
    }
}
