use std::fmt::Write as _;

use mysql_async::{consts::ColumnType, Column, Row, Value};

use super::ColumnInfo;
use crate::results::{MAX_CELL_BYTES, MAX_ROW_TEXT_BYTES};

pub fn column_info(column: &Column) -> ColumnInfo {
    ColumnInfo {
        name: column.name_str().into_owned(),
        kind: format!("{:?}", column.column_type())
            .trim_start_matches("MYSQL_TYPE_")
            .into(),
    }
}

pub fn preview_row(row: Row, columns: &[Column]) -> (Vec<Option<String>>, bool) {
    let mut remaining = MAX_ROW_TEXT_BYTES;
    let mut shortened = false;
    let values = row
        .unwrap()
        .into_iter()
        .zip(columns)
        .map(|(value, column)| {
            let text = match value {
                Value::NULL => return None,
                Value::Bytes(bytes) if is_binary(column) => {
                    let shown = bytes.len().min(24).min(remaining.saturating_sub(2) / 2);
                    shortened |= shown < bytes.len();
                    let mut text = String::with_capacity(shown * 2 + 5);
                    text.push_str("0x");
                    for byte in &bytes[..shown] {
                        let _ = write!(text, "{byte:02x}");
                    }
                    if shown < bytes.len() {
                        text.push('…');
                    }
                    remaining = remaining.saturating_sub(text.len());
                    return Some(text);
                }
                Value::Bytes(bytes) => {
                    let budget = MAX_CELL_BYTES.min(remaining);
                    let mut end = bytes.len().min(budget);
                    if end < bytes.len() {
                        while end > 0 && bytes[end] & 0b1100_0000 == 0b1000_0000 {
                            end -= 1;
                        }
                    }
                    let mut text = String::from_utf8_lossy(&bytes[..end]).into_owned();
                    if end < bytes.len() {
                        text.push('…');
                        shortened = true;
                    }
                    remaining = remaining.saturating_sub(text.len());
                    return Some(text);
                }
                // COM_QUERY normally receives Bytes or NULL. These variants also
                // keep their exact display representation if a driver uses them.
                Value::Int(number) => number.to_string(),
                Value::UInt(number) => number.to_string(),
                Value::Float(number) => number.to_string(),
                Value::Double(number) => number.to_string(),
                other => other.as_sql(true).trim_matches('\'').into(),
            };
            if text.len() > remaining {
                shortened = true;
                return Some("…".into());
            }
            remaining -= text.len();
            Some(text)
        })
        .collect();
    (values, shortened)
}

pub(crate) fn is_binary(column: &Column) -> bool {
    use ColumnType::*;
    column.character_set() == 63
        && matches!(
            column.column_type(),
            MYSQL_TYPE_STRING
                | MYSQL_TYPE_VAR_STRING
                | MYSQL_TYPE_VARCHAR
                | MYSQL_TYPE_BLOB
                | MYSQL_TYPE_TINY_BLOB
                | MYSQL_TYPE_MEDIUM_BLOB
                | MYSQL_TYPE_LONG_BLOB
                | MYSQL_TYPE_BIT
                | MYSQL_TYPE_GEOMETRY
        )
}

#[cfg(test)]
mod tests {
    use super::super::open;
    use super::*;
    use futures_util::StreamExt;
    use mysql_async::{prelude::Queryable, Opts};

    #[tokio::test]
    #[ignore = "requires a disposable MySQL server; see README"]
    async fn row_previews_bound_text_without_splitting_utf8_and_bound_binary_hex() {
        let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
        let mut connection = open(options).await.unwrap();
        let prefix = "x".repeat(MAX_CELL_BYTES - 1);
        let text = format!("{prefix}éfin");
        let mut result = connection
            .exec_iter(
                "SELECT CONVERT(? USING utf8mb4), CAST(? AS BINARY), NULL",
                (text, vec![0xab; 25]),
            )
            .await
            .unwrap();
        let mut stream = result.stream::<Row>().await.unwrap().unwrap();
        let columns = stream.columns();
        let (values, clipped) = preview_row(stream.next().await.unwrap().unwrap(), &columns);
        assert!(clipped);
        assert_eq!(
            values,
            vec![
                Some(format!("{prefix}…")),
                Some(format!("0x{}…", "ab".repeat(24))),
                None
            ]
        );
    }
}
