//! Bearer-token auth and loopback-only request validation for the MCP server.
//!
//! Tokens are looked up by SHA-256 hash in the `api_keys` table on every
//! request (no cache yet — see the plan for a possible short-lived cache).
//! The authenticated key is attached to request extensions so downstream
//! layers (scope enforcement) can read it.

use axum::extract::{Request, State};
use axum::http::header::{AUTHORIZATION, HOST, ORIGIN};
use axum::http::{HeaderMap, StatusCode};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use tauri::{AppHandle, Manager, Runtime};

use crate::commands::db::DbState;
use crate::models::api_key::ApiKeyScope;
use crate::services::api_keys::ApiKeyStore;

/// An authenticated API key, attached to request extensions after auth.
/// Read by the scope-enforcement layer and by dev-log attribution.
#[derive(Clone, Debug)]
pub struct AuthenticatedKey {
    pub name: String,
    pub scope: ApiKeyScope,
}

/// State shared with the auth middleware.
pub struct AuthContext<R: Runtime> {
    pub app: AppHandle<R>,
    pub port: u16,
}

impl<R: Runtime> Clone for AuthContext<R> {
    fn clone(&self) -> Self {
        Self {
            app: self.app.clone(),
            port: self.port,
        }
    }
}

/// Loopback hosts allowed to reach the server (DNS-rebinding protection).
fn host_allowed(headers: &HeaderMap, port: u16) -> bool {
    let Some(host) = headers.get(HOST).and_then(|v| v.to_str().ok()) else {
        return false;
    };
    let host = host.to_ascii_lowercase();
    host == format!("127.0.0.1:{port}") || host == format!("localhost:{port}")
}

/// When present (browsers), the Origin must be the loopback origin of the server.
fn origin_allowed(headers: &HeaderMap, port: u16) -> bool {
    let Some(origin) = headers.get(ORIGIN).and_then(|v| v.to_str().ok()) else {
        return true;
    };
    let origin = origin.to_ascii_lowercase();
    origin == format!("http://127.0.0.1:{port}") || origin == format!("http://localhost:{port}")
}

/// Extract the bearer token from the Authorization header (scheme is case-insensitive per RFC 6750).
fn bearer_token(headers: &HeaderMap) -> Option<&str> {
    let value = headers.get(AUTHORIZATION)?.to_str().ok()?;
    let (scheme, token) = value.split_once(' ')?;
    if !scheme.eq_ignore_ascii_case("bearer") || token.is_empty() {
        return None;
    }
    Some(token)
}

/// Authenticate the request: loopback Host/Origin, then bearer token against the `api_keys` table. On success the key
/// is attached to the request extensions and `last_used_at` is updated (best-effort).
pub async fn middleware<R: Runtime>(State(ctx): State<AuthContext<R>>, mut request: Request, next: Next) -> Response {
    if !host_allowed(request.headers(), ctx.port) || !origin_allowed(request.headers(), ctx.port) {
        return StatusCode::FORBIDDEN.into_response();
    }
    let Some(token) = bearer_token(request.headers()) else {
        return StatusCode::UNAUTHORIZED.into_response();
    };
    let hash = ApiKeyStore::hash_token(token);
    let key = {
        let state = ctx.app.state::<DbState>();
        let guard = state.lock().unwrap();
        let Some(db) = guard.as_ref() else {
            return StatusCode::SERVICE_UNAVAILABLE.into_response();
        };
        let store = ApiKeyStore::new();
        match store.find_by_hash(db.conn(), &hash) {
            Ok(Some(key)) => {
                let _ = store.touch(db.conn(), key.id);
                key
            }
            Ok(None) => return StatusCode::UNAUTHORIZED.into_response(),
            Err(_) => return StatusCode::INTERNAL_SERVER_ERROR.into_response(),
        }
    };
    request.extensions_mut().insert(AuthenticatedKey {
        name: key.name,
        scope: key.scope,
    });
    next.run(request).await
}
