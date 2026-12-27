use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use specta::Type;

use crate::models::sql_enum::impl_sql_enum;

enum_with_all! {
    /// Access scope of an API key. `Write` is a superset: it covers read + write.
    /// Stored on `api_keys.scope` as the snake_case discriminant.
    #[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Type, schemars::JsonSchema)]
    #[serde(rename_all = "snake_case")]
    pub enum ApiKeyScope {
        Read,
        Write,
    }
}

impl_sql_enum!(ApiKeyScope);

/// An API key row, including the token hash. Deliberately not `Serialize`: the hash must
/// never leave the backend — public listings use [`ApiKeyInfo`] instead.
#[derive(Clone, Debug, PartialEq)]
pub struct ApiKey {
    pub id: i32,
    pub name: String,
    pub token_hash: String,
    pub scope: ApiKeyScope,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

/// Public metadata of an API key (no token hash). What list commands return.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Type, schemars::JsonSchema)]
pub struct ApiKeyInfo {
    pub id: i32,
    pub name: String,
    pub scope: ApiKeyScope,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
}

impl From<ApiKey> for ApiKeyInfo {
    fn from(key: ApiKey) -> Self {
        Self {
            id: key.id,
            name: key.name,
            scope: key.scope,
            created_at: key.created_at,
            last_used_at: key.last_used_at,
        }
    }
}
