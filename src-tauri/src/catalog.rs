use schemars::JsonSchema;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use mysql_async::{prelude::Queryable, Opts, Params, Row, TxOpts, Value};
use serde::{Deserialize, Serialize};

use crate::database::{self, ColumnInfo};
use crate::issue::{Issue, IssueCode};
use crate::results::MAX_COLUMNS;
use crate::workspace::Workspace;

const METADATA_TIMEOUT: Duration = Duration::from_secs(12);
const MAX_PAGE: u16 = 250;
const MAX_EDIT_BYTES: usize = 64 * 1024;

#[derive(Clone, Eq, Ord, PartialEq, PartialOrd, Deserialize, Serialize, JsonSchema)]
pub struct TableRef {
    pub schema: String,
    pub name: String,
}

impl TableRef {
    fn sql_name(&self) -> String {
        format!("{}.{}", identifier(&self.schema), identifier(&self.name))
    }
}

fn identifier(value: &str) -> String {
    format!("`{}`", value.replace('`', "``"))
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Field {
    pub name: String,
    pub kind: String,
    pub data_type: String,
    pub nullable: bool,
    pub default_value: Option<String>,
    pub extra: String,
    pub collation: Option<String>,
    pub charset: Option<String>,
    pub comment: String,
    pub ordinal: u64,
    pub primary: bool,
    pub generated: bool,
}

impl Field {
    fn binary(&self) -> bool {
        matches!(
            self.data_type.as_str(),
            "binary"
                | "varbinary"
                | "tinyblob"
                | "blob"
                | "mediumblob"
                | "longblob"
                | "geometry"
                | "point"
                | "linestring"
                | "polygon"
                | "multipoint"
                | "multilinestring"
                | "multipolygon"
                | "geometrycollection"
                | "bit"
        )
    }

    fn editable(&self) -> bool {
        !self.primary && !self.generated && !self.binary()
    }

    fn bounded_value(&self, bytes: usize) -> String {
        let name = identifier(&self.name);
        if self.binary() {
            format!("LEFT(CAST({name} AS BINARY), {})", bytes + 1)
        } else if self.charset.is_some() || self.data_type == "json" {
            format!(
                "LEFT(CAST(CONVERT({name} USING utf8mb4) AS BINARY), {})",
                bytes + 1
            )
        } else {
            name
        }
    }
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexField {
    name: String,
    column: Option<String>,
    sequence: u64,
    unique: bool,
    kind: String,
    direction: Option<String>,
    prefix: Option<u64>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Structure {
    fields: Vec<Field>,
    indexes: Vec<IndexField>,
    ddl: String,
    engine: Option<String>,
    collation: Option<String>,
    kind: String,
    estimated: Option<u64>,
    writable: bool,
    foreign_keys: Vec<ForeignKey>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ForeignKey {
    name: String,
    column: String,
    position: u64,
    referenced_schema: String,
    referenced_table: String,
    referenced_column: String,
    on_delete: String,
    on_update: String,
}

type FieldRow = (
    String,
    String,
    String,
    String,
    Option<String>,
    String,
    Option<String>,
    Option<String>,
    String,
    u64,
);
type IndexRow = (
    String,
    Option<String>,
    u64,
    u64,
    String,
    Option<String>,
    Option<u64>,
);
type TableInfo = (Option<String>, Option<String>, String, Option<u64>);

async fn describe(
    connection: &mut mysql_async::Conn,
    table: &TableRef,
    include_ddl: bool,
) -> Result<Structure, Issue> {
    let params = (&table.schema, &table.name);
    let Some((engine, collation, kind, estimated)): Option<TableInfo> = connection.exec_first(
        "SELECT ENGINE, TABLE_COLLATION, TABLE_TYPE, TABLE_ROWS FROM information_schema.TABLES \
         WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?", params,
    ).await? else {
        return Err(IssueCode::ObjectUnavailable.into());
    };
    let raw: Vec<FieldRow> = connection.exec(
        "SELECT COLUMN_NAME, COLUMN_TYPE, DATA_TYPE, IS_NULLABLE, COLUMN_DEFAULT, EXTRA, \
         COLLATION_NAME, CHARACTER_SET_NAME, COLUMN_COMMENT, ORDINAL_POSITION \
         FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? ORDER BY ORDINAL_POSITION",
        params,
    ).await?;
    if raw.len() > MAX_COLUMNS {
        return Err(IssueCode::ColumnLimit.into());
    }
    let raw_indexes: Vec<IndexRow> = connection.exec(
        "SELECT INDEX_NAME, COLUMN_NAME, SEQ_IN_INDEX, NON_UNIQUE, INDEX_TYPE, COLLATION, SUB_PART \
         FROM information_schema.STATISTICS WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? \
         ORDER BY INDEX_NAME, SEQ_IN_INDEX",
        params,
    ).await?;
    let indexes: Vec<_> = raw_indexes
        .into_iter()
        .map(
            |(name, column, sequence, non_unique, kind, direction, prefix)| IndexField {
                name,
                column,
                sequence,
                unique: non_unique == 0,
                kind,
                direction,
                prefix,
            },
        )
        .collect();
    let primary: HashSet<_> = indexes
        .iter()
        .filter(|index| index.name == "PRIMARY")
        .filter_map(|index| index.column.as_deref())
        .collect();
    let fields = raw
        .into_iter()
        .map(
            |(
                name,
                kind,
                data_type,
                nullable,
                default_value,
                extra,
                collation,
                charset,
                comment,
                ordinal,
            )| {
                let generated = extra.contains("VIRTUAL GENERATED")
                    || extra.contains("STORED GENERATED")
                    || extra.contains("PERSISTENT GENERATED");
                let primary = primary.contains(name.as_str());
                Field {
                    name,
                    kind,
                    data_type,
                    nullable: nullable == "YES",
                    default_value,
                    extra,
                    collation,
                    charset,
                    comment,
                    ordinal,
                    primary,
                    generated,
                }
            },
        )
        .collect();
    let foreign_keys = if include_ddl {
        let rows: Vec<(String, String, u64, String, String, String, String, String)> = connection.exec(
            "SELECT k.CONSTRAINT_NAME, k.COLUMN_NAME, k.ORDINAL_POSITION, k.REFERENCED_TABLE_SCHEMA, \
             k.REFERENCED_TABLE_NAME, k.REFERENCED_COLUMN_NAME, r.DELETE_RULE, r.UPDATE_RULE \
             FROM information_schema.KEY_COLUMN_USAGE k JOIN information_schema.REFERENTIAL_CONSTRAINTS r \
             ON r.CONSTRAINT_SCHEMA = k.CONSTRAINT_SCHEMA AND r.CONSTRAINT_NAME = k.CONSTRAINT_NAME AND r.TABLE_NAME = k.TABLE_NAME \
             WHERE k.TABLE_SCHEMA = ? AND k.TABLE_NAME = ? ORDER BY k.CONSTRAINT_NAME, k.ORDINAL_POSITION", params,
        ).await?;
        rows.into_iter()
            .map(
                |(
                    name,
                    column,
                    position,
                    referenced_schema,
                    referenced_table,
                    referenced_column,
                    on_delete,
                    on_update,
                )| ForeignKey {
                    name,
                    column,
                    position,
                    referenced_schema,
                    referenced_table,
                    referenced_column,
                    on_delete,
                    on_update,
                },
            )
            .collect()
    } else {
        Vec::new()
    };
    let ddl = if include_ddl {
        connection
            .query_first::<Row, _>(format!("SHOW CREATE TABLE {}", table.sql_name()))
            .await?
            .and_then(|row| row.get::<String, _>(1))
            .unwrap_or_default()
    } else {
        String::new()
    };
    let writable = engine
        .as_deref()
        .is_some_and(|name| name.eq_ignore_ascii_case("InnoDB"))
        && kind == "BASE TABLE";
    Ok(Structure {
        fields,
        indexes,
        ddl,
        engine,
        collation,
        kind,
        estimated,
        writable,
        foreign_keys,
    })
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct Filter {
    column: String,
    operator: Operator,
    value: String,
    second: String,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
enum Operator {
    Eq,
    Ne,
    Gt,
    Ge,
    Lt,
    Le,
    IsNull,
    NotNull,
    Like,
    NotLike,
    Contains,
    NotContains,
    In,
    NotIn,
    Between,
    NotBetween,
    Regexp,
    NotRegexp,
    Is,
    IsNot,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum Direction {
    Asc,
    Desc,
}

#[derive(Deserialize, JsonSchema)]
pub struct Sort {
    column: String,
    direction: Direction,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageInput {
    table: TableRef,
    columns: Vec<String>,
    filters: Vec<Filter>,
    sort: Option<Sort>,
    page: u32,
    per_page: u16,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TablePage {
    columns: Vec<ColumnInfo>,
    rows: Vec<Vec<Option<String>>>,
    keys: Vec<Option<Vec<KeyValue>>>,
    editable: Vec<Vec<bool>>,
    row_offset: u64,
    has_next: bool,
    clipped: bool,
    sql: String,
    elapsed_ms: u64,
}

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum KeyValue {
    Bytes(Vec<u8>),
    Int(String),
    UInt(String),
    Float(f32),
    Double(f64),
    Date((u16, u8, u8, u8, u8, u8, u32)),
    Time((bool, u32, u8, u8, u8, u32)),
}

impl KeyValue {
    fn from_mysql(value: &Value) -> Option<Self> {
        Some(match value {
            Value::Bytes(bytes) if bytes.len() <= 4096 => Self::Bytes(bytes.clone()),
            Value::Int(value) => Self::Int(value.to_string()),
            Value::UInt(value) => Self::UInt(value.to_string()),
            Value::Float(value) => Self::Float(*value),
            Value::Double(value) => Self::Double(*value),
            Value::Date(y, m, d, h, min, s, us) => Self::Date((*y, *m, *d, *h, *min, *s, *us)),
            Value::Time(negative, days, h, m, s, us) => {
                Self::Time((*negative, *days, *h, *m, *s, *us))
            }
            _ => return None,
        })
    }

    fn to_mysql(&self) -> Result<Value, Issue> {
        let invalid = || Issue::from(IssueCode::InvalidChange);
        Ok(match self {
            Self::Bytes(bytes) if bytes.len() <= 4096 => Value::Bytes(bytes.clone()),
            Self::Int(value) => Value::Int(value.parse().map_err(|_| invalid())?),
            Self::UInt(value) => Value::UInt(value.parse().map_err(|_| invalid())?),
            Self::Float(value) if value.is_finite() => Value::Float(*value),
            Self::Double(value) if value.is_finite() => Value::Double(*value),
            Self::Date((y, m, d, h, min, s, us)) => Value::Date(*y, *m, *d, *h, *min, *s, *us),
            Self::Time((negative, days, h, m, s, us)) => {
                Value::Time(*negative, *days, *h, *m, *s, *us)
            }
            _ => return Err(invalid()),
        })
    }
}

fn field<'a>(fields: &'a [Field], name: &str) -> Result<&'a Field, Issue> {
    fields
        .iter()
        .find(|field| field.name == name)
        .ok_or_else(|| IssueCode::ObjectUnavailable.into())
}

fn comparison_parameter(field: &Field, text: &str) -> Result<(Value, String), Issue> {
    let invalid = || Issue::detail(IssueCode::InvalidFilterValue, &field.name);
    let value = match field.data_type.as_str() {
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint"
            if field.kind.contains("unsigned") =>
        {
            Value::UInt(text.trim().parse().map_err(|_| invalid())?)
        }
        "tinyint" | "smallint" | "mediumint" | "int" | "bigint" => {
            Value::Int(text.trim().parse().map_err(|_| invalid())?)
        }
        "decimal"
            if text
                .trim()
                .trim_start_matches(['-', '+'])
                .chars()
                .filter(|c| *c != '.')
                .all(|c| c.is_ascii_digit())
                && text.trim().contains(|c: char| c.is_ascii_digit())
                && text.trim().matches('.').count() <= 1 =>
        {
            let Some(precision) = field
                .kind
                .split_once('(')
                .and_then(|(_, tail)| tail.split_once(')'))
                .map(|(p, _)| p)
                .filter(|precision| precision.chars().all(|c| c.is_ascii_digit() || c == ','))
            else {
                return Err(invalid());
            };
            return Ok((
                Value::from(text.trim()),
                format!("CAST(? AS DECIMAL({precision}))"),
            ));
        }
        "decimal" => return Err(invalid()),
        _ => Value::from(text),
    };
    Ok((value, "?".into()))
}

fn filter_sql(filter: &Filter, fields: &[Field], params: &mut Vec<Value>) -> Result<String, Issue> {
    use Operator::*;
    let target = field(fields, &filter.column)?;
    let name = identifier(&target.name);
    if filter.value.len() > 64 * 1024 || filter.second.len() > 64 * 1024 {
        return Err(IssueCode::InvalidFilter.into());
    }
    let mut add = |value: &str| {
        let (param, place) = comparison_parameter(target, value)?;
        params.push(param);
        Ok::<String, Issue>(place)
    };
    Ok(match &filter.operator {
        IsNull => format!("{name} IS NULL"),
        NotNull => format!("{name} IS NOT NULL"),
        In | NotIn => {
            let placeholders: Vec<_> = filter
                .value
                .split(',')
                .map(|value| add(value.trim()))
                .collect::<Result<_, _>>()?;
            let operator = if matches!(filter.operator, In) {
                "IN"
            } else {
                "NOT IN"
            };
            format!("{name} {operator} ({})", placeholders.join(", "))
        }
        Between | NotBetween => {
            let lo = add(&filter.value)?;
            let hi = add(&filter.second)?;
            let operator = if matches!(filter.operator, Between) {
                "BETWEEN"
            } else {
                "NOT BETWEEN"
            };
            format!("{name} {operator} {lo} AND {hi}")
        }
        Contains | NotContains => {
            let text = filter
                .value
                .replace('=', "==")
                .replace('%', "=%")
                .replace('_', "=_");
            params.push(Value::from(format!("%{text}%")));
            let operator = if matches!(filter.operator, Contains) {
                "LIKE"
            } else {
                "NOT LIKE"
            };
            format!("{name} {operator} ? ESCAPE '='")
        }
        Like | NotLike | Regexp | NotRegexp => {
            params.push(Value::from(filter.value.as_str()));
            let operator = match filter.operator {
                Like => "LIKE",
                NotLike => "NOT LIKE",
                Regexp => "REGEXP",
                _ => "NOT REGEXP",
            };
            format!("{name} {operator} ?")
        }
        Is | IsNot => {
            let literal = match filter.value.trim().to_ascii_uppercase().as_str() {
                "NULL" => "NULL",
                "TRUE" | "1" => "TRUE",
                "FALSE" | "0" => "FALSE",
                "UNKNOWN" => "UNKNOWN",
                _ => return Err(Issue::detail(IssueCode::InvalidFilterValue, &target.name)),
            };
            let operator = if matches!(filter.operator, Is) {
                "IS"
            } else {
                "IS NOT"
            };
            format!("{name} {operator} {literal}")
        }
        Eq | Ne | Gt | Ge | Lt | Le => {
            let operator = match filter.operator {
                Eq => "=",
                Ne => "<>",
                Gt => ">",
                Ge => ">=",
                Lt => "<",
                _ => "<=",
            };
            format!("{name} {operator} {}", add(&filter.value)?)
        }
    })
}

type TableSelection<'a> = (Vec<&'a Field>, Vec<&'a str>, String, Vec<Value>);

fn table_selection<'a>(
    structure: &'a Structure,
    request: &PageInput,
    include_keys: bool,
) -> Result<TableSelection<'a>, Issue> {
    if request.filters.len() > 50 {
        return Err(IssueCode::InvalidFilter.into());
    }
    let fields = &structure.fields;
    let primary: Vec<_> = structure
        .indexes
        .iter()
        .filter(|index| index.name == "PRIMARY")
        .filter_map(|index| index.column.as_deref())
        .collect();
    let selected: Vec<&Field> = if request.columns.is_empty() {
        fields.iter().collect()
    } else {
        request
            .columns
            .iter()
            .map(|name| field(fields, name))
            .collect::<Result<_, _>>()?
    };
    if selected.is_empty() {
        return Err(IssueCode::ObjectUnavailable.into());
    }
    let mut projection: Vec<_> = selected
        .iter()
        .map(|field| identifier(&field.name))
        .collect();
    // Append keys to the projection even if the user hid their columns.
    if include_keys {
        projection.extend(primary.iter().map(|name| identifier(name)));
    }
    let mut sql = format!(
        "SELECT {} FROM {}",
        projection.join(", "),
        request.table.sql_name()
    );
    let mut params = Vec::new();
    if !request.filters.is_empty() {
        let filters = request
            .filters
            .iter()
            .map(|filter| filter_sql(filter, fields, &mut params))
            .collect::<Result<Vec<_>, _>>()?;
        sql.push_str(" WHERE ");
        sql.push_str(&filters.join(" AND "));
    }
    let mut order = Vec::new();
    if let Some(sort) = &request.sort {
        field(fields, &sort.column)?;
        let direction = match sort.direction {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        };
        order.push(format!("{} {direction}", identifier(&sort.column)));
    }
    order.extend(
        primary
            .iter()
            .filter(|name| {
                request
                    .sort
                    .as_ref()
                    .is_none_or(|sort| sort.column != **name)
            })
            .map(|name| identifier(name)),
    );
    if !order.is_empty() {
        sql.push_str(" ORDER BY ");
        sql.push_str(&order.join(", "));
    }
    Ok((selected, primary, sql, params))
}

pub async fn export_table_query(
    conn: &mut mysql_async::Conn,
    request: &PageInput,
) -> Result<(String, Params), Issue> {
    let structure = describe(conn, &request.table, false).await?;
    let (_, _, sql, params) = table_selection(&structure, request, false)?;
    Ok((sql, Params::Positional(params)))
}

pub async fn read_data(options: Opts, request: PageInput) -> Result<TablePage, Issue> {
    if request.per_page == 0 || request.per_page > MAX_PAGE || request.filters.len() > 50 {
        return Err(IssueCode::InvalidPage.into());
    }

    let started = Instant::now();
    let mut conn = database::open(options).await?;
    let structure = describe(&mut conn, &request.table, false).await?;
    let (selected, primary, mut sql, mut params) = table_selection(&structure, &request, true)?;
    let offset = u64::from(request.page) * u64::from(request.per_page);
    sql.push_str(" LIMIT ? OFFSET ?");
    params.push(Value::UInt(u64::from(request.per_page) + 1));
    params.push(Value::UInt(offset));

    let mut result = conn.exec_iter(&sql, Params::Positional(params)).await?;
    let Some(mut stream) = result.stream::<Row>().await? else {
        return Err(IssueCode::ObjectUnavailable.into());
    };
    let column_metadata = stream.columns();
    let mut rows = Vec::new();
    let mut keys = Vec::new();
    let mut editable = Vec::new();
    let mut clipped = false;
    let mut has_next = false;
    while let Some(row) = stream.next().await {
        let row = row?;
        if rows.len() == usize::from(request.per_page) {
            has_next = true;
            break;
        }
        let pk = (structure.writable && !primary.is_empty())
            .then(|| {
                (selected.len()..row.len())
                    .map(|index| row.as_ref(index).and_then(KeyValue::from_mysql))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten();
        let originals: Vec<_> = selected
            .iter()
            .enumerate()
            .map(|(index, field)| {
                if pk.is_none() || !field.editable() {
                    return None;
                }
                row.as_ref(index).and_then(exact_cell)
            })
            .collect();
        let (mut preview, shortened) = database::preview_row(row, &column_metadata);
        let editable_cells = originals
            .into_iter()
            .zip(&preview)
            .map(|(original, shown)| original.is_some_and(|value| &value == shown))
            .collect();
        preview.truncate(selected.len());
        rows.push(preview);
        keys.push(pk);
        editable.push(editable_cells);
        clipped |= shortened;
    }
    drop(stream);
    result.drop_result().await?;
    Ok(TablePage {
        columns: selected
            .iter()
            .map(|field| ColumnInfo {
                name: field.name.clone(),
                kind: field.kind.clone(),
            })
            .collect(),
        rows,
        keys,
        editable,
        row_offset: offset,
        has_next,
        clipped,
        sql,
        elapsed_ms: started.elapsed().as_millis() as u64,
    })
}

fn exact_cell(value: &Value) -> Option<Option<String>> {
    match value {
        Value::NULL => Some(None),
        Value::Bytes(bytes) if bytes.len() <= crate::results::MAX_CELL_BYTES => {
            std::str::from_utf8(bytes)
                .ok()
                .map(|value| Some(value.into()))
        }
        Value::Bytes(_) => None,
        Value::Int(n) => Some(Some(n.to_string())),
        Value::UInt(n) => Some(Some(n.to_string())),
        Value::Float(n) => Some(Some(n.to_string())),
        Value::Double(n) => Some(Some(n.to_string())),
        other => Some(Some(other.as_sql(true).trim_matches('\'').into())),
    }
}

#[derive(Deserialize, JsonSchema, Serialize)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum Change {
    Update {
        key: Vec<KeyValue>,
        column: String,
        previous: Option<String>,
        value: Option<String>,
    },
    Delete {
        key: Vec<KeyValue>,
    },
    Insert {
        values: HashMap<String, Option<String>>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mutation {
    pub statements: Vec<String>,
    pub elapsed_ms: u64,
}

fn input_value(meta: &Field, value: &Option<String>) -> Result<Value, Issue> {
    if meta.generated
        || meta.binary()
        || value
            .as_ref()
            .is_some_and(|text| text.len() > MAX_EDIT_BYTES)
        || (value.is_none() && !meta.nullable)
    {
        return Err(Issue::detail(IssueCode::InvalidChangeValue, &meta.name));
    }
    // A bound text parameter lets MySQL convert values using the target type.
    Ok(value
        .as_ref()
        .map_or(Value::NULL, |text| Value::from(text.as_str())))
}

fn key_parameters(key: &[KeyValue], columns: &[&str]) -> Result<(String, Vec<Value>), Issue> {
    if key.is_empty() || key.len() != columns.len() {
        return Err(IssueCode::MissingPrimaryKey.into());
    }
    let bound = key
        .iter()
        .map(KeyValue::to_mysql)
        .collect::<Result<_, _>>()?;
    let predicate = columns
        .iter()
        .map(|name| format!("{} = ?", identifier(name)))
        .collect::<Vec<_>>()
        .join(" AND ");
    Ok((predicate, bound))
}

fn primary_columns(structure: &Structure) -> impl Iterator<Item = &str> {
    structure
        .indexes
        .iter()
        .filter(|index| index.name == "PRIMARY")
        .filter_map(|index| index.column.as_deref())
}

#[derive(Deserialize, JsonSchema, Serialize)]
pub struct StagedChange {
    table: TableRef,
    change: Change,
}

#[cfg(test)]
async fn apply(options: Opts, table: TableRef, changes: Vec<Change>) -> Result<Mutation, Issue> {
    apply_set(
        options,
        changes
            .into_iter()
            .map(|change| StagedChange {
                table: table.clone(),
                change,
            })
            .collect(),
    )
    .await
}

async fn apply_set(options: Opts, changes: Vec<StagedChange>) -> Result<Mutation, Issue> {
    if changes.is_empty() || changes.len() > 500 {
        return Err(IssueCode::InvalidChange.into());
    }
    let started = Instant::now();
    let mut conn = database::open(options).await?;
    let mut structures = BTreeMap::new();
    for change in &changes {
        if let std::collections::btree_map::Entry::Vacant(slot) =
            structures.entry(change.table.clone())
        {
            let structure = describe(&mut conn, &change.table, false).await?;
            if !structure.writable {
                return Err(IssueCode::ReadOnlyTable.into());
            }
            slot.insert(structure);
        }
    }
    conn.query_drop(
        "SET SESSION sql_mode = IF(FIND_IN_SET('STRICT_ALL_TABLES', @@SESSION.sql_mode), \
         @@SESSION.sql_mode, CONCAT_WS(',', NULLIF(@@SESSION.sql_mode, ''), 'STRICT_ALL_TABLES'))",
    )
    .await?;
    let mut tx = conn.start_transaction(TxOpts::default()).await?;

    let applied = async {
        // Acquire metadata locks in a stable order before verifying engines and keys.
        // Changes are then applied in the order they were staged.
        for (table, structure) in &structures {
            let name = table.sql_name();
            tx.query_drop(format!("SELECT 1 FROM {name} LIMIT 0")).await?;
            let engine: Option<Option<String>> = tx.exec_first(
                "SELECT ENGINE FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
                (&table.schema, &table.name),
            ).await?;
            if !engine.flatten().as_deref().is_some_and(|name| name.eq_ignore_ascii_case("InnoDB")) {
                return Err(IssueCode::ReadOnlyTable.into());
            }
            let current_key: Vec<String> = tx.exec(
                "SELECT COLUMN_NAME FROM information_schema.KEY_COLUMN_USAGE \
                 WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ? AND CONSTRAINT_NAME = 'PRIMARY' ORDER BY ORDINAL_POSITION",
                (&table.schema, &table.name),
            ).await?;
            if current_key.iter().map(String::as_str).ne(primary_columns(structure)) {
                return Err(IssueCode::ChangeConflict.into());
            }
        }
        let mut statements = Vec::new();
        for StagedChange { table, change } in changes {
            let name = table.sql_name();
            let structure = structures.get(&table).ok_or(IssueCode::ObjectUnavailable)?;
            let primary = primary_columns(structure).collect::<Vec<_>>();
            let (sql, params, check_count) = match change {
                Change::Update {
                    key,
                    column,
                    previous,
                    value,
                } => {
                    let meta = field(&structure.fields, &column)?;
                    if !meta.editable() {
                        return Err(IssueCode::InvalidChange.into());
                    }
                    let (predicate, mut bound) = key_parameters(&key, &primary)?;
                    let column = identifier(&column);
                    let current: Option<Row> = tx
                        .exec_first(
                            format!("SELECT {column} FROM {name} WHERE {predicate} FOR UPDATE"),
                            Params::Positional(bound.clone()),
                        )
                        .await?;
                    if current
                        .as_ref()
                        .and_then(|row| row.as_ref(0))
                        .and_then(exact_cell)
                        != Some(previous)
                    {
                        return Err(IssueCode::ChangeConflict.into());
                    }
                    bound.insert(0, input_value(meta, &value)?);
                    (
                        format!("UPDATE {name} SET {column} = ? WHERE {predicate}"),
                        bound,
                        false,
                    )
                }
                Change::Delete { key } => {
                    let (predicate, bound) = key_parameters(&key, &primary)?;
                    (format!("DELETE FROM {name} WHERE {predicate}"), bound, true)
                }
                Change::Insert { values } => {
                    let mut columns = Vec::with_capacity(values.len());
                    let mut bound = Vec::with_capacity(values.len());
                    for (column, value) in values {
                        let meta = field(&structure.fields, &column)?;
                        columns.push(identifier(&column));
                        bound.push(input_value(meta, &value)?);
                    }
                    let placeholders = vec!["?"; columns.len()].join(", ");
                    (
                        format!(
                            "INSERT INTO {name} ({}) VALUES ({placeholders})",
                            columns.join(", ")
                        ),
                        bound,
                        true,
                    )
                }
            };
            tx.exec_drop(&sql, Params::Positional(params)).await?;
            if tx.affected_rows() > 1 || (check_count && tx.affected_rows() != 1) {
                return Err(IssueCode::ChangeConflict.into());
            }
            statements.push(sql);
        }
        Ok(statements)
    }
    .await;

    match applied {
        Ok(statements) => {
            tx.commit().await?;
            Ok(Mutation {
                statements,
                elapsed_ms: started.elapsed().as_millis() as u64,
            })
        }
        Err(error) => {
            tx.rollback().await?;
            Err(error)
        }
    }
}

#[derive(Deserialize, Serialize, JsonSchema)]
pub struct Routine {
    pub schema: String,
    pub name: String,
    pub kind: RoutineKind,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "UPPERCASE")]
pub enum RoutineKind {
    Function,
    Procedure,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RoutineDefinition {
    sql: String,
}

pub async fn table_structure(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
) -> Result<Structure, Issue> {
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(METADATA_TIMEOUT, describe(&mut conn, &table, true))
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn table_page(
    state: &Workspace,
    session_id: u64,
    request: PageInput,
) -> Result<TablePage, Issue> {
    read_data(state.options(session_id)?, request).await
}

pub async fn apply_table_changes(
    state: &Workspace,
    session_id: u64,
    changes: Vec<StagedChange>,
) -> Result<Mutation, Issue> {
    let _operation = state.begin_mutation(session_id)?;
    apply_set(state.options(session_id)?, changes).await
}

pub async fn routine_definition(
    state: &Workspace,
    session_id: u64,
    routine: Routine,
) -> Result<RoutineDefinition, Issue> {
    let mut conn = database::open(state.options(session_id)?).await?;
    let kind = match routine.kind {
        RoutineKind::Function => "FUNCTION",
        RoutineKind::Procedure => "PROCEDURE",
    };
    let name = format!(
        "{}.{}",
        identifier(&routine.schema),
        identifier(&routine.name)
    );
    let row: Option<Row> = conn
        .query_first(format!("SHOW CREATE {kind} {name}"))
        .await?;
    let sql = row
        .and_then(|row| row.get_opt::<Option<String>, _>(2))
        .and_then(Result::ok)
        .flatten()
        .ok_or(IssueCode::DefinitionUnavailable)?;
    Ok(RoutineDefinition { sql })
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum IndexKind {
    Index,
    Unique,
    Fulltext,
    Spatial,
}

#[derive(Deserialize, JsonSchema)]
pub struct IndexPart {
    column: String,
    direction: Option<Direction>,
    prefix: Option<u16>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "action", rename_all = "camelCase")]
pub enum IndexEdit {
    Create {
        name: String,
        kind: IndexKind,
        parts: Vec<IndexPart>,
    },
    Rename {
        name: String,
        target: String,
    },
    Drop {
        name: String,
    },
}

#[derive(Deserialize, Serialize)]
pub struct IndexPreview {
    pub sql: String,
    pub fingerprint: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct IndexOutcome {
    pub sql: String,
    pub elapsed_ms: u64,
    pub issue: Option<Issue>,
}

fn valid_index_name(name: &str) -> bool {
    !name.is_empty()
        && name.trim() == name
        && name.chars().count() <= 64
        && !name.eq_ignore_ascii_case("PRIMARY")
        && !name.chars().any(char::is_control)
}

fn index_parts(
    structure: &Structure,
    kind: IndexKind,
    parts: &[IndexPart],
) -> Result<String, Issue> {
    if parts.is_empty() || (matches!(kind, IndexKind::Spatial) && parts.len() != 1) {
        return Err(IssueCode::InvalidIndex.into());
    }
    let mut used = HashSet::new();
    parts
        .iter()
        .map(|part| {
            let field = structure
                .fields
                .iter()
                .find(|field| field.name == part.column)
                .ok_or_else(|| Issue::detail(IssueCode::InvalidIndexColumn, &part.column))?;
            let data = field.data_type.as_str();
            let text = matches!(
                data,
                "char" | "varchar" | "tinytext" | "text" | "mediumtext" | "longtext"
            );
            let binary = matches!(
                data,
                "binary" | "varbinary" | "tinyblob" | "blob" | "mediumblob" | "longblob"
            );
            let geometry = matches!(
                data,
                "geometry"
                    | "point"
                    | "linestring"
                    | "polygon"
                    | "multipoint"
                    | "multilinestring"
                    | "multipolygon"
                    | "geometrycollection"
            );
            let valid = match kind {
                IndexKind::Fulltext => text && part.prefix.is_none() && part.direction.is_none(),
                IndexKind::Spatial => {
                    geometry && !field.nullable && part.prefix.is_none() && part.direction.is_none()
                }
                _ => part
                    .prefix
                    .is_none_or(|length| length > 0 && (text || binary)),
            };
            if !valid || !used.insert(&part.column) {
                return Err(Issue::detail(IssueCode::InvalidIndexColumn, &part.column));
            }
            let mut sql = identifier(&part.column);
            if let Some(prefix) = part.prefix {
                sql.push_str(&format!("({prefix})"));
            }
            if let Some(direction) = &part.direction {
                sql.push_str(match direction {
                    Direction::Asc => " ASC",
                    Direction::Desc => " DESC",
                });
            }
            Ok(sql)
        })
        .collect::<Result<Vec<_>, _>>()
        .map(|parts| parts.join(", "))
}

fn index_preview(
    structure: &Structure,
    table: &TableRef,
    edit: &IndexEdit,
) -> Result<IndexPreview, Issue> {
    if structure.kind != "BASE TABLE" {
        return Err(IssueCode::InvalidIndex.into());
    }
    let find = |name: &str| {
        structure
            .indexes
            .iter()
            .filter(|index| index.name.eq_ignore_ascii_case(name))
            .collect::<Vec<_>>()
    };
    let table = table.sql_name();
    let (sql, existing) = match edit {
        IndexEdit::Create { name, kind, parts } => {
            if !valid_index_name(name) {
                return Err(IssueCode::InvalidIndex.into());
            }
            if !find(name).is_empty() {
                return Err(Issue::detail(IssueCode::IndexExists, name));
            }
            let kind_sql = match kind {
                IndexKind::Index => "",
                IndexKind::Unique => "UNIQUE ",
                IndexKind::Fulltext => "FULLTEXT ",
                IndexKind::Spatial => "SPATIAL ",
            };
            let parts = index_parts(structure, *kind, parts)?;
            (
                format!(
                    "CREATE {kind_sql}INDEX {} ON {table} ({parts})",
                    identifier(name)
                ),
                vec![],
            )
        }
        IndexEdit::Rename { name, target } => {
            if !valid_index_name(name)
                || !valid_index_name(target)
                || name.eq_ignore_ascii_case(target)
            {
                return Err(IssueCode::InvalidIndex.into());
            }
            if !find(target).is_empty() {
                return Err(Issue::detail(IssueCode::IndexExists, target));
            }
            let existing = find(name);
            if existing.is_empty() {
                return Err(IssueCode::IndexChanged.into());
            }
            (
                format!(
                    "ALTER TABLE {table} RENAME INDEX {} TO {}",
                    identifier(name),
                    identifier(target)
                ),
                existing,
            )
        }
        IndexEdit::Drop { name } => {
            if !valid_index_name(name) {
                return Err(IssueCode::InvalidIndex.into());
            }
            let existing = find(name);
            if existing.is_empty() {
                return Err(IssueCode::IndexChanged.into());
            }
            (
                format!("DROP INDEX {} ON {table}", identifier(name)),
                existing,
            )
        }
    };
    let fingerprint = serde_json::to_string(&existing)
        .map_err(|error| Issue::detail(IssueCode::AppError, error))?;
    Ok(IndexPreview { sql, fingerprint })
}

async fn inspect_index(
    conn: &mut mysql_async::Conn,
    table: &TableRef,
    edit: &IndexEdit,
) -> Result<IndexPreview, Issue> {
    let structure = tokio::time::timeout(METADATA_TIMEOUT, describe(conn, table, false))
        .await
        .map_err(|_| IssueCode::ExplorerTimeout)??;
    index_preview(&structure, table, edit)
}

pub async fn prepare_index(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &IndexEdit,
) -> Result<IndexPreview, Issue> {
    let mut conn = database::open(state.options(session_id)?).await?;
    inspect_index(&mut conn, &table, edit).await
}

pub async fn apply_index(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &IndexEdit,
    reviewed: &IndexPreview,
) -> Result<IndexOutcome, Issue> {
    let _operation = state.begin_mutation(session_id)?;
    let mut conn = database::open(state.options(session_id)?).await?;
    let preview = inspect_index(&mut conn, &table, edit).await?;
    if preview.sql != reviewed.sql || preview.fingerprint != reviewed.fingerprint {
        return Err(IssueCode::IndexChanged.into());
    }
    let started = Instant::now();
    let issue = conn.query_drop(&preview.sql).await.err().map(Issue::from);
    Ok(IndexOutcome {
        sql: preview.sql,
        elapsed_ms: started.elapsed().as_millis() as u64,
        issue,
    })
}

#[derive(Deserialize, JsonSchema)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ColumnDefault {
    None,
    Null,
    Literal { value: String },
    CurrentTimestamp,
}

#[derive(Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct ColumnInput {
    name: String,
    data_type: String,
    nullable: bool,
    default: ColumnDefault,
    #[serde(default)]
    auto_increment: bool,
    #[serde(default)]
    comment: String,
}

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub enum ReferenceAction {
    Restrict,
    Cascade,
    SetNull,
    NoAction,
}

impl ReferenceAction {
    fn sql(self) -> &'static str {
        match self {
            Self::Restrict => "RESTRICT",
            Self::Cascade => "CASCADE",
            Self::SetNull => "SET NULL",
            Self::NoAction => "NO ACTION",
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(
    tag = "action",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SchemaEdit {
    CreateTable {
        columns: Vec<ColumnInput>,
        primary: Vec<String>,
    },
    AddColumn {
        column: ColumnInput,
    },
    ModifyColumn {
        original: String,
        column: ColumnInput,
    },
    DropColumn {
        name: String,
    },
    AddForeignKey {
        name: String,
        columns: Vec<String>,
        referenced_table: TableRef,
        referenced_columns: Vec<String>,
        on_delete: ReferenceAction,
        on_update: ReferenceAction,
    },
    DropForeignKey {
        name: String,
    },
}

fn ddl_type(value: &str) -> Option<String> {
    let source = value.trim().to_ascii_uppercase();
    let (definition, unsigned) = source
        .strip_suffix(" UNSIGNED")
        .map_or((source.as_str(), false), |value| (value, true));
    let (kind, args) = if let Some((kind, args)) = definition.split_once('(') {
        (kind.trim(), args.strip_suffix(')')?)
    } else {
        (definition, "")
    };
    let numbers = if args.is_empty() {
        Vec::new()
    } else {
        args.split(',')
            .map(|value| {
                let value = value.trim();
                (!value.is_empty() && value.bytes().all(|byte| byte.is_ascii_digit()))
                    .then(|| value.parse::<u16>().ok())
                    .flatten()
            })
            .collect::<Option<Vec<_>>>()?
    };
    let integer = matches!(
        kind,
        "TINYINT" | "SMALLINT" | "MEDIUMINT" | "INT" | "INTEGER" | "BIGINT"
    );
    let (min_args, max_args) = match kind {
        "VARCHAR" | "VARBINARY" => (1, 1),
        "CHAR" | "BINARY" | "BIT" | "DATETIME" | "TIMESTAMP" | "TIME" => (0, 1),
        "DECIMAL" | "NUMERIC" | "FLOAT" | "DOUBLE" => (0, 2),
        "TEXT" | "TINYTEXT" | "MEDIUMTEXT" | "LONGTEXT" | "BLOB" | "TINYBLOB" | "MEDIUMBLOB"
        | "LONGBLOB" | "JSON" | "BOOLEAN" | "BOOL" | "DATE" | "YEAR" | "GEOMETRY" | "POINT" => {
            (0, 0)
        }
        _ if integer => (0, 1),
        _ => return None,
    };
    if numbers.len() < min_args
        || numbers.len() > max_args
        || (unsigned && !integer && !matches!(kind, "DECIMAL" | "NUMERIC" | "FLOAT" | "DOUBLE"))
    {
        return None;
    }
    let parameters = (!numbers.is_empty())
        .then(|| {
            format!(
                "({})",
                numbers
                    .iter()
                    .map(u16::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
        .unwrap_or_default();
    Some(format!(
        "{kind}{parameters}{}",
        if unsigned { " UNSIGNED" } else { "" }
    ))
}

fn ddl_name(value: &str) -> Result<String, Issue> {
    if value.trim().is_empty() || value.chars().count() > 64 || value.chars().any(char::is_control)
    {
        return Err(IssueCode::InvalidSchemaEdit.into());
    }
    Ok(identifier(value))
}

fn ddl_literal(value: &str, no_backslash: bool) -> String {
    let escaped = if no_backslash {
        value.to_owned()
    } else {
        value.replace('\\', "\\\\").replace('\0', "\\0")
    };
    format!("'{}'", escaped.replace('\'', "''"))
}

fn ddl_column(
    column: &ColumnInput,
    original: Option<&Field>,
    no_backslash: bool,
) -> Result<String, Issue> {
    let name = ddl_name(&column.name)?;
    let kind = ddl_type(&column.data_type)
        .ok_or_else(|| Issue::detail(IssueCode::InvalidSchemaEdit, &column.name))?;
    let text = kind.starts_with("VARCHAR") || kind.starts_with("CHAR") || kind.contains("TEXT");
    let mut sql = format!("{name} {kind}");
    if let Some(field) = original {
        // Preserve attributes the form does not edit. Expressions and storage
        // engine-specific extras remain editable through the SQL workspace.
        if field.generated
            || field
                .extra
                .to_ascii_lowercase()
                .split_whitespace()
                .any(|token| {
                    !["auto_increment", "default_generated", "on", "update"].contains(&token)
                        && !token.starts_with("current_timestamp")
                })
        {
            return Err(Issue::detail(IssueCode::InvalidSchemaEdit, &field.name));
        }
        if text {
            if let Some(charset) = &field.charset {
                sql.push_str(&format!(" CHARACTER SET {}", identifier(charset)));
            }
            if let Some(collation) = &field.collation {
                sql.push_str(&format!(" COLLATE {}", identifier(collation)));
            }
        }
    }
    sql.push_str(if column.nullable {
        " NULL"
    } else {
        " NOT NULL"
    });
    match &column.default {
        ColumnDefault::None => {}
        ColumnDefault::Null if column.nullable => sql.push_str(" DEFAULT NULL"),
        ColumnDefault::Literal { value } if value.len() <= 65536 && !value.contains('\0') => {
            sql.push_str(&format!(" DEFAULT {}", ddl_literal(value, no_backslash)))
        }
        ColumnDefault::CurrentTimestamp
            if kind.starts_with("TIMESTAMP") || kind.starts_with("DATETIME") =>
        {
            sql.push_str(" DEFAULT CURRENT_TIMESTAMP");
            if let Some((_, precision)) = kind.split_once('(') {
                sql.push('(');
                sql.push_str(precision);
            }
        }
        _ => return Err(Issue::detail(IssueCode::InvalidSchemaEdit, &column.name)),
    }
    if column.auto_increment {
        sql.push_str(" AUTO_INCREMENT");
    }
    if let Some(field) = original {
        let extra = field.extra.to_ascii_uppercase();
        if let Some((_, expression)) = extra.split_once("ON UPDATE ") {
            let value = expression.split_whitespace().next().unwrap_or("");
            if value == "CURRENT_TIMESTAMP"
                || value
                    .strip_prefix("CURRENT_TIMESTAMP(")
                    .and_then(|value| value.strip_suffix(')'))
                    .is_some_and(|value| value.bytes().all(|byte| byte.is_ascii_digit()))
            {
                sql.push_str(" ON UPDATE ");
                sql.push_str(value);
            }
        }
    }
    if !column.comment.is_empty() {
        sql.push_str(&format!(
            " COMMENT {}",
            ddl_literal(&column.comment, no_backslash)
        ));
    }
    Ok(sql)
}

fn ddl_columns(names: &[String], fields: &[Field]) -> Result<String, Issue> {
    let mut seen = HashSet::new();
    if names.is_empty()
        || names
            .iter()
            .any(|name| !seen.insert(name) || !fields.iter().any(|field| field.name == *name))
    {
        return Err(IssueCode::InvalidSchemaEdit.into());
    }
    Ok(names
        .iter()
        .map(|name| identifier(name))
        .collect::<Vec<_>>()
        .join(", "))
}

async fn inspect_schema_edit(
    conn: &mut mysql_async::Conn,
    table: &TableRef,
    edit: &SchemaEdit,
) -> Result<IndexPreview, Issue> {
    ddl_name(&table.schema)?;
    ddl_name(&table.name)?;
    let no_backslash = crate::query_tools::no_backslash(conn).await?;
    if let SchemaEdit::CreateTable { columns, primary } = edit {
        let present: Option<u8> = conn
            .exec_first(
                "SELECT 1 FROM information_schema.TABLES WHERE TABLE_SCHEMA = ? AND TABLE_NAME = ?",
                (&table.schema, &table.name),
            )
            .await?;
        let mut names = HashSet::new();
        if present.is_some()
            || columns.is_empty()
            || columns.len() > MAX_COLUMNS
            || columns
                .iter()
                .any(|column| !names.insert(column.name.to_ascii_lowercase()))
        {
            return Err(IssueCode::InvalidSchemaEdit.into());
        }
        let mut definitions = columns
            .iter()
            .map(|column| ddl_column(column, None, no_backslash))
            .collect::<Result<Vec<_>, _>>()?;
        if !primary.is_empty() {
            let mut used = HashSet::new();
            if primary.iter().any(|name| {
                !used.insert(name)
                    || !columns
                        .iter()
                        .any(|column| column.name == *name && !column.nullable)
            }) {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            definitions.push(format!(
                "PRIMARY KEY ({})",
                primary
                    .iter()
                    .map(|name| identifier(name))
                    .collect::<Vec<_>>()
                    .join(", ")
            ));
        }
        return Ok(IndexPreview {
            sql: format!(
                "CREATE TABLE {} (\n  {}\n) ENGINE=InnoDB",
                table.sql_name(),
                definitions.join(",\n  ")
            ),
            fingerprint: String::new(),
        });
    }

    let structure = describe(conn, table, true).await?;
    if structure.kind != "BASE TABLE" {
        return Err(IssueCode::InvalidSchemaEdit.into());
    }
    let (clause, fingerprint) = match edit {
        SchemaEdit::AddColumn { column } => {
            if structure
                .fields
                .iter()
                .any(|field| field.name.eq_ignore_ascii_case(&column.name))
            {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            (
                format!("ADD COLUMN {}", ddl_column(column, None, no_backslash)?),
                String::new(),
            )
        }
        SchemaEdit::ModifyColumn { original, column } => {
            let field = field(&structure.fields, original)?;
            let prefix = if column.name == *original {
                "MODIFY COLUMN".to_owned()
            } else {
                format!("CHANGE COLUMN {}", identifier(original))
            };
            (
                format!(
                    "{prefix} {}",
                    ddl_column(column, Some(field), no_backslash)?
                ),
                serde_json::to_string(field).unwrap_or_default(),
            )
        }
        SchemaEdit::DropColumn { name } => {
            let field = field(&structure.fields, name)?;
            (
                format!("DROP COLUMN {}", identifier(name)),
                serde_json::to_string(field).unwrap_or_default(),
            )
        }
        SchemaEdit::AddForeignKey {
            name,
            columns,
            referenced_table,
            referenced_columns,
            on_delete,
            on_update,
        } => {
            if columns.len() != referenced_columns.len()
                || structure
                    .foreign_keys
                    .iter()
                    .any(|fk| fk.name.eq_ignore_ascii_case(name))
            {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            let definition = describe(conn, referenced_table, false).await?;
            let local = ddl_columns(columns, &structure.fields)?;
            let remote = ddl_columns(referenced_columns, &definition.fields)?;
            (format!("ADD CONSTRAINT {} FOREIGN KEY ({local}) REFERENCES {} ({remote}) ON DELETE {} ON UPDATE {}",
                ddl_name(name)?, referenced_table.sql_name(), on_delete.sql(), on_update.sql()), String::new())
        }
        SchemaEdit::DropForeignKey { name } => {
            let matching: Vec<_> = structure
                .foreign_keys
                .iter()
                .filter(|fk| fk.name == *name)
                .collect();
            if matching.is_empty() {
                return Err(IssueCode::InvalidSchemaEdit.into());
            }
            (
                format!("DROP FOREIGN KEY {}", identifier(name)),
                serde_json::to_string(&matching).unwrap_or_default(),
            )
        }
        SchemaEdit::CreateTable { .. } => unreachable!(),
    };
    Ok(IndexPreview {
        sql: format!("ALTER TABLE {} {clause}", table.sql_name()),
        fingerprint,
    })
}

pub async fn prepare_schema(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &SchemaEdit,
) -> Result<IndexPreview, Issue> {
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(
        METADATA_TIMEOUT,
        inspect_schema_edit(&mut conn, &table, edit),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn apply_schema(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    edit: &SchemaEdit,
    reviewed: &IndexPreview,
) -> Result<IndexOutcome, Issue> {
    let _operation = state.begin_mutation(session_id)?;
    let mut conn = database::open(state.options(session_id)?).await?;
    let preview = tokio::time::timeout(
        METADATA_TIMEOUT,
        inspect_schema_edit(&mut conn, &table, edit),
    )
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)??;
    if preview.fingerprint != reviewed.fingerprint || preview.sql != reviewed.sql {
        return Err(IssueCode::ChangeConflict.into());
    }
    let started = Instant::now();
    let issue = conn.query_drop(&preview.sql).await.err().map(Issue::from);
    Ok(IndexOutcome {
        sql: preview.sql,
        elapsed_ms: started.elapsed().as_millis() as u64,
        issue,
    })
}

#[derive(Serialize)]
pub struct CellDetail {
    value: Option<String>,
    clipped: bool,
}

pub async fn duplicate_row_values(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    key: Vec<KeyValue>,
) -> Result<HashMap<String, Option<String>>, Issue> {
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(METADATA_TIMEOUT, async {
        let structure = describe(&mut conn, &table, false).await?;
        if !structure.writable {
            return Err(IssueCode::ReadOnlyTable.into());
        }
        let primary: Vec<_> = primary_columns(&structure).collect();
        let (predicate, parameters) = key_parameters(&key, &primary)?;
        let fields: Vec<_> = structure
            .fields
            .iter()
            .filter(|field| field.editable() && !field.extra.contains("auto_increment"))
            .collect();
        let projection = if fields.is_empty() {
            "1".into()
        } else {
            fields
                .iter()
                .map(|field| field.bounded_value(MAX_EDIT_BYTES))
                .collect::<Vec<_>>()
                .join(", ")
        };
        let row: Row = conn
            .exec_first(
                format!(
                    "SELECT {projection} FROM {} WHERE {predicate} LIMIT 1",
                    table.sql_name()
                ),
                Params::Positional(parameters),
            )
            .await?
            .ok_or(IssueCode::ChangeConflict)?;
        fields
            .iter()
            .zip(row.unwrap())
            .map(|(field, value)| {
                let invalid = || Issue::detail(IssueCode::InvalidChangeValue, &field.name);
                let value = match value {
                    Value::Bytes(bytes) if bytes.len() <= MAX_EDIT_BYTES => {
                        Some(String::from_utf8(bytes).map_err(|_| invalid())?)
                    }
                    Value::Bytes(_) => return Err(invalid()),
                    value => exact_cell(&value).ok_or_else(invalid)?,
                };
                Ok((field.name.clone(), value))
            })
            .collect()
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

pub async fn table_cell(
    state: &Workspace,
    session_id: u64,
    table: TableRef,
    column: String,
    key: Vec<KeyValue>,
) -> Result<CellDetail, Issue> {
    let mut conn = database::open(state.options(session_id)?).await?;
    tokio::time::timeout(METADATA_TIMEOUT, async {
        let structure = describe(&mut conn, &table, false).await?;
        let column = field(&structure.fields, &column)?;
        let primary: Vec<_> = primary_columns(&structure).collect();
        let (predicate, parameters) = key_parameters(&key, &primary)?;
        let limit = if column.binary() {
            128 * 1024
        } else {
            1024 * 1024
        };
        let query = format!(
            "SELECT {} FROM {} WHERE {predicate} LIMIT 1",
            column.bounded_value(limit),
            table.sql_name()
        );
        let row: Row = conn
            .exec_first(query, Params::Positional(parameters))
            .await?
            .ok_or(IssueCode::ChangeConflict)?;
        let value = row
            .unwrap()
            .into_iter()
            .next()
            .ok_or(IssueCode::ObjectUnavailable)?;
        Ok(match value {
            Value::NULL => CellDetail {
                value: None,
                clipped: false,
            },
            Value::Bytes(bytes) if column.binary() => {
                let shown = bytes.len().min(limit);
                let mut value = String::with_capacity(shown * 2 + 2);
                value.push_str("0x");
                for byte in &bytes[..shown] {
                    use std::fmt::Write;
                    let _ = write!(&mut value, "{byte:02x}");
                }
                CellDetail {
                    value: Some(value),
                    clipped: shown < bytes.len(),
                }
            }
            Value::Bytes(bytes) => {
                let mut end = bytes.len().min(limit);
                while end < bytes.len() && end > 0 && bytes[end] & 0b1100_0000 == 0b1000_0000 {
                    end -= 1;
                }
                CellDetail {
                    value: Some(String::from_utf8_lossy(&bytes[..end]).into_owned()),
                    clipped: end < bytes.len(),
                }
            }
            value => CellDetail {
                value: Some(value.as_sql(true).trim_matches('\'').to_owned()),
                clipped: false,
            },
        })
    })
    .await
    .map_err(|_| IssueCode::ExplorerTimeout)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[tokio::test]
    #[ignore = "requires a disposable MySQL server; see README"]
    async fn browses_and_updates_a_table_with_an_exact_composite_key() {
        let options = Opts::from_url(&std::env::var("TABLEBEE_TEST_MYSQL_URL").unwrap()).unwrap();
        let mut connection = database::open(options.clone()).await.unwrap();
        let schema = connection
            .query_first::<String, _>("SELECT DATABASE()")
            .await
            .unwrap()
            .unwrap();
        let suffix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_micros();
        let table = TableRef {
            schema,
            name: format!("tablebee_parity_{suffix}"),
        };
        let name = table.sql_name();
        connection.query_drop(format!(
            "CREATE TABLE {name} (id BIGINT UNSIGNED NOT NULL, part VARCHAR(20) NOT NULL, note TEXT NULL, \
             quantity DECIMAL(20,4) NOT NULL DEFAULT 0, PRIMARY KEY (id, part), KEY note_idx (quantity)) ENGINE=InnoDB"
        )).await.unwrap();
        connection
            .query_drop(format!(
                "INSERT INTO {name} VALUES (9007199254740992,'a',NULL,12.3400), \
             (9007199254740993,'a','needle',0), (9007199254740993,'b','needle other',92.1100)"
            ))
            .await
            .unwrap();

        let structure = describe(&mut connection, &table, true).await.unwrap();
        assert_eq!(structure.fields.len(), 4);
        assert!(structure.ddl.contains("CREATE TABLE"));
        assert!(
            structure.writable
                && structure
                    .indexes
                    .iter()
                    .any(|index| index.name == "note_idx")
        );

        let request = |page, filters| PageInput {
            table: table.clone(),
            columns: vec!["note".into()],
            sort: Some(Sort {
                column: "part".into(),
                direction: Direction::Asc,
            }),
            filters,
            page,
            per_page: 1,
        };
        let filters = || {
            vec![Filter {
                column: "id".into(),
                operator: Operator::Eq,
                value: "9007199254740993".into(),
                second: String::new(),
            }]
        };
        let first = read_data(options.clone(), request(0, filters()))
            .await
            .unwrap();
        assert_eq!(first.rows, vec![vec![Some("needle".into())]]);
        assert!(first.has_next && first.editable[0][0]);
        let key = first.keys[0].clone().unwrap();
        assert_eq!(key.len(), 2);

        let second = read_data(options.clone(), request(1, filters()))
            .await
            .unwrap();
        assert_eq!(second.rows, vec![vec![Some("needle other".into())]]);
        assert!(!second.has_next);

        let filter = Filter {
            column: "note".into(),
            operator: Operator::IsNull,
            value: String::new(),
            second: String::new(),
        };
        let missing = read_data(options.clone(), request(0, vec![filter]))
            .await
            .unwrap();
        assert_eq!(missing.rows, vec![vec![None]]);

        let update = |previous: &str, value: Option<&str>| Change::Update {
            key: key.clone(),
            column: "note".into(),
            previous: Some(previous.into()),
            value: value.map(str::to_owned),
        };
        let wrong = apply(
            options.clone(),
            table.clone(),
            vec![update("needle", Some("temporary")), update("stale", None)],
        )
        .await;
        assert!(matches!(
            wrong,
            Err(Issue {
                code: IssueCode::ChangeConflict,
                ..
            })
        ));
        let unchanged = read_data(options.clone(), request(0, filters()))
            .await
            .unwrap();
        assert_eq!(unchanged.rows, first.rows);

        let other_table = TableRef {
            schema: table.schema.clone(),
            name: format!("tablebee_other_{suffix}"),
        };
        connection
            .query_drop(format!(
                "CREATE TABLE {} (id INT PRIMARY KEY) ENGINE=InnoDB",
                other_table.sql_name()
            ))
            .await
            .unwrap();
        let cross_table = apply_set(
            options.clone(),
            vec![
                StagedChange {
                    table: other_table.clone(),
                    change: Change::Insert {
                        values: HashMap::from([("id".into(), Some("1".into()))]),
                    },
                },
                StagedChange {
                    table: table.clone(),
                    change: update("stale", None),
                },
            ],
        )
        .await;
        assert!(matches!(
            cross_table,
            Err(Issue {
                code: IssueCode::ChangeConflict,
                ..
            })
        ));
        let other_count: Option<u64> = connection
            .query_first(format!("SELECT COUNT(*) FROM {}", other_table.sql_name()))
            .await
            .unwrap();
        assert_eq!(other_count, Some(0));
        connection
            .query_drop(format!("DROP TABLE {}", other_table.sql_name()))
            .await
            .unwrap();

        let applied = apply(
            options.clone(),
            table.clone(),
            vec![
                update("needle", Some("")),
                Change::Insert {
                    values: HashMap::from([
                        ("id".into(), Some("9007199254740994".into())),
                        ("part".into(), Some("c".into())),
                        ("note".into(), None),
                    ]),
                },
            ],
        )
        .await
        .unwrap();
        assert_eq!(applied.statements.len(), 2);
        let empty = read_data(options.clone(), request(0, filters()))
            .await
            .unwrap();
        assert_eq!(empty.rows, vec![vec![Some(String::new())]]);
        apply(options.clone(), table.clone(), vec![Change::Delete { key }])
            .await
            .unwrap();
        let survivor = read_data(options, request(0, filters())).await.unwrap();
        assert_eq!(survivor.rows, vec![vec![Some("needle other".into())]]);

        connection
            .query_drop(format!("DROP TABLE {name}"))
            .await
            .unwrap();
    }
}
