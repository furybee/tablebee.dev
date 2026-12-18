use rusqlite::{params_from_iter, Connection};

use super::{
    selection::{Filter, Operator},
    PageInput, TablePage, MAX_PAGE,
};
use crate::{
    catalog::{self, Direction},
    database::{
        sqlite::{identifier, preview_row},
        ColumnInfo,
    },
    issue::{Issue, IssueCode},
    results::MAX_COLUMNS,
};

pub struct Selection {
    pub sql: String,
    pub parameters: Vec<String>,
    pub columns: Vec<ColumnInfo>,
    editable: Vec<bool>,
    key_columns: usize,
}

fn predicate(name: &str, filter: &Filter, parameters: &mut Vec<String>) -> Result<String, Issue> {
    use Operator::*;
    if filter.value.len() > 64 * 1024 || filter.second.len() > 64 * 1024 {
        return Err(IssueCode::InvalidFilterValue.into());
    }
    Ok(match filter.operator {
        IsNull => format!("{name} IS NULL"),
        NotNull => format!("{name} IS NOT NULL"),
        Is | IsNot => {
            let value = filter.value.trim().to_ascii_uppercase();
            if !matches!(value.as_str(), "NULL" | "TRUE" | "FALSE") {
                return Err(IssueCode::InvalidFilterValue.into());
            }
            let operator = if matches!(filter.operator, Is) {
                "IS"
            } else {
                "IS NOT"
            };
            format!("{name} {operator} {value}")
        }
        In | NotIn => {
            let values: Vec<&str> = filter.value.split(',').map(str::trim).collect();
            if values.len() > 200 || values.iter().any(|value| value.is_empty()) {
                return Err(IssueCode::InvalidFilterValue.into());
            }
            let placeholders = vec!["?"; values.len()].join(", ");
            parameters.extend(values.into_iter().map(str::to_owned));
            let operator = if matches!(filter.operator, In) {
                "IN"
            } else {
                "NOT IN"
            };
            format!("{name} {operator} ({placeholders})")
        }
        Between | NotBetween => {
            parameters.extend([filter.value.clone(), filter.second.clone()]);
            let operator = if matches!(filter.operator, Between) {
                "BETWEEN"
            } else {
                "NOT BETWEEN"
            };
            format!("{name} {operator} ? AND ?")
        }
        Contains | NotContains => {
            parameters.push(filter.value.clone());
            let operator = if matches!(filter.operator, Contains) {
                ">"
            } else {
                "="
            };
            format!("instr(CAST({name} AS TEXT), ?) {operator} 0")
        }
        Regexp | NotRegexp => return Err(IssueCode::InvalidFilter.into()),
        _ => {
            let operator = match filter.operator {
                Eq => "=",
                Ne => "<>",
                Gt => ">",
                Ge => ">=",
                Lt => "<",
                Le => "<=",
                Like => "LIKE",
                NotLike => "NOT LIKE",
                _ => unreachable!(),
            };
            parameters.push(filter.value.clone());
            format!("{name} {operator} ?")
        }
    })
}

