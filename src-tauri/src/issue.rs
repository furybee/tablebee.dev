use serde::Serialize;

#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum IssueCode {
    InvalidConnection,
    ExpectedSingleStore,
    MysqlOnly,
    CertificateFile,
    ConnectionTimeout,
    ExplorerTimeout,
    CancellationTimeout,
    Busy,
    DisconnectBusy,
    NotConnected,
    SqlEmpty,
    SqlTooLong,
    ResultUnavailable,
    InvalidPage,
    PageUnavailable,
    TemporaryStorage,
    MysqlError,
    PostgresError,
    PostgresParameters,
    SqliteError,
    SqliteFile,
    SqliteFileExists,
    AppError,
    Cancelled,
    CancelUnconfirmed,
    ColumnLimit,
    SetLimit,
    CacheLimit,
    ObjectUnavailable,
    DefinitionUnavailable,
    InvalidFilter,
    InvalidFilterValue,
    InvalidChange,
    InvalidChangeValue,
    MissingPrimaryKey,
    ReadOnlyTable,
    ChangeConflict,
    InvalidAccount,
    InvalidAccountGrant,
    AccountUnavailable,
    AccountsUnavailable,
    AccountReadError,
    AccountConflict,
    AccountGrantLimit,
    AccountSchemaUnavailable,
    AccountPasswordPolicy,
    AccountPasswordRejected,
    AccountOutcomeUnknown,
    InvalidIndex,
    InvalidIndexColumn,
    IndexExists,
    IndexChanged,
    McpPort,
    McpBind,
    McpTargetChanged,
    McpReview,
    McpProfileInvalid,
    McpProfileDenied,
    McpConnectionUnavailable,
    ReadOnlyConnection,
    SshConnection,
    CredentialStore,
    ExportUnavailable,
    ExportCancelled,
    ExplainUnavailable,
    QueryParameter,
    InvalidSchemaEdit,
    InvalidDatabaseName,
    InvalidSingleStoreDatabaseName,
    InvalidDatabaseOptions,
    DatabaseCreationUnavailable,
    InvalidCsv,
    CsvLimit,
    TransferLimit,
    DumpUtility,
    DumpFailed,
    InvalidViewName,
}

#[derive(Clone, Debug, Serialize)]
pub struct Issue {
    pub code: IssueCode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl Issue {
    pub fn detail(code: IssueCode, detail: impl ToString) -> Self {
        Self {
            code,
            detail: Some(detail.to_string()),
        }
    }
}

impl From<IssueCode> for Issue {
    fn from(code: IssueCode) -> Self {
        Self { code, detail: None }
    }
}

impl std::fmt::Display for Issue {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(detail) => formatter.write_str(detail),
            None => write!(formatter, "{:?}", self.code),
        }
    }
}

impl From<mysql_async::Error> for Issue {
    fn from(error: mysql_async::Error) -> Self {
        Self::detail(IssueCode::MysqlError, error)
    }
}

impl From<tokio_postgres::Error> for Issue {
    fn from(error: tokio_postgres::Error) -> Self {
        if let Some(server) = error.as_db_error() {
            return Self::detail(IssueCode::PostgresError, server.message());
        }
        let detail = std::error::Error::source(&error)
            .map_or_else(|| error.to_string(), |source| format!("{error}: {source}"));
        Self::detail(IssueCode::PostgresError, detail)
    }
}

impl From<std::io::Error> for Issue {
    fn from(error: std::io::Error) -> Self {
        Self::detail(IssueCode::TemporaryStorage, error)
    }
}

impl From<rusqlite::Error> for Issue {
    fn from(error: rusqlite::Error) -> Self {
        if error.sqlite_error_code() == Some(rusqlite::ErrorCode::ReadOnly) {
            return IssueCode::ReadOnlyConnection.into();
        }
        Self::detail(IssueCode::SqliteError, error)
    }
}
