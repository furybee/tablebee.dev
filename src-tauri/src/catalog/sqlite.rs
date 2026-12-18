use rusqlite::{Connection, OptionalExtension};

use super::{Field, ForeignKey, IndexField, Structure, TableRef};
use crate::{
    database::{
        sqlite::{require_schema, SCHEMA},
        ColumnInfo,
    },
    issue::{Issue, IssueCode},
};

impl TableRef {
    pub(super) fn sqlite_name(&self) -> String {
        format!("main.{}", crate::database::sqlite::identifier(&self.name))
    }
}

pub fn columns(conn: &Connection, table: &TableRef) -> Result<Vec<ColumnInfo>, Issue> {
    Ok(fields(conn, table)?
        .into_iter()
        .map(|(field, _)| ColumnInfo {
            name: field.name,
            kind: field.kind,
        })
        .collect())
}

pub(super) fn fields(conn: &Connection, table: &TableRef) -> Result<Vec<(Field, i64)>, Issue> {
    require_schema(&table.schema)?;
    let mut query = conn.prepare(
        "SELECT cid, name, type, \"notnull\", dflt_value, pk, hidden
         FROM pragma_table_xinfo(?1, 'main') WHERE hidden <> 1 ORDER BY cid",
    )?;
    let fields = query
        .query_map([&table.name], |row| {
            let kind: String = row.get(2)?;
            let pk: i64 = row.get(5)?;
            let hidden: i64 = row.get(6)?;
            Ok((
                Field {
                    name: row.get(1)?,
                    data_type: kind.to_ascii_lowercase(),
                    kind,
                    binding_type: None,
                    nullable: !row.get::<_, bool>(3)?,
                    default_value: row.get(4)?,
                    extra: match hidden {
                        2 => "VIRTUAL",
                        3 => "STORED",
                        _ => "",
                    }
                    .into(),
                    collation: None,
                    charset: None,
                    comment: String::new(),
                    ordinal: row.get::<_, u32>(0)? as u64 + 1,
                    primary: pk > 0,
                    generated: hidden > 1,
                },
                pk,
            ))
        })?
        .collect::<Result<Vec<_>, _>>()?;
    if fields.is_empty() {
        return Err(IssueCode::ObjectUnavailable.into());
    }
    Ok(fields)
}

pub(super) fn writable(conn: &Connection, table: &TableRef) -> Result<bool, Issue> {
    require_schema(&table.schema)?;
    Ok(conn.query_row(
        "SELECT type = 'table' FROM pragma_table_list WHERE schema = 'main' AND name = ?1 COLLATE NOCASE",
        [&table.name], |row| row.get::<_, bool>(0),
    ).optional()?.unwrap_or(false))
}

pub(super) fn describe(conn: &Connection, table: &TableRef, ddl: bool) -> Result<Structure, Issue> {
    let fields = fields(conn, table)?
        .into_iter()
        .map(|(field, _)| field)
        .collect();
    let (kind, definition): (String, Option<String>) = conn
        .query_row(
            "SELECT type, sql FROM main.sqlite_schema
         WHERE name = ?1 COLLATE NOCASE AND type IN ('table', 'view')",
            [&table.name],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .optional()?
        .ok_or(IssueCode::ObjectUnavailable)?;
    let mut indexes = conn.prepare(
        "SELECT i.name, x.name, x.seqno, i.\"unique\", i.origin, x.\"desc\"
         FROM pragma_index_list(?1, 'main') AS i, pragma_index_xinfo(i.name, 'main') AS x
         WHERE x.key = 1 ORDER BY i.name, x.seqno",
    )?;
    let indexes = indexes
        .query_map([&table.name], |row| {
            let origin: String = row.get(4)?;
            Ok(IndexField {
                name: row.get(0)?,
                column: row.get(1)?,
                sequence: row.get::<_, u32>(2)? as u64 + 1,
                unique: row.get(3)?,
                kind: if origin == "pk" {
                    "PRIMARY KEY"
                } else {
                    "INDEX"
                }
                .into(),
                direction: Some(
                    if row.get::<_, bool>(5)? {
                        "DESC"
                    } else {
                        "ASC"
                    }
                    .into(),
                ),
                prefix: None,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    let mut foreign_keys = conn.prepare(
        "SELECT f.id, f.seq, f.\"from\", f.\"table\", COALESCE(f.\"to\",
             (SELECT p.name FROM pragma_table_info(f.\"table\", 'main') AS p WHERE p.pk = f.seq + 1), ''),
             f.on_delete, f.on_update
         FROM pragma_foreign_key_list(?1, 'main') AS f ORDER BY f.id, f.seq",
    )?;
    let foreign_keys = foreign_keys
        .query_map([&table.name], |row| {
            Ok(ForeignKey {
                name: format!("fk_{}", row.get::<_, i64>(0)?),
                position: row.get::<_, u32>(1)? as u64 + 1,
                column: row.get(2)?,
                referenced_schema: SCHEMA.into(),
                referenced_table: row.get(3)?,
                referenced_column: row.get(4)?,
                on_delete: row.get(5)?,
                on_update: row.get(6)?,
            })
        })?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Structure {
        fields,
        indexes,
        ddl: if ddl {
            definition.unwrap_or_default()
        } else {
            String::new()
        },
        engine: None,
        collation: None,
        kind: if kind == "view" { "VIEW" } else { "BASE TABLE" }.into(),
        estimated: None,
        writable: writable(conn, table)?,
        foreign_keys,
    })
}
