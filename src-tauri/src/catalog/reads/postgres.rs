use tokio_postgres::Client;

use super::selection::{Filter, Operator};
use super::{PageInput, TablePage, MAX_PAGE};
use crate::{
    catalog::{field, postgres, Direction, Field},
    database::{
        postgres::{identifier, preview_row},
        ColumnInfo,
    },
    issue::{Issue, IssueCode},
    results::MAX_CELL_BYTES,
};

pub struct Selection {
    pub sql: String,
    pub parameters: Vec<String>,
    pub columns: Vec<ColumnInfo>,
    editable: Vec<bool>,
    key_columns: usize,
}

fn filter_sql(
    filter: &Filter,
    field: &Field,
    parameters: &mut Vec<String>,
) -> Result<String, Issue> {
    use Operator::*;
    let name = identifier(&field.name);
    if filter.value.len() > 64 * 1024 || filter.second.len() > 64 * 1024 {
        return Err(IssueCode::InvalidFilterValue.into());
    }
    let mut parameter = |value: &str| {
        parameters.push(value.to_owned());
        format!("${}::text", parameters.len())
    };
    let comparison = match filter.operator {
        IsNull => format!("{name} IS NULL"),
        NotNull => format!("{name} IS NOT NULL"),
        Is | IsNot => {
            let value = filter.value.trim().to_ascii_uppercase();
            if !matches!(value.as_str(), "NULL" | "TRUE" | "FALSE" | "UNKNOWN") {
                return Err(IssueCode::InvalidFilterValue.into());
            }
            let operator = if matches!(filter.operator, Is) {
                "IS"
            } else {
                "IS NOT"
            };
            format!("{name} {operator} {value}")
        }
        Contains | NotContains => {
            let operator = if matches!(filter.operator, Contains) {
                ">"
            } else {
                "="
            };
            format!(
                "pg_catalog.strpos({name}::text, {}) {operator} 0",
                parameter(&filter.value)
            )
        }
        Like | NotLike | Regexp | NotRegexp => {
            let operator = match filter.operator {
                Like => "LIKE",
                NotLike => "NOT LIKE",
                Regexp => "~",
                _ => "!~",
            };
            format!("{name}::text {operator} {}", parameter(&filter.value))
        }
        _ => {
            let mut typed = |value: &str| format!("({})::{}", parameter(value), field.kind);
            match filter.operator {
                In | NotIn => {
                    let values: Vec<_> = filter.value.split(',').map(str::trim).collect();
                    if values.len() > 200 || values.iter().any(|value| value.is_empty()) {
                        return Err(IssueCode::InvalidFilterValue.into());
                    }
                    let values = values
                        .into_iter()
                        .map(&mut typed)
                        .collect::<Vec<_>>()
                        .join(", ");
                    let operator = if matches!(filter.operator, In) {
                        "IN"
                    } else {
                        "NOT IN"
                    };
                    format!("{name} {operator} ({values})")
                }
                Between | NotBetween => {
                    let operator = if matches!(filter.operator, Between) {
                        "BETWEEN"
                    } else {
                        "NOT BETWEEN"
                    };
                    format!(
                        "{name} {operator} {} AND {}",
                        typed(&filter.value),
                        typed(&filter.second)
                    )
                }
                _ => {
                    let operator = match filter.operator {
                        Eq => "=",
                        Ne => "<>",
                        Gt => ">",
                        Ge => ">=",
                        Lt => "<",
                        Le => "<=",
                        _ => return Err(IssueCode::InvalidFilter.into()),
                    };
                    format!("{name} {operator} {}", typed(&filter.value))
                }
            }
        }
    };
    Ok(comparison)
}

