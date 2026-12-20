use tauri::{ipc::Response, AppHandle, State};
use tauri_plugin_dialog::DialogExt;
use tokio::io::AsyncReadExt;

use crate::accounts::{
    self, AccessDetail, AccessEdit, AccessKind, AccessList, Account, AccountDetail, AccountEdit,
    AccountList, AccountOutcome, AccountSchemas,
};
use crate::catalog::{
    self, Mutation, PageInput, Routine, RoutineDefinition, StagedChange, Structure, TablePage,
    TableRef,
};
use crate::catalog::{CellDetail, KeyValue, SchemaEdit};
use crate::catalog::{DdlOutcome, DdlPreview, IndexEdit, TableAction};
use crate::database::{ColumnInfo, ConnectionInfo, ConnectionInput, ObjectList};
use crate::issue::{Issue, IssueCode};
use crate::workspace::{self, QueryStatus, Workspace};

#[tauri::command]
pub async fn pick_import_csv(app: AppHandle) -> Result<Option<String>, Issue> {
    let (send, receive) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("CSV", &["csv", "tsv"])
        .pick_file(move |path| {
            let _ = send.send(path);
        });
    let Some(path) = receive.await.map_err(|_| IssueCode::InvalidCsv)? else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|_| IssueCode::InvalidCsv)?;
    let mut buffer = Vec::new();
    tokio::fs::File::open(path)
        .await?
        .take(catalog::CSV_LIMIT as u64 + 1)
        .read_to_end(&mut buffer)
        .await?;
    if buffer.len() > catalog::CSV_LIMIT {
        return Err(IssueCode::CsvLimit.into());
    }
    Ok(Some(
        String::from_utf8(buffer).map_err(|_| IssueCode::InvalidCsv)?,
    ))
}

#[tauri::command]
pub async fn preview_csv_import(
    state: State<'_, Workspace>,
    session_id: u64,
    input: catalog::CsvImport,
) -> Result<catalog::ImportPreview, Issue> {
    catalog::preview_csv_import(&state, session_id, input).await
}

#[tauri::command]
pub async fn copy_rows(
    state: State<'_, Workspace>,
    session_id: u64,
    input: catalog::CopyRows,
) -> Result<String, Issue> {
    catalog::copy_rows(&state, session_id, input).await
}

#[tauri::command]
pub async fn database_options(
    state: State<'_, Workspace>,
    session_id: u64,
) -> Result<catalog::DatabaseOptions, Issue> {
    catalog::database_options(&state, session_id).await
}

#[tauri::command]
pub async fn create_database(
    state: State<'_, Workspace>,
    session_id: u64,
    database: catalog::NewDatabase,
) -> Result<DdlOutcome, Issue> {
    catalog::create_database(&state, session_id, database, None).await
}

#[tauri::command]
pub async fn prepare_table_action(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    edit: TableAction,
) -> Result<DdlPreview, Issue> {
    catalog::prepare_table_action(&state, session_id, table, &edit).await
}

#[tauri::command]
pub async fn apply_table_action(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    edit: TableAction,
    reviewed: DdlPreview,
) -> Result<DdlOutcome, Issue> {
    catalog::apply_table_action(&state, session_id, table, &edit, &reviewed).await
}

#[tauri::command]
pub async fn prepare_schema(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    edit: SchemaEdit,
) -> Result<DdlPreview, Issue> {
    catalog::prepare_schema(&state, session_id, table, &edit).await
}

#[tauri::command]
pub async fn apply_schema(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    edit: SchemaEdit,
    reviewed: DdlPreview,
) -> Result<DdlOutcome, Issue> {
    catalog::apply_schema(&state, session_id, table, &edit, &reviewed).await
}

#[tauri::command]
pub async fn table_cell(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    column: String,
    key: Vec<KeyValue>,
) -> Result<CellDetail, Issue> {
    catalog::table_cell(&state, session_id, table, column, key).await
}

#[tauri::command]
pub async fn duplicate_row_values(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    key: Vec<KeyValue>,
) -> Result<std::collections::HashMap<String, Option<String>>, Issue> {
    catalog::duplicate_row_values(&state, session_id, table, key).await
}

