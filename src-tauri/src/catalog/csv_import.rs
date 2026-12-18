use std::collections::{BTreeMap, HashSet};

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{field, mutations::validate_value, table_structure, TableRef};
use crate::{
    issue::{Issue, IssueCode},
    workspace::Workspace,
};

pub const CSV_LIMIT: usize = 8 * 1024 * 1024;
const MAX_ROWS: usize = 500;

#[derive(Clone, Copy, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
pub enum Separator {
    Comma,
    Semicolon,
    Tab,
}

#[derive(Deserialize, JsonSchema)]
pub struct CsvImport {
    pub table: TableRef,
    pub csv: String,
    pub separator: Separator,
    /// One target column per source header. Null skips a source column.
    pub mapping: Option<Vec<Option<String>>>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportPreview {
    pub headers: Vec<String>,
    pub mapping: Vec<Option<String>>,
    pub row_count: usize,
    pub rejected: Vec<RejectedRow>,
    pub sample: Vec<BTreeMap<String, Option<String>>>,
    pub(super) rows: Vec<BTreeMap<String, Option<String>>>,
}

#[derive(Serialize)]
pub struct RejectedRow {
    line: usize,
    issue: Issue,
}

impl ImportPreview {
    pub fn changes(&self, table: &TableRef) -> Result<Vec<super::StagedChange>, Issue> {
        if self.rows.is_empty() || !self.rejected.is_empty() {
            return Err(IssueCode::InvalidCsv.into());
        }
        Ok(self
            .rows
            .iter()
            .map(|values| super::StagedChange {
                table: table.clone(),
                change: super::mutations::Change::Insert {
                    values: values
                        .iter()
                        .map(|(name, value)| (name.clone(), value.clone()))
                        .collect(),
                },
            })
            .collect())
    }
}

// Keep the quoted bit so an exported bare \N round-trips separately from "\N".
fn parse(input: &str, separator: Separator) -> Result<Vec<Vec<Option<String>>>, Issue> {
    if input.len() > CSV_LIMIT {
        return Err(IssueCode::CsvLimit.into());
    }
    let delimiter = match separator {
        Separator::Comma => ',',
        Separator::Semicolon => ';',
        Separator::Tab => '\t',
    };
    let mut chars = input.trim_start_matches('\u{feff}').chars().peekable();
    let mut rows = Vec::new();
    let mut row = Vec::new();
    while chars.peek().is_some() {
        let quoted = chars.next_if_eq(&'"').is_some();
        let mut text = String::new();
        if quoted {
            loop {
                match chars.next() {
                    Some('"') if chars.next_if_eq(&'"').is_some() => text.push('"'),
                    Some('"') => break,
                    Some(ch) => text.push(ch),
                    None => return Err(IssueCode::InvalidCsv.into()),
                }
            }
        } else {
            while let Some(ch) = chars.next_if(|ch| *ch != delimiter && *ch != '\r' && *ch != '\n')
            {
                if ch == '"' {
                    return Err(IssueCode::InvalidCsv.into());
                }
                text.push(ch);
            }
        }
        row.push((quoted || text != "\\N").then_some(text));
        if row.len() > crate::results::MAX_COLUMNS {
            return Err(IssueCode::CsvLimit.into());
        }
        match chars.next() {
            Some(ch) if ch == delimiter => {
                if chars.peek().is_none() {
                    row.push(Some(String::new()));
                }
            }
            Some(ch @ ('\r' | '\n')) => {
                if ch == '\r' {
                    chars.next_if_eq(&'\n');
                }
                rows.push(std::mem::take(&mut row));
            }
            None => break,
            _ => return Err(IssueCode::InvalidCsv.into()),
        }
        if rows.len() > MAX_ROWS + 1 {
            return Err(IssueCode::CsvLimit.into());
        }
    }
    if !row.is_empty() {
        rows.push(row);
    }
    if rows.len() > MAX_ROWS + 1 {
        return Err(IssueCode::CsvLimit.into());
    }
    Ok(rows)
}

pub async fn preview_csv_import(
    state: &Workspace,
    session: u64,
    input: CsvImport,
) -> Result<ImportPreview, Issue> {
    let mut csv = parse(&input.csv, input.separator)?.into_iter();
    let headers: Vec<_> = csv
        .next()
        .ok_or(IssueCode::InvalidCsv)?
        .into_iter()
        .map(|name| {
            name.filter(|name| !name.trim().is_empty())
                .ok_or(IssueCode::InvalidCsv)
        })
        .collect::<Result<_, _>>()?;
    let structure = table_structure(state, session, input.table).await?;
    if !structure.writable {
        return Err(IssueCode::ReadOnlyTable.into());
    }
    let mut used = HashSet::new();
    let mapping = input.mapping.unwrap_or_else(|| {
        headers
            .iter()
            .map(|name| {
                field(&structure.fields, name)
                    .ok()
                    .filter(|field| {
                        !field.generated && !field.binary() && used.insert(name.clone())
                    })
                    .map(|_| name.clone())
            })
            .collect()
    });
    used.clear();
    if mapping.len() != headers.len() {
        return Err(IssueCode::InvalidCsv.into());
    }
    let fields = mapping
        .iter()
        .map(|name| {
            name.as_deref()
                .map(|name| {
                    let meta = field(&structure.fields, name)?;
                    if meta.generated || meta.binary() || !used.insert(name.to_owned()) {
                        return Err(Issue::detail(IssueCode::InvalidChangeValue, name));
                    }
                    Ok(meta)
                })
                .transpose()
        })
        .collect::<Result<Vec<_>, Issue>>()?;
    let mut rejected = Vec::new();
    let mut rows = Vec::new();
    for (index, row) in csv.enumerate() {
        let parsed = if row.len() != headers.len() || used.is_empty() {
            Err(IssueCode::InvalidCsv.into())
        } else {
            fields
                .iter()
                .zip(row)
                .filter_map(|(meta, value)| {
                    meta.map(|meta| {
                        validate_value(meta, &value)?;
                        if let Some(text) = &value {
                            let valid = match meta.data_type.as_str() {
                                "tinyint" | "smallint" | "mediumint" | "int" | "integer"
                                | "bigint" | "int2" | "int4" | "int8" => {
                                    if meta.kind.contains("unsigned") {
                                        text.parse::<u64>().is_ok()
                                    } else {
                                        text.parse::<i64>().is_ok()
                                    }
                                }
                                "numeric" | "decimal" | "float" | "double" | "real" | "float4"
                                | "float8" => text.parse::<f64>().is_ok(),
                                "json" | "jsonb" => {
                                    serde_json::from_str::<serde_json::Value>(text).is_ok()
                                }
                                _ => true,
                            };
                            if !valid {
                                return Err(Issue::detail(
                                    IssueCode::InvalidChangeValue,
                                    &meta.name,
                                ));
                            }
                        }
                        Ok((meta.name.clone(), value))
                    })
                })
                .collect()
        };
        match parsed {
            Ok(row) => rows.push(row),
            Err(issue) => rejected.push(RejectedRow {
                line: index + 2,
                issue,
            }),
        }
    }
    let sample = rows.iter().take(5).cloned().collect();
    Ok(ImportPreview {
        headers,
        mapping,
        row_count: rows.len() + rejected.len(),
        rejected,
        sample,
        rows,
    })
}
