use mysql_async::Value;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::super::{
    field, identifier, row_keys::primary_columns, Direction, Field, Structure, TableRef,
};
use crate::issue::{Issue, IssueCode};

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(super) struct Filter {
    pub(super) column: String,
    pub(super) operator: Operator,
    pub(super) value: String,
    pub(super) second: String,
}

#[derive(Debug, Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub(super) enum Operator {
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

#[derive(Deserialize, Serialize, JsonSchema)]
pub(super) struct Sort {
    pub(super) column: String,
    pub(super) direction: Direction,
}

#[derive(Deserialize, Serialize, JsonSchema)]
#[serde(rename_all = "camelCase")]
pub struct PageInput {
    pub(crate) table: TableRef,
    pub(crate) columns: Vec<String>,
    pub(super) filters: Vec<Filter>,
    pub(super) sort: Option<Sort>,
    pub(crate) page: u32,
    pub(super) per_page: u16,
}

impl PageInput {
    pub(crate) fn entire(table: TableRef) -> Self {
        Self {
            table,
            columns: Vec::new(),
            filters: Vec::new(),
            sort: None,
            page: 0,
            per_page: 100,
        }
    }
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

pub(super) struct TableSelection<'a> {
    pub(super) columns: Vec<&'a Field>,
    pub(super) includes_primary_key: bool,
    pub(super) sql: String,
    pub(super) params: Vec<Value>,
}

pub(super) fn table_selection<'a>(
    structure: &'a Structure,
    request: &PageInput,
    include_keys: bool,
) -> Result<TableSelection<'a>, Issue> {
    if request.filters.len() > 50 {
        return Err(IssueCode::InvalidFilter.into());
    }
    let fields = &structure.fields;
    let primary: Vec<_> = primary_columns(structure).collect();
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
    Ok(TableSelection {
        columns: selected,
        includes_primary_key: include_keys && !primary.is_empty(),
        sql,
        params,
    })
}

#[cfg(test)]
mod filter_tests {
    use super::*;

    fn filter_field(name: &str, kind: &str, data_type: &str) -> Field {
        Field {
            binding_type: None,
            name: name.into(),
            kind: kind.into(),
            data_type: data_type.into(),
            nullable: false,
            default_value: None,
            extra: String::new(),
            collation: None,
            charset: None,
            comment: String::new(),
            ordinal: 1,
            primary: false,
            generated: false,
        }
    }

    #[test]
    fn binds_exact_decimals_and_preserves_literal_contains_searches() {
        let fields = [
            filter_field("amount", "decimal(20,4)", "decimal"),
            filter_field("description", "text", "text"),
        ];
        let mut params = Vec::new();
        let range = Filter {
            column: "amount".into(),
            operator: Operator::Between,
            value: " 9007199254740993.0001 ".into(),
            second: "9007199254740993.0002".into(),
        };
        assert_eq!(
            filter_sql(&range, &fields, &mut params).unwrap(),
            "`amount` BETWEEN CAST(? AS DECIMAL(20,4)) AND CAST(? AS DECIMAL(20,4))"
        );
        let search = Filter {
            column: "description".into(),
            operator: Operator::Contains,
            value: "50%_='".into(),
            second: String::new(),
        };
        assert_eq!(
            filter_sql(&search, &fields, &mut params).unwrap(),
            "`description` LIKE ? ESCAPE '='"
        );
        assert_eq!(
            params,
            vec![
                Value::from("9007199254740993.0001"),
                Value::from("9007199254740993.0002"),
                Value::from("%50=%=_=='%"),
            ]
        );
    }

    #[test]
    fn rejects_invalid_filter_literals_before_building_sql() {
        let fields = [filter_field("amount", "decimal(20,4)", "decimal")];
        for (operator, value) in [(Operator::Is, "10"), (Operator::Eq, "1e10")] {
            let mut params = Vec::new();
            let filter = Filter {
                column: "amount".into(),
                operator,
                value: value.into(),
                second: String::new(),
            };
            assert!(matches!(
                filter_sql(&filter, &fields, &mut params),
                Err(Issue {
                    code: IssueCode::InvalidFilterValue,
                    ..
                })
            ));
            assert!(params.is_empty());
        }
    }
}