#[tauri::command]
pub async fn prepare_index(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    edit: IndexEdit,
) -> Result<DdlPreview, Issue> {
    catalog::prepare_index(&state, session_id, table, &edit).await
}

#[tauri::command]
pub async fn apply_index(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
    edit: IndexEdit,
    reviewed: DdlPreview,
) -> Result<DdlOutcome, Issue> {
    catalog::apply_index(&state, session_id, table, &edit, &reviewed).await
}

#[tauri::command]
pub async fn connect(
    state: State<'_, Workspace>,
    input: ConnectionInput,
    profile_id: String,
    remember_password: Option<bool>,
) -> Result<ConnectionInfo, Issue> {
    workspace::connect_with_credentials(&state, input, profile_id, remember_password).await
}

#[tauri::command]
pub async fn activate_profile(
    state: State<'_, Workspace>,
    profile_id: String,
) -> Result<Option<ConnectionInfo>, Issue> {
    workspace::activate_profile(&state, profile_id).await
}

#[tauri::command]
pub async fn test_connection(
    mut input: ConnectionInput,
    saved_profile: Option<String>,
) -> Result<String, Issue> {
    if let Some(profile) = saved_profile.filter(|_| input.password.is_empty()) {
        input.password = workspace::saved_password(&input, &profile)
            .await?
            .unwrap_or_default();
    }
    workspace::test_connection(input).await
}

#[tauri::command]
pub async fn pick_tls_ca(app: AppHandle) -> Result<Option<String>, Issue> {
    let (send, receive) = tokio::sync::oneshot::channel();
    app.dialog()
        .file()
        .add_filter("CA certificate", &["pem", "crt", "cer", "der"])
        .pick_file(move |path| {
            let _ = send.send(path);
        });
    let selected = receive.await.map_err(|_| IssueCode::CertificateFile)?;
    selected
        .map(|path| {
            path.into_path()
                .map_err(|error| Issue::detail(IssueCode::CertificateFile, error))
        })
        .transpose()
        .map(|path| path.map(|path| path.to_string_lossy().into_owned()))
}

#[tauri::command]
pub async fn pick_sqlite_file(app: AppHandle, create: bool) -> Result<Option<String>, Issue> {
    let (send, receive) = tokio::sync::oneshot::channel();
    let picker = app.dialog().file();
    let selected = move |path| {
        let _ = send.send(path);
    };
    if create {
        picker
            .set_file_name("database.sqlite")
            .add_filter("SQLite", &["sqlite", "sqlite3", "db"])
            .save_file(selected);
    } else {
        picker.pick_file(selected);
    }
    let path: Option<tauri_plugin_dialog::FilePath> =
        receive.await.map_err(|_| IssueCode::SqliteFile)?;
    path.map(|path| {
        let path = path
            .into_path()
            .map_err(|error| Issue::detail(IssueCode::SqliteFile, error))?;
        path.into_os_string()
            .into_string()
            .map_err(|_| IssueCode::SqliteFile.into())
    })
    .transpose()
}

#[tauri::command]
pub async fn browser_columns(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
) -> Result<Vec<ColumnInfo>, Issue> {
    workspace::browser_columns(&state, session_id, table).await
}

#[tauri::command]
pub async fn disconnect(state: State<'_, Workspace>) -> Result<(), Issue> {
    workspace::disconnect(&state).await
}

#[tauri::command]
pub async fn list_objects(
    state: State<'_, Workspace>,
    schema: Option<String>,
) -> Result<ObjectList, Issue> {
    workspace::list_objects(&state, schema).await
}

#[tauri::command]
pub async fn list_columns(
    state: State<'_, Workspace>,
    schema: String,
    table: String,
) -> Result<Vec<String>, Issue> {
    workspace::list_columns(&state, schema, table).await
}

#[tauri::command]
pub async fn start_query(
    state: State<'_, Workspace>,
    sql: String,
    previous: Option<u64>,
    parameters: Option<crate::query_tools::Bindings>,
) -> Result<u64, Issue> {
    workspace::start_query(&state, sql, previous, parameters).await
}

#[tauri::command]
pub async fn explain_query(
    state: State<'_, Workspace>,
    session_id: u64,
    sql: String,
    parameters: crate::query_tools::Bindings,
) -> Result<serde_json::Value, Issue> {
    crate::query_tools::explain(&state, session_id, sql, parameters).await
}

