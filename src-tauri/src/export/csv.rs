use std::{
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
};

use futures_util::StreamExt;
use mysql_async::{prelude::Protocol, Column, QueryResult, Row, Value};

use super::Job;
use crate::{
    catalog::{self, PageInput},
    database,
    issue::{Issue, IssueCode},
};

pub(crate) fn csv_row<'a>(
    writer: &mut impl Write,
    values: impl Iterator<Item = Option<&'a str>>,
) -> std::io::Result<()> {
    for (index, value) in values.enumerate() {
        if index != 0 {
            writer.write_all(b",")?;
        }
        if let Some(text) = value {
            csv_string(writer, text)?;
        } else {
            writer.write_all(b"\\N")?;
        }
    }
    writer.write_all(b"\r\n")
}

fn csv_string(writer: &mut impl Write, text: &str) -> std::io::Result<()> {
    writer.write_all(b"\"")?;
    let mut pieces = text.split('"');
    if let Some(first) = pieces.next() {
        writer.write_all(first.as_bytes())?;
    }
    for piece in pieces {
        writer.write_all(b"\"\"")?;
        writer.write_all(piece.as_bytes())?;
    }
    writer.write_all(b"\"")
}

fn csv_value(writer: &mut impl Write, value: Value, column: &Column) -> std::io::Result<()> {
    match value {
        Value::NULL => writer.write_all(b"\\N"),
        Value::Bytes(bytes) => {
            if !database::is_binary(column) {
                if let Ok(text) = std::str::from_utf8(&bytes) {
                    return csv_string(writer, text);
                }
            }
            csv_hex(writer, &bytes)
        }
        other => csv_string(writer, other.as_sql(true).trim_matches('\'')),
    }
}

fn csv_hex(writer: &mut impl Write, bytes: &[u8]) -> std::io::Result<()> {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut buffer = [0; 4096];
    writer.write_all(b"\"0x")?;
    for chunk in bytes.chunks(buffer.len() / 2) {
        for (pair, byte) in buffer.chunks_exact_mut(2).zip(chunk) {
            pair[0] = HEX[usize::from(byte >> 4)];
            pair[1] = HEX[usize::from(byte & 0x0f)];
        }
        writer.write_all(&buffer[..chunk.len() * 2])?;
    }
    writer.write_all(b"\"")
}

pub(super) fn stream_sqlite_csv(
    conn: &rusqlite::Connection,
    request: &PageInput,
    writer: &mut impl Write,
    job: &Job,
    cancelled: &AtomicBool,
) -> Result<(), Issue> {
    use rusqlite::types::ValueRef;

    let selection = catalog::sqlite_table_query(conn, request, false)?;
    let mut statement = conn.prepare(&selection.sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(&selection.parameters))?;
    csv_row(
        writer,
        selection
            .columns
            .iter()
            .map(|column| Some(column.name.as_str())),
    )?;
    let mut written = 0;
    while !cancelled.load(Ordering::Relaxed) {
        let Some(row) = rows.next()? else { break };
        for index in 0..selection.columns.len() {
            if index != 0 {
                writer.write_all(b",")?;
            }
            match row.get_ref(index)? {
                ValueRef::Null => writer.write_all(b"\\N")?,
                ValueRef::Integer(number) => csv_string(writer, &number.to_string())?,
                ValueRef::Real(number) => csv_string(writer, &number.to_string())?,
                ValueRef::Blob(bytes) => csv_hex(writer, bytes)?,
                ValueRef::Text(bytes) => match std::str::from_utf8(bytes) {
                    Ok(text) => csv_string(writer, text)?,
                    Err(_) => csv_hex(writer, bytes)?,
                },
            }
        }
        writer.write_all(b"\r\n")?;
        written += 1;
        if written % 128 == 0 {
            job.status.lock().unwrap().rows = written;
        }
    }
    job.status.lock().unwrap().rows = written;
    Ok(())
}

pub(super) async fn stream_csv<P: Protocol + Unpin>(
    mut result: QueryResult<'_, '_, P>,
    writer: &mut impl Write,
    job: &Job,
) -> Result<(), Issue> {
    let Some(mut rows) = result.stream::<Row>().await? else {
        return Err(IssueCode::ExportUnavailable.into());
    };
    let columns = rows.columns();
    if columns.is_empty() {
        return Err(IssueCode::ExportUnavailable.into());
    }
    let names: Vec<_> = columns.iter().map(|column| column.name_str()).collect();
    csv_row(writer, names.iter().map(|name| Some(name.as_ref())))?;
    let mut count = 0;
    while let Some(row) = rows.next().await {
        for (index, (value, column)) in row?.unwrap().into_iter().zip(columns.iter()).enumerate() {
            if index != 0 {
                writer.write_all(b",")?;
            }
            csv_value(writer, value, column)?;
        }
        writer.write_all(b"\r\n")?;
        count += 1;
        if count % 128 == 0 {
            job.status.lock().unwrap().rows = count;
            tokio::task::yield_now().await;
        }
    }
    job.status.lock().unwrap().rows = count;
    Ok(())
}

pub(super) async fn stream_postgres_csv(
    rows: tokio_postgres::RowStream,
    columns: &[database::ColumnInfo],
    writer: &mut impl Write,
    job: &Job,
) -> Result<(), Issue> {
    csv_row(
        writer,
        columns.iter().map(|column| Some(column.name.as_str())),
    )?;
    tokio::pin!(rows);
    let mut count = 0;
    while let Some(row) = rows.next().await {
        let row = row?;
        csv_row(
            writer,
            (0..row.len()).map(|index| row.get::<_, Option<&str>>(index)),
        )?;
        count += 1;
        if count % 128 == 0 {
            job.status.lock().unwrap().rows = count;
            tokio::task::yield_now().await;
        }
    }
    job.status.lock().unwrap().rows = count;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_preserves_null_empty_fields_quotes_and_line_endings() {
        let mut out = Vec::new();
        csv_row(
            &mut out,
            [None, Some(""), Some("\\N"), Some("a,\"b\"\r\nc")].into_iter(),
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\\N,\"\",\"\\N\",\"a,\"\"b\"\"\r\nc\"\r\n"
        );
    }
}