pub fn statement(conn: &Connection, request: &PageInput, paged: bool) -> Result<Selection, Issue> {
    if request.filters.len() > 50 || (paged && !(1..=MAX_PAGE).contains(&request.per_page)) {
        return Err(IssueCode::InvalidPage.into());
    }
    let fields = catalog::sqlite::fields(conn, &request.table)?;
    let find = |name: &str| {
        fields
            .iter()
            .map(|(field, _)| field)
            .find(|field| field.name == name)
            .ok_or_else(|| Issue::detail(IssueCode::InvalidFilter, name))
    };
    let selected = if request.columns.is_empty() {
        fields.iter().map(|(field, _)| field).collect()
    } else {
        request
            .columns
            .iter()
            .map(|name| find(name))
            .collect::<Result<Vec<_>, _>>()?
    };
    if selected.len() > MAX_COLUMNS {
        return Err(IssueCode::ColumnLimit.into());
    }
    let columns = selected
        .iter()
        .map(|field| ColumnInfo {
            name: field.name.clone(),
            kind: field.kind.clone(),
        })
        .collect();
    let editable = selected.iter().map(|field| field.editable()).collect();
    let mut projection = selected
        .iter()
        .map(|field| identifier(&field.name))
        .collect::<Vec<_>>();
    let key_start = projection.len();
    if paged && catalog::sqlite::writable(conn, &request.table)? {
        projection.extend(
            fields
                .iter()
                .filter(|(_, position)| *position > 0)
                .map(|(field, _)| identifier(&field.name)),
        );
    }
    let key_columns = projection.len() - key_start;
    let mut sql = format!(
        "SELECT {} FROM {}",
        projection.join(", "),
        request.table.sqlite_name()
    );
    let mut parameters = Vec::new();
    if !request.filters.is_empty() {
        let filters = request
            .filters
            .iter()
            .map(|filter| {
                predicate(
                    &identifier(&find(&filter.column)?.name),
                    filter,
                    &mut parameters,
                )
            })
            .collect::<Result<Vec<_>, _>>()?
            .join(" AND ");
        sql.push_str(&format!(" WHERE {filters}"));
    }
    let mut order = Vec::new();
    if let Some(sort) = &request.sort {
        let name = identifier(&find(&sort.column)?.name);
        let direction = match sort.direction {
            Direction::Asc => "ASC",
            Direction::Desc => "DESC",
        };
        order.push(format!("{name} {direction}"));
    }
    let mut keys: Vec<_> = fields
        .iter()
        .filter(|(field, position)| {
            *position > 0
                && request
                    .sort
                    .as_ref()
                    .is_none_or(|sort| sort.column != field.name)
        })
        .collect();
    keys.sort_by_key(|(_, position)| *position);
    order.extend(keys.iter().map(|(field, _)| identifier(&field.name)));
    if !order.is_empty() {
        sql.push_str(&format!(" ORDER BY {}", order.join(", ")));
    }
    if paged {
        sql.push_str(&format!(
            " LIMIT {} OFFSET {}",
            request.per_page + 1,
            offset(request)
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

fn offset(request: &PageInput) -> u64 {
    u64::from(request.page) * u64::from(request.per_page)
}

pub(super) fn page(conn: &Connection, request: PageInput) -> Result<TablePage, Issue> {
    let started = std::time::Instant::now();
    let Selection {
        sql,
        parameters,
        columns,
        editable,
        key_columns,
    } = statement(conn, &request, true)?;
    let mut statement = conn.prepare(&sql)?;
    let mut rows = statement.query(params_from_iter(&parameters))?;
    let mut result = TablePage {
        columns,
        rows: Vec::new(),
        keys: Vec::new(),
        editable: Vec::new(),
        row_offset: offset(&request),
        has_next: false,
        clipped: false,
        sql,
        elapsed_ms: 0,
    };
    while let Some(row) = rows.next()? {
        if result.rows.len() == usize::from(request.per_page) {
            result.has_next = true;
            break;
        }
        let count = result.columns.len();
        let key = (key_columns > 0)
            .then(|| {
                (count..count + key_columns)
                    .map(|index| {
                        row.get_ref(index)
                            .ok()
                            .and_then(catalog::row_changes::sqlite_key)
                    })
                    .collect::<Option<Vec<_>>>()
            })
            .flatten();
        let (values, clipped) = preview_row(row, count)?;
        result.clipped |= clipped;
        result.editable.push(
            editable
                .iter()
                .zip(&values)
                .enumerate()
                .map(|(index, (allowed, shown))| {
                    let exact = row
                        .get_ref(index)
                        .ok()
                        .and_then(catalog::row_changes::sqlite_exact);
                    key.is_some() && *allowed && exact.as_ref() == Some(shown)
                })
                .collect(),
        );
        result.keys.push(key);
        result.rows.push(values);
    }
    result.elapsed_ms = started.elapsed().as_millis() as u64;
    Ok(result)
}
