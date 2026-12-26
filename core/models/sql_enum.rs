/// Implement `FromSql`/`ToSql` for a `#[serde(rename_all = "snake_case")]` enum
/// stored as its TEXT discriminant.
///
/// Helper for your domain models; the allows silence the unused warnings until
/// your first model uses it.
#[allow(unused_macros)]
macro_rules! impl_sql_enum {
    ($ty:ty) => {
        impl rusqlite::types::FromSql for $ty {
            fn column_result(value: rusqlite::types::ValueRef<'_>) -> rusqlite::types::FromSqlResult<Self> {
                let s = value.as_str()?;
                serde_json::from_value(serde_json::Value::String(s.to_string()))
                    .map_err(|e| rusqlite::types::FromSqlError::Other(Box::new(e)))
            }
        }
        impl rusqlite::types::ToSql for $ty {
            fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
                let value = serde_json::to_value(self).unwrap();
                let s = value.as_str().unwrap().to_string();
                Ok(rusqlite::types::ToSqlOutput::from(s))
            }
        }
    };
}
#[allow(unused_imports)]
pub(crate) use impl_sql_enum;
