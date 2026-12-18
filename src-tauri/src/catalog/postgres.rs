use tokio_postgres::Client;

use super::{
    Field, ForeignKey, IndexField, Routine, RoutineDefinition, RoutineKind, Structure, TableRef,
};
use crate::{
    database::postgres::identifier,
    issue::{Issue, IssueCode},
    results::MAX_COLUMNS,
};

pub(super) fn table_name(table: &TableRef) -> String {
    format!("{}.{}", identifier(&table.schema), identifier(&table.name))
}

pub(super) async fn describe(
    client: &(impl tokio_postgres::GenericClient + Sync),
    table: &TableRef,
    include_definition: bool,
) -> Result<Structure, Issue> {
    let relation = client
        .query_opt(
            "SELECT c.oid, CASE c.relkind WHEN 'v' THEN 'VIEW' WHEN 'm' THEN 'MATERIALIZED VIEW'
         WHEN 'f' THEN 'FOREIGN TABLE' ELSE 'BASE TABLE' END, NULLIF(c.reltuples, -1)::bigint,
         (c.relkind = 'p' OR (c.relkind = 'r' AND NOT EXISTS
            (SELECT 1 FROM pg_catalog.pg_inherits h WHERE h.inhparent = c.oid)))
            AND pg_catalog.has_table_privilege(c.oid, 'INSERT, UPDATE, DELETE'),
         COALESCE((SELECT i.indnkeyatts FROM pg_catalog.pg_index i WHERE i.indrelid = c.oid AND i.indisprimary), 0)::smallint
         FROM pg_catalog.pg_class c JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace
         WHERE n.nspname = $1 AND c.relname = $2 AND c.relkind IN ('r', 'v', 'm', 'f', 'p')",
            &[&table.schema, &table.name],
        )
        .await?
        .ok_or(IssueCode::ObjectUnavailable)?;
    let oid: u32 = relation.get(0);
    let kind: String = relation.get(1);
    let estimated = relation
        .get::<_, Option<i64>>(2)
        .and_then(|value| u64::try_from(value).ok());
    let columns = client.query(
        "SELECT a.attname::text, pg_catalog.format_type(a.atttypid, a.atttypmod), t.typname::text,
         NOT a.attnotnull, pg_catalog.pg_get_expr(d.adbin, d.adrelid), co.collname::text,
         COALESCE(pg_catalog.col_description(a.attrelid, a.attnum), ''), a.attnum,
         EXISTS (SELECT 1 FROM pg_catalog.pg_index i WHERE i.indrelid = a.attrelid
                 AND i.indisprimary AND a.attnum = ANY(i.indkey)), a.attgenerated <> '' OR a.attidentity = 'a', pg_catalog.format_type(a.atttypid, NULL)
         FROM pg_catalog.pg_attribute a JOIN pg_catalog.pg_type t ON t.oid = a.atttypid
         LEFT JOIN pg_catalog.pg_attrdef d ON d.adrelid = a.attrelid AND d.adnum = a.attnum
         LEFT JOIN pg_catalog.pg_collation co ON co.oid = a.attcollation
         WHERE a.attrelid = $1 AND a.attnum > 0 AND NOT a.attisdropped
           AND pg_catalog.has_column_privilege(a.attrelid, a.attnum, 'SELECT') ORDER BY a.attnum LIMIT 513",
        &[&oid],
    ).await?;
    if columns.len() > MAX_COLUMNS {
        return Err(IssueCode::ColumnLimit.into());
    }
    let mut fields: Vec<Field> = columns
        .into_iter()
        .map(|row| Field {
            name: row.get(0),
            kind: row.get(1),
            binding_type: Some(row.get(10)),
            data_type: row.get(2),
            nullable: row.get(3),
            default_value: row.get(4),
            extra: String::new(),
            collation: row.get(5),
            charset: None,
            comment: row.get(6),
            ordinal: u64::from(row.get::<_, i16>(7) as u16),
            primary: row.get(8),
            generated: row.get(9),
        })
        .collect();
    if fields.iter().filter(|field| field.primary).count() != relation.get::<_, i16>(4) as usize {
        for field in &mut fields {
            field.primary = false;
        }
    }
    let indexes = if include_definition {
        client.query(
            "SELECT c.relname::text, pg_catalog.pg_get_indexdef(i.indexrelid, part.pos::integer, true),
             part.pos, i.indisunique, m.amname::text
             FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class c ON c.oid = i.indexrelid
             JOIN pg_catalog.pg_am m ON m.oid = c.relam
             CROSS JOIN LATERAL unnest(i.indkey) WITH ORDINALITY AS part(attnum, pos)
             WHERE i.indrelid = $1 ORDER BY c.relname, part.pos LIMIT 2000",
            &[&oid],
        ).await?.into_iter().map(|row| IndexField {
            name: row.get(0), column: row.get(1), sequence: row.get::<_, i64>(2) as u64,
            unique: row.get(3), kind: row.get(4), direction: None, prefix: None,
        }).collect()
    } else {
        Vec::new()
    };
    let ddl = if include_definition && matches!(kind.as_str(), "VIEW" | "MATERIALIZED VIEW") {
        let body: String = client
            .query_one("SELECT pg_catalog.pg_get_viewdef($1, true)", &[&oid])
            .await?
            .get(0);
        format!("CREATE {kind} {} AS\n{body}", table_name(table))
    } else {
        String::new()
    };
    let foreign_keys = if include_definition {
        client.query(
            "SELECT k.conname::text, source.attname::text, part.position, ns.nspname::text,
             target.relname::text, referenced.attname::text, k.confdeltype::text, k.confupdtype::text
             FROM pg_catalog.pg_constraint k
             JOIN pg_catalog.pg_class target ON target.oid = k.confrelid
             JOIN pg_catalog.pg_namespace ns ON ns.oid = target.relnamespace
             CROSS JOIN LATERAL pg_catalog.generate_subscripts(k.conkey, 1) AS part(position)
             JOIN pg_catalog.pg_attribute source ON source.attrelid = k.conrelid AND source.attnum = k.conkey[part.position]
             JOIN pg_catalog.pg_attribute referenced ON referenced.attrelid = k.confrelid AND referenced.attnum = k.confkey[part.position]
             WHERE k.conrelid = $1 AND k.contype = 'f' ORDER BY k.conname, part.position LIMIT 2000",
            &[&oid],
        ).await?.into_iter().map(|row| ForeignKey {
            name: row.get(0), column: row.get(1), position: row.get::<_, i32>(2) as u64,
            referenced_schema: row.get(3), referenced_table: row.get(4), referenced_column: row.get(5),
            on_delete: foreign_key_action(row.get(6)).into(), on_update: foreign_key_action(row.get(7)).into(),
        }).collect()
    } else {
        Vec::new()
    };
    Ok(Structure {
        fields,
        indexes,
        ddl,
        engine: None,
        collation: None,
        kind,
        estimated,
        writable: relation.get(3),
        foreign_keys,
    })
}

fn foreign_key_action(action: &str) -> &'static str {
    match action {
        "r" => "RESTRICT",
        "c" => "CASCADE",
        "n" => "SET NULL",
        "d" => "SET DEFAULT",
        _ => "NO ACTION",
    }
}

pub(super) async fn routine_definition(
    client: &Client,
    routine: Routine,
) -> Result<RoutineDefinition, Issue> {
    let kind = matches!(routine.kind, RoutineKind::Procedure);
    let row = client
        .query_opt(
            "SELECT pg_catalog.pg_get_functiondef(p.oid)
         FROM pg_catalog.pg_proc p JOIN pg_catalog.pg_namespace n ON n.oid = p.pronamespace
         WHERE n.nspname = $1 AND p.proname = $2 AND (p.oid::text = $3 OR $3 IS NULL)
           AND p.prokind IN ('f', 'p') AND (p.prokind = 'p') = $4
         ORDER BY p.oid LIMIT 1",
            &[&routine.schema, &routine.name, &routine.oid, &kind],
        )
        .await?
        .ok_or(IssueCode::DefinitionUnavailable)?;
    Ok(RoutineDefinition {
        sql: row.try_get(0)?,
    })
}
