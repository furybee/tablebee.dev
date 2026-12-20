use std::io::Write;

use mysql_async::{Column, Value};
use rusqlite::types::ValueRef;
use schemars::JsonSchema;
use serde::Deserialize;

use crate::{
    catalog::{self, TableRef},
    database::{self, postgres, sqlite, DatabaseEngine},
    issue::{Issue, IssueCode},
};

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum RowFormat {
    Json,
    Csv,
    Insert,
}

#[derive(Clone)]
pub enum Cell<'a> {
    Null,
    Text(&'a str),
    Bytes(&'a [u8]),
    Scalar(String),
}

impl<'a> Cell<'a> {
    pub fn mysql(value: &'a Value, column: &Column) -> Self {
        match value {
            Value::NULL => Self::Null,
            Value::Bytes(bytes) if database::is_binary(column) => Self::Bytes(bytes),
            Value::Bytes(bytes) => std::str::from_utf8(bytes)
                .map(Self::Text)
                .unwrap_or(Self::Bytes(bytes)),
            _ => Self::Scalar(value.as_sql(true)),
        }
    }

    pub fn sqlite(value: ValueRef<'a>) -> Self {
        match value {
            ValueRef::Null => Self::Null,
            ValueRef::Blob(bytes) => Self::Bytes(bytes),
            ValueRef::Text(bytes) => std::str::from_utf8(bytes)
                .map(Self::Text)
                .unwrap_or(Self::Bytes(bytes)),
            ValueRef::Integer(value) => Self::Scalar(value.to_string()),
            ValueRef::Real(value) if value.is_infinite() => Self::Scalar(
                if value.is_sign_negative() {
                    "-9e999"
                } else {
                    "9e999"
                }
                .into(),
            ),
            ValueRef::Real(value) => Self::Scalar(value.to_string()),
        }
    }

    fn text(&self) -> Option<String> {
        match self {
            Self::Null => None,
            Self::Text(value) => Some((*value).into()),
            Self::Scalar(value) => Some(value.trim_matches('\'').into()),
            Self::Bytes(bytes) => {
                let mut encoded = b"0x".to_vec();
                let _ = hex(&mut encoded, bytes);
                String::from_utf8(encoded).ok()
            }
        }
    }

    fn write_sql(&self, out: &mut impl Write, engine: DatabaseEngine) -> std::io::Result<()> {
        match self {
            Self::Null => out.write_all(b"NULL"),
            Self::Scalar(value) => out.write_all(value.as_bytes()),
            Self::Bytes(bytes) => {
                out.write_all(b"X'")?;
                hex(out, bytes)?;
                out.write_all(b"'")
            }
            Self::Text(text) => match engine {
                DatabaseEngine::Mysql => {
                    out.write_all(b"CONVERT(X'")?;
                    hex(out, text.as_bytes())?;
                    out.write_all(b"' USING utf8mb4)")
                }
                DatabaseEngine::SingleStore => {
                    out.write_all(b"CAST(X'")?;
                    hex(out, text.as_bytes())?;
                    out.write_all(b"' AS CHAR)")
                }
                DatabaseEngine::Sqlite if text.contains('\0') => {
                    out.write_all(b"CAST(X'")?;
                    hex(out, text.as_bytes())?;
                    out.write_all(b"' AS TEXT)")
                }
                DatabaseEngine::Sqlite => quoted(out, text, false),
                DatabaseEngine::Postgres => quoted(out, text, true),
            },
        }
    }
}

fn quoted(out: &mut impl Write, text: &str, escapes: bool) -> std::io::Result<()> {
    if escapes {
        out.write_all(b"E")?;
    }
    out.write_all(b"'")?;
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        if ch == '\'' || (escapes && ch == '\\') {
            out.write_all(&text.as_bytes()[start..index])?;
            out.write_all(&[ch as u8; 2])?;
            start = index + 1;
        }
    }
    out.write_all(&text.as_bytes()[start..])?;
    out.write_all(b"'")
}

fn hex(out: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = [0; 4096];
    for chunk in bytes.chunks(buffer.len() / 2) {
        for (pair, byte) in buffer.chunks_exact_mut(2).zip(chunk) {
            pair[0] = DIGITS[usize::from(byte >> 4)];
            pair[1] = DIGITS[usize::from(byte & 15)];
        }
        out.write_all(&buffer[..chunk.len() * 2])?;
    }
    Ok(())
}