#[tauri::command]
pub fn cancel_query(state: State<'_, Workspace>, id: u64) -> Result<(), Issue> {
    workspace::cancel_query(&state, id)
}

#[tauri::command]
pub fn query_status(
    state: State<'_, Workspace>,
    id: u64,
    after_revision: u64,
) -> Result<Option<QueryStatus>, Issue> {
    workspace::query_status(&state, id, after_revision)
}

#[tauri::command]
pub fn release_query(state: State<'_, Workspace>, id: u64) {
    workspace::release_query(&state, id)
}

#[tauri::command]
pub async fn activate_database(
    state: State<'_, Workspace>,
    session_id: u64,
    schema: String,
) -> Result<(), Issue> {
    workspace::activate_database(&state, session_id, schema).await
}

#[tauri::command]
pub async fn sort_query(
    state: State<'_, Workspace>,
    id: u64,
    set: usize,
    column: Option<usize>,
    descending: bool,
) -> Result<(), Issue> {
    workspace::sort_query(&state, id, set, column, descending).await
}

#[tauri::command]
pub async fn read_page(
    state: State<'_, Workspace>,
    id: u64,
    set: usize,
    page: u64,
) -> Result<Response, Issue> {
    workspace::read_page(&state, id, set, page)
        .await
        .map(Response::new)
}

#[tauri::command]
pub async fn table_structure(
    state: State<'_, Workspace>,
    session_id: u64,
    table: TableRef,
) -> Result<Structure, Issue> {
    catalog::table_structure(&state, session_id, table).await
}

#[tauri::command]
pub async fn table_page(
    state: State<'_, Workspace>,
    session_id: u64,
    request: PageInput,
) -> Result<TablePage, Issue> {
    catalog::table_page(&state, session_id, request).await
}

#[tauri::command]
pub async fn apply_table_changes(
    state: State<'_, Workspace>,
    session_id: u64,
    changes: Vec<StagedChange>,
) -> Result<Mutation, Issue> {
    catalog::apply_table_changes(&state, session_id, changes).await
}

#[tauri::command]
pub async fn routine_definition(
    state: State<'_, Workspace>,
    session_id: u64,
    routine: Routine,
) -> Result<RoutineDefinition, Issue> {
    catalog::routine_definition(&state, session_id, routine).await
}

#[tauri::command]
pub async fn list_accounts(
    state: State<'_, Workspace>,
    session_id: u64,
    search: String,
    page: u32,
) -> Result<AccountList, Issue> {
    accounts::list_accounts(&state, session_id, search, page).await
}

#[tauri::command]
pub async fn account_schemas(
    state: State<'_, Workspace>,
    session_id: u64,
) -> Result<AccountSchemas, Issue> {
    accounts::account_schemas(&state, session_id).await
}

#[tauri::command]
pub async fn account_detail(
    state: State<'_, Workspace>,
    session_id: u64,
    account: Account,
) -> Result<AccountDetail, Issue> {
    accounts::account_detail(&state, session_id, account).await
}

#[tauri::command]
pub async fn edit_account(
    state: State<'_, Workspace>,
    session_id: u64,
    edit: AccountEdit,
) -> Result<AccountOutcome, Issue> {
    accounts::edit_account(&state, session_id, edit).await
}

#[tauri::command]
pub async fn list_access(
    state: State<'_, Workspace>,
    session_id: u64,
    kind: AccessKind,
    search: String,
    page: u32,
) -> Result<AccessList, Issue> {
    accounts::list_access(&state, session_id, kind, search, page).await
}

#[tauri::command]
pub async fn access_detail(
    state: State<'_, Workspace>,
    session_id: u64,
    kind: AccessKind,
    principal: Account,
) -> Result<AccessDetail, Issue> {
    accounts::access_detail(&state, session_id, kind, principal).await
}

#[tauri::command]
pub async fn edit_access(
    state: State<'_, Workspace>,
    session_id: u64,
    kind: AccessKind,
    edit: AccessEdit,
) -> Result<AccountOutcome, Issue> {
    accounts::edit_access(&state, session_id, kind, edit).await
}
