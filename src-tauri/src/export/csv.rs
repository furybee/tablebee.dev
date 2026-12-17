use std::io::Write;

use futures_util::StreamExt;
use mysql_async::{prelude::Protocol, Column, QueryResult, Row, Value};

use super::Job;
use crate::{
    database,
    issue::{Issue, IssueCode},
};

pub(super) fn csv_row<'a>(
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
            writer.write_all(b"\"0x")?;
            for byte in bytes {
                write!(writer, "{byte:02x}")?;
            }
            writer.write_all(b"\"")
        }
        other => csv_string(writer, other.as_sql(true).trim_matches('\'')),
    }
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