pub fn identifier(name: &str, engine: DatabaseEngine) -> String {
    match engine {
        DatabaseEngine::Mysql | DatabaseEngine::SingleStore => catalog::identifier(name),
        DatabaseEngine::Postgres => postgres::identifier(name),
        DatabaseEngine::Sqlite => sqlite::identifier(name),
    }
}

pub fn insert_prefix(
    table: &TableRef,
    names: &[String],
    engine: DatabaseEngine,
    qualified: bool,
) -> String {
    let table_name = if qualified {
        format!(
            "{}.{}",
            identifier(&table.schema, engine),
            identifier(&table.name, engine)
        )
    } else {
        identifier(&table.name, engine)
    };
    let names = names
        .iter()
        .map(|name| identifier(name, engine))
        .collect::<Vec<_>>()
        .join(", ");
    let identity = if engine == DatabaseEngine::Postgres {
        " OVERRIDING SYSTEM VALUE"
    } else {
        ""
    };
    format!("INSERT INTO {table_name} ({names}){identity} VALUES (")
}

pub fn write_insert<'a>(
    out: &mut impl Write,
    prefix: &str,
    engine: DatabaseEngine,
    cells: impl IntoIterator<Item = Cell<'a>>,
) -> std::io::Result<()> {
    out.write_all(prefix.as_bytes())?;
    for (index, value) in cells.into_iter().enumerate() {
        if index != 0 {
            out.write_all(b", ")?;
        }
        value.write_sql(out, engine)?;
    }
    out.write_all(b");\n")
}

pub fn write_json_row<'a>(
    out: &mut impl Write,
    names: impl Iterator<Item = &'a str>,
    cells: impl IntoIterator<Item = Cell<'a>>,
    first: bool,
) -> Result<(), Issue> {
    use serde::ser::{SerializeMap, Serializer};

    if !first {
        out.write_all(b",\n")?;
    }
    let encode = || -> Result<(), serde_json::Error> {
        let mut serializer = serde_json::Serializer::new(out);
        let mut map = serializer.serialize_map(None)?;
        for (name, cell) in names.zip(cells) {
            map.serialize_entry(name, &cell.text())?;
        }
        map.end()
    };
    encode().map_err(|error| Issue::detail(IssueCode::TemporaryStorage, error))
}

pub struct ClipboardRows {
    names: Vec<String>,
    prefix: String,
    format: RowFormat,
    engine: DatabaseEngine,
    out: Vec<u8>,
    count: usize,
}

impl ClipboardRows {
    pub fn new(
        table: &TableRef,
        names: Vec<String>,
        engine: DatabaseEngine,
        format: RowFormat,
    ) -> Result<Self, Issue> {
        let mut out = Vec::new();
        if matches!(format, RowFormat::Csv) {
            crate::export::csv_row(&mut out, names.iter().map(|name| Some(name.as_str())))?;
        }
        if matches!(format, RowFormat::Json) {
            out.write_all(b"[")?;
        }
        let prefix = insert_prefix(table, &names, engine, true);
        Ok(Self {
            names,
            prefix,
            format,
            engine,
            out,
            count: 0,
        })
    }

    pub fn push(&mut self, row: &[Cell<'_>]) -> Result<(), Issue> {
        match self.format {
            RowFormat::Insert => {
                write_insert(
                    &mut self.out,
                    &self.prefix,
                    self.engine,
                    row.iter().cloned(),
                )?;
            }
            RowFormat::Csv => {
                let values: Vec<_> = row.iter().map(Cell::text).collect();
                crate::export::csv_row(&mut self.out, values.iter().map(|value| value.as_deref()))?;
            }
            RowFormat::Json => write_json_row(
                &mut self.out,
                self.names.iter().map(String::as_str),
                row.iter().cloned(),
                self.count == 0,
            )?,
        }
        self.count += 1;
        if self.out.len() > crate::catalog::CSV_LIMIT {
            return Err(IssueCode::TransferLimit.into());
        }
        Ok(())
    }

    pub fn finish(mut self) -> Result<String, Issue> {
        if matches!(self.format, RowFormat::Json) {
            self.out.write_all(b"]")?;
        }
        String::from_utf8(self.out).map_err(|_| IssueCode::ExportUnavailable.into())
    }
}
