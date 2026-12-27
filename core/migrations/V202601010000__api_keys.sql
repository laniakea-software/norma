-- API keys for external access (the MCP server, and a future regular API).
--
-- Only the SHA-256 hash of each token is stored: the plaintext token is generated
-- at creation, shown once, and never persisted. `scope` is the ApiKeyScope enum
-- discriminant ('read' / 'write'); a 'write' key covers read + write.
CREATE TABLE api_keys (
    id           INTEGER PRIMARY KEY,
    name         TEXT NOT NULL,
    token_hash   TEXT NOT NULL UNIQUE,
    scope        TEXT NOT NULL,   -- ApiKeyScope enum discriminant
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    last_used_at TEXT
);
