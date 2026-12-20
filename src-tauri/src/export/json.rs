use std::{
    io::Write,
    sync::atomic::{AtomicBool, Ordering},
};

use futures_util::StreamExt;
use mysql_async::{prelude::Protocol, QueryResult, Row};

use super::Job;
use crate::{
    catalog::{self, PageInput},
    database::ColumnInfo,
    issue::{Issue, IssueCode},
    transfer::{write_json_row, Cell},
};

struct JsonRows<'a, W> {
    writer: &'a mut W,
    job: &'a Job,
    count: u64,
}

impl<'a, W: Write> JsonRows<'a, W> {
    fn new(writer: &'a mut W, job: &'a Job) -> Result<Self, Issue> {
        writer.write_all(b"[")?;
        Ok(Self {
            writer,
            job,
            count: 0,
        })
    }

    fn row<'b>(
        &mut self,
        names: impl Iterator<Item = &'b str>,
        cells: impl IntoIterator<Item = Cell<'b>>,
    ) -> Result<bool, Issue> {
        write_json_row(self.writer, names, cells, self.count == 0)?;
        self.count += 1;
        if self.count % 128 == 0 {
            self.job.status.lock().unwrap().rows = self.count;
            return Ok(true);
        }
        Ok(false)
    }

    fn finish(self) -> Result<(), Issue> {
        self.writer.write_all(b"]\n")?;
        self.job.status.lock().unwrap().rows = self.count;
        Ok(())
    }
}

pub(super) fn sqlite(
    conn: &rusqlite::Connection,
    request: &PageInput,
    writer: &mut impl Write,
    job: &Job,
    cancelled: &AtomicBool,
) -> Result<(), Issue> {
    let selection = catalog::sqlite_table_query(conn, request, false)?;
    let mut statement = conn.prepare(&selection.sql)?;
    let mut rows = statement.query(rusqlite::params_from_iter(&selection.parameters))?;
    let mut out = JsonRows::new(writer, job)?;
    while !cancelled.load(Ordering::Relaxed) {
        let Some(row) = rows.next()? else { break };
        let values = (0..selection.columns.len())
            .map(|index| row.get_ref(index).map(Cell::sqlite))
            .collect::<Result<Vec<_>, _>>()?;
        out.row(
            selection.columns.iter().map(|column| column.name.as_str()),
            values,
        )?;
    }
    out.finish()
}

pub(super) async fn mysql<P: Protocol + Unpin>(
    mut result: QueryResult<'_, '_, P>,
    writer: &mut impl Write,
    job: &Job,
) -> Result<(), Issue> {
    let Some(mut rows) = result.stream::<Row>().await? else {
        return Err(IssueCode::ExportUnavailable.into());
    };
    let columns = rows.columns();
    let names = columns
        .iter()
        .map(|column| column.name_str())
        .collect::<Vec<_>>();
    let mut out = JsonRows::new(writer, job)?;
    while let Some(row) = rows.next().await {
        let row = row?.unwrap();
        let values = row
            .iter()
            .zip(columns.iter())
            .map(|(value, column)| Cell::mysql(value, column));
        if out.row(names.iter().map(|name| name.as_ref()), values)? {
            tokio::task::yield_now().await;
        }
    }
    out.finish()
}

pub(super) async fn postgres(
    rows: tokio_postgres::RowStream,
    columns: &[ColumnInfo],
    writer: &mut impl Write,
    job: &Job,
) -> Result<(), Issue> {
    tokio::pin!(rows);
    let mut out = JsonRows::new(writer, job)?;
    while let Some(row) = rows.next().await {
        let row = row?;
        let values = (0..row.len())
            .map(|index| {
                row.try_get::<_, Option<&str>>(index)
                    .map(|value| value.map_or(Cell::Null, Cell::Text))
            })
            .collect::<Result<Vec<_>, _>>()?;
        if out.row(columns.iter().map(|column| column.name.as_str()), values)? {
            tokio::task::yield_now().await;
        }
    }
    out.finish()
}
