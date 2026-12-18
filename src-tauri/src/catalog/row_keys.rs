use mysql_async::Value;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{identifier, Structure};
use crate::issue::{Issue, IssueCode};

#[derive(Clone, Deserialize, Serialize, JsonSchema)]
#[serde(tag = "type", content = "value", rename_all = "camelCase")]
pub enum KeyValue {
    Bytes(Vec<u8>),
    Text(String),
    Int(String),
    UInt(String),
    Float(f32),
    Double(f64),
    Date((u16, u8, u8, u8, u8, u8, u32)),
    Time((bool, u32, u8, u8, u8, u32)),
}

impl KeyValue {
    pub(super) fn from_mysql(value: &Value) -> Option<Self> {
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

pub(super) fn key_parameters(
    key: &[KeyValue],
    columns: &[&str],
) -> Result<(String, Vec<Value>), Issue> {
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

pub(super) fn primary_columns(structure: &Structure) -> impl Iterator<Item = &str> {
    structure
        .indexes
        .iter()
        .filter(|index| index.name == "PRIMARY")
        .filter_map(|index| index.column.as_deref())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn binds_composite_keys_without_rounding_or_dropping_binary_bytes() {
        let keys = [
            KeyValue::UInt("18446744073709551615".into()),
            KeyValue::Bytes(vec![0, 0xff, 0x27]),
        ];
        let (predicate, values) = key_parameters(&keys, &["id", "part"]).unwrap();
        assert_eq!(predicate, "`id` = ? AND `part` = ?");
        assert_eq!(
            values,
            vec![Value::UInt(u64::MAX), Value::Bytes(vec![0, 0xff, 0x27])]
        );
        assert!(matches!(
            key_parameters(&keys[..1], &["id", "part"]),
            Err(Issue {
                code: IssueCode::MissingPrimaryKey,
                ..
            })
        ));
    }
}