pub async fn statement(
    client: &Client,
    request: &PageInput,
    paged: bool,
) -> Result<Selection, Issue> {
    if request.filters.len() > 50 || (paged && !(1..=MAX_PAGE).contains(&request.per_page)) {
        return Err(IssueCode::InvalidPage.into());
    }
    let structure = postgres::describe(client, &request.table, false).await?;
    let selected: Vec<&Field> = if request.columns.is_empty() {
        structure.fields.iter().collect()
    } else {
        request
            .columns
            .iter()
            .map(|name| field(&structure.fields, name))
            .collect::<Result<_, _>>()?
    };
    if selected.is_empty() || selected.len() > crate::results::MAX_COLUMNS {
        return Err(IssueCode::InvalidPage.into());
    }
    let columns = selected
        .iter()
        .map(|field| ColumnInfo {
            name: field.name.clone(),
            kind: field.kind.clone(),
        })
        .collect();
    let editable = selected.iter().map(|field| field.editable()).collect();
    let mut values = selected
        .iter()
        .map(|field| {
            let name = identifier(&field.name);
            if paged {
                format!("pg_catalog.left({name}::text, {})", MAX_CELL_BYTES + 1)
            } else {
                format!("{name}::text")
            }
        })
        .collect::<Vec<_>>();
    let key_start = values.len();
    if paged && structure.writable {
        values.extend(
            structure
                .fields
                .iter()
                .filter(|field| field.primary)
                .map(|field| format!("pg_catalog.left({}::text, 4097)", identifier(&field.name))),
        );
    }
    let key_columns = values.len() - key_start;
    let mut sql = format!(
        "SELECT {} FROM {}",
        values.join(", "),
        postgres::table_name(&request.table)
    );
    let mut parameters = Vec::new();
    if !request.filters.is_empty() {
        let filters = request
            .filters
            .iter()
            .map(|filter| {
                filter_sql(
                    filter,
                    field(&structure.fields, &filter.column)?,
                    &mut parameters,
                )
            })
            .collect::<Result<Vec<_>, _>>()?
            .join(" AND ");
        sql.push_str(&format!(" WHERE {filters}"));
    }
    let mut order = Vec::new();
    if let Some(sort) = &request.sort {
        let name = identifier(&field(&structure.fields, &sort.column)?.name);
        let direction = match sort.direction {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        };
        order.push(format!("{name} {direction}"));
    }
    order.extend(
        structure
            .fields
            .iter()
            .filter(|field| {
                field.primary
                    && request
                        .sort
                        .as_ref()
                        .is_none_or(|sort| sort.column != field.name)
            })
            .map(|field| identifier(&field.name)),
    );
    if !order.is_empty() {
        sql.push_str(&format!(" ORDER BY {}", order.join(", ")));
    }
    if paged {
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            request.per_page + 1,
            u64::from(request.page) * u64::from(request.per_page)
        ));
    }
    Ok(Selection {
        sql,
        parameters,
        columns,
        editable,
        key_columns,
    })
}

pub async fn page(client: &Client, request: PageInput) -> Result<TablePage, Issue> {
    let started = std::time::Instant::now();
    let Selection {
        sql,
        parameters,
        columns,
        editable,
        key_columns,
    } = statement(client, &request, true).await?;
    let stream = client.query_raw(&sql, parameters.iter()).await?;
    tokio::pin!(stream);
    let mut result = TablePage {
        columns,
        rows: Vec::new(),
        keys: Vec::new(),
        editable: Vec::new(),
        row_offset: u64::from(request.page) * u64::from(request.per_page),
        has_next: false,
        clipped: false,
        sql,
        elapsed_ms: 0,
    };
    use futures_util::TryStreamExt;
    while let Some(row) = stream.try_next().await? {
        if result.rows.len() == usize::from(request.per_page) {
            result.has_next = true;
            break;
        }
        let count = result.columns.len();
        let key = (key_columns > 0)
            .then(|| {
                (count..count + key_columns)
                    .map(|index| crate::catalog::row_changes::postgres_key(row.get(index)))
                    .collect::<Option<Vec<_>>>()
            })
            .flatten();
        let (values, clipped) =
            preview_row((0..count).map(|index| row.get::<_, Option<&str>>(index)));
        result.clipped |= clipped;
        result.editable.push(
            editable
                .iter()
                .zip(&values)
                .enumerate()
                .map(|(index, (allowed, shown))| {
                    let original: Option<&str> = row.get(index);
                    key.is_some() && *allowed && original == shown.as_deref()
                })
                .collect(),
        );
        result.keys.push(key);
        result.rows.push(values);
    }
    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}
