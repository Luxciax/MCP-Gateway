-- MCP Gateway v2 initial relational schema (SQLite WAL + foreign keys)
-- All high-entropy OAuth codes/tokens are stored exclusively as SHA-256 hex digests.
-- Active MCP sessions and live SSE streams remain in bounded memory and are not persisted here.

PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS schema_migrations (
    version INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    checksum TEXT NOT NULL,
    applied_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS secrets (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL,               -- e.g. 'upstream_bearer', 'oauth_cookie_key'
    ciphertext BLOB NOT NULL,
    nonce BLOB NOT NULL,
    key_version INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS owners (
    id TEXT PRIMARY KEY,
    username TEXT NOT NULL UNIQUE,
    password_hash TEXT NOT NULL,      -- Argon2id PHC string
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    disabled_at TEXT
);

CREATE TABLE IF NOT EXISTS owner_sessions (
    session_hash TEXT PRIMARY KEY,    -- SHA-256 hex of opaque cookie token
    owner_id TEXT NOT NULL REFERENCES owners(id) ON DELETE CASCADE,
    csrf_secret TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT
);

CREATE TABLE IF NOT EXISTS issuers (
    id TEXT PRIMARY KEY,
    issuer_uri TEXT NOT NULL UNIQUE,  -- Canonical origin, e.g. https://auth.example.com
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS projects (
    id TEXT PRIMARY KEY,              -- Immutable internal ID (prj_...)
    slug TEXT NOT NULL UNIQUE,        -- Lowercase alphanumeric + hyphen
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    migration_state TEXT NOT NULL DEFAULT 'gateway_only'
        CHECK (migration_state IN ('legacy', 'parallel', 'gateway_only', 'rollback')),
    legacy_public_url TEXT,
    revision INTEGER NOT NULL DEFAULT 1,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS upstreams (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL UNIQUE REFERENCES projects(id) ON DELETE CASCADE,
    endpoint TEXT NOT NULL,           -- Validated loopback HTTP(S) URL
    auth_type TEXT NOT NULL DEFAULT 'none'
        CHECK (auth_type IN ('none', 'static_bearer')),
    secret_id TEXT REFERENCES secrets(id) ON DELETE RESTRICT,
    timeout_ms INTEGER NOT NULL DEFAULT 30000 CHECK (timeout_ms >= 1000 AND timeout_ms <= 600000),
    sse_keepalive_secs INTEGER NOT NULL DEFAULT 20 CHECK (sse_keepalive_secs >= 0 AND sse_keepalive_secs <= 90),
    enabled INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS routes (
    id TEXT PRIMARY KEY,
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    hostname TEXT NOT NULL,           -- Lowercase canonical hostname
    path TEXT NOT NULL,               -- Canonical path, e.g. '/mcp'
    resource_uri TEXT NOT NULL UNIQUE,-- Canonical RFC 8707 resource URI, e.g. https://coding.example.com/mcp
    issuer_id TEXT NOT NULL REFERENCES issuers(id) ON DELETE RESTRICT,
    published INTEGER NOT NULL DEFAULT 0 CHECK (published IN (0, 1)),
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    UNIQUE (hostname, path)
);

CREATE TABLE IF NOT EXISTS project_policies (
    project_id TEXT PRIMARY KEY REFERENCES projects(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL DEFAULT 1,
    tool_mode TEXT NOT NULL DEFAULT 'deny_all'
        CHECK (tool_mode IN ('deny_all', 'allow_list', 'allow_all')),
    allow_resources INTEGER NOT NULL DEFAULT 0 CHECK (allow_resources IN (0, 1)),
    allow_prompts INTEGER NOT NULL DEFAULT 0 CHECK (allow_prompts IN (0, 1)),
    capabilities_json TEXT NOT NULL DEFAULT '{}',
    updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS tool_rules (
    project_id TEXT NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    tool_name TEXT NOT NULL,
    effect TEXT NOT NULL CHECK (effect IN ('allow', 'deny')),
    updated_at TEXT NOT NULL,
    PRIMARY KEY (project_id, tool_name)
);

CREATE TABLE IF NOT EXISTS oauth_clients (
    id TEXT PRIMARY KEY,              -- OAuth client_id
    issuer_id TEXT NOT NULL REFERENCES issuers(id) ON DELETE RESTRICT,
    client_name TEXT,
    auth_method TEXT NOT NULL DEFAULT 'none'
        CHECK (auth_method IN ('none', 'client_secret_post', 'client_secret_basic')),
    secret_hash TEXT,                 -- SHA-256 hex if confidential
    registration_source TEXT NOT NULL DEFAULT 'dcr'
        CHECK (registration_source IN ('dcr', 'preregistered')),
    status TEXT NOT NULL DEFAULT 'registered'
        CHECK (status IN ('registered', 'disabled')),
    created_at TEXT NOT NULL,
    last_used_at TEXT,
    expires_at TEXT                   -- Cleanup deadline for unauthorized DCR clients
);

CREATE TABLE IF NOT EXISTS oauth_redirect_uris (
    client_id TEXT NOT NULL REFERENCES oauth_clients(id) ON DELETE CASCADE,
    redirect_uri TEXT NOT NULL,
    PRIMARY KEY (client_id, redirect_uri)
);

CREATE TABLE IF NOT EXISTS oauth_grants (
    id TEXT PRIMARY KEY,
    client_id TEXT NOT NULL REFERENCES oauth_clients(id) ON DELETE CASCADE,
    owner_id TEXT NOT NULL REFERENCES owners(id) ON DELETE CASCADE,
    route_id TEXT NOT NULL REFERENCES routes(id) ON DELETE CASCADE,
    scope TEXT NOT NULL,
    offline_access INTEGER NOT NULL DEFAULT 1 CHECK (offline_access IN (0, 1)),
    status TEXT NOT NULL DEFAULT 'active'
        CHECK (status IN ('active', 'revoked')),
    created_at TEXT NOT NULL,
    last_used_at TEXT,
    revoked_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_oauth_grants_lookup
    ON oauth_grants (client_id, route_id, status);

CREATE TABLE IF NOT EXISTS oauth_codes (
    code_hash TEXT PRIMARY KEY,       -- SHA-256 hex of authorization code
    grant_id TEXT NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE,
    client_id TEXT NOT NULL REFERENCES oauth_clients(id) ON DELETE CASCADE,
    route_id TEXT NOT NULL REFERENCES routes(id) ON DELETE CASCADE,
    redirect_uri TEXT NOT NULL,
    pkce_challenge TEXT NOT NULL,
    pkce_method TEXT NOT NULL CHECK (pkce_method = 'S256'),
    resource_uri TEXT NOT NULL,
    scope TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at TEXT
);

CREATE TABLE IF NOT EXISTS oauth_token_families (
    id TEXT PRIMARY KEY,
    grant_id TEXT NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL,
    idle_expires_at TEXT NOT NULL,
    absolute_expires_at TEXT NOT NULL,
    revoked_at TEXT,
    compromised_at TEXT
);

CREATE TABLE IF NOT EXISTS oauth_refresh_tokens (
    token_hash TEXT PRIMARY KEY,      -- SHA-256 hex of opaque refresh token
    family_id TEXT NOT NULL REFERENCES oauth_token_families(id) ON DELETE CASCADE,
    generation INTEGER NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    used_at TEXT,
    replaced_by TEXT REFERENCES oauth_refresh_tokens(token_hash),
    UNIQUE (family_id, generation)
);

CREATE TABLE IF NOT EXISTS oauth_access_tokens (
    token_hash TEXT PRIMARY KEY,      -- SHA-256 hex of opaque access token
    grant_id TEXT NOT NULL REFERENCES oauth_grants(id) ON DELETE CASCADE,
    family_id TEXT REFERENCES oauth_token_families(id) ON DELETE CASCADE,
    resource_uri TEXT NOT NULL,
    scope TEXT NOT NULL,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL,
    revoked_at TEXT
);

CREATE INDEX IF NOT EXISTS idx_oauth_access_tokens_grant
    ON oauth_access_tokens (grant_id, revoked_at);

CREATE TABLE IF NOT EXISTS change_plans (
    plan_id TEXT PRIMARY KEY,
    project_id TEXT,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    base_revision INTEGER,
    risk_level TEXT NOT NULL CHECK (risk_level IN ('l0', 'l1', 'l2')),
    approval_required INTEGER NOT NULL CHECK (approval_required IN (0, 1)),
    payload_json TEXT NOT NULL,
    diff_json TEXT NOT NULL,
    digest TEXT NOT NULL,
    approved_by TEXT,
    approved_at TEXT,
    applied_at TEXT,
    created_at TEXT NOT NULL,
    expires_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS audit_events (
    id TEXT PRIMARY KEY,
    actor TEXT NOT NULL,
    action TEXT NOT NULL,
    target TEXT NOT NULL,
    diagnostic_code TEXT,
    outcome TEXT NOT NULL CHECK (outcome IN ('ok', 'denied', 'error')),
    request_id TEXT,
    details_json TEXT NOT NULL DEFAULT '{}', -- Strictly redacted metadata only
    created_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_audit_events_created_at
    ON audit_events (created_at DESC);
