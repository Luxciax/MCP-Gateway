use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::{Host, Url};

pub const RESERVED_SLUGS: &[&str] = &[
    "admin",
    "api",
    "assets",
    "auth",
    "health",
    "healthz",
    "login",
    "logout",
    "mcp",
    "metrics",
    "oauth",
    "ready",
    "register",
    "revoke",
    "static",
    "system",
    "token",
    "well-known",
];

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ValidationError {
    #[error("slug must be 2..=48 chars of lowercase letters, digits, or single hyphens")]
    InvalidSlugFormat,
    #[error("slug '{0}' is reserved")]
    ReservedSlug(String),
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("upstream URL must use http or https scheme")]
    InvalidUpstreamScheme,
    #[error("upstream URL must not contain username, password, or fragment")]
    UnsafeUpstreamUrl,
    #[error("upstream host '{0}' is not an allowed loopback address")]
    NonLoopbackUpstream(String),
    #[error("upstream URL must specify an explicit port")]
    MissingUpstreamPort,
    #[error("public URI must use https scheme without userinfo, query, or fragment")]
    InvalidPublicUri,
    #[error("route path must start with '/' and contain no '..' or query/fragment")]
    InvalidRoutePath,
    #[error("display name must be 1..=80 non-empty characters")]
    InvalidDisplayName,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Slug(String);

impl Slug {
    pub fn parse(raw: &str) -> Result<Self, ValidationError> {
        let s = raw.trim();
        if !(2..=48).contains(&s.len()) {
            return Err(ValidationError::InvalidSlugFormat);
        }
        let bytes = s.as_bytes();
        if bytes[0] == b'-' || bytes[bytes.len() - 1] == b'-' {
            return Err(ValidationError::InvalidSlugFormat);
        }
        let mut prev_hyphen = false;
        for &b in bytes {
            let valid = b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-';
            if !valid || (b == b'-' && prev_hyphen) {
                return Err(ValidationError::InvalidSlugFormat);
            }
            prev_hyphen = b == b'-';
        }
        if RESERVED_SLUGS.contains(&s) {
            return Err(ValidationError::ReservedSlug(s.to_string()));
        }
        Ok(Self(s.to_string()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

pub fn validate_display_name(raw: &str) -> Result<String, ValidationError> {
    let trimmed = raw.trim();
    let count = trimmed.chars().count();
    if count == 0 || count > 80 {
        return Err(ValidationError::InvalidDisplayName);
    }
    Ok(trimmed.to_string())
}

/// Validates an upstream MCP endpoint under v1 strict SSRF guardrails:
/// explicit loopback host, explicit port, no userinfo/fragment, http/https only.
pub fn validate_loopback_upstream(raw: &str) -> Result<Url, ValidationError> {
    let url = Url::parse(raw.trim()).map_err(|e| ValidationError::InvalidUrl(e.to_string()))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(ValidationError::InvalidUpstreamScheme);
    }
    if !url.username().is_empty() || url.password().is_some() || url.fragment().is_some() {
        return Err(ValidationError::UnsafeUpstreamUrl);
    }
    let is_loopback = match url.host() {
        Some(Host::Domain(d)) => d.eq_ignore_ascii_case("localhost"),
        Some(Host::Ipv4(ip)) => ip.is_loopback(),
        Some(Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if !is_loopback {
        let host_str = url.host_str().unwrap_or("<empty>").to_string();
        return Err(ValidationError::NonLoopbackUpstream(host_str));
    }
    if url.port().is_none() {
        return Err(ValidationError::MissingUpstreamPort);
    }
    Ok(url)
}

/// Validates canonical public HTTPS URI (issuer or protected resource URI).
pub fn validate_public_https_uri(raw: &str) -> Result<Url, ValidationError> {
    let url = Url::parse(raw.trim()).map_err(|e| ValidationError::InvalidUrl(e.to_string()))?;
    if url.scheme() != "https"
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || url.host_str().is_none()
    {
        return Err(ValidationError::InvalidPublicUri);
    }
    Ok(url)
}

/// Validates canonical route path such as `/mcp` or `/mcp/wiki`.
pub fn validate_route_path(raw: &str) -> Result<String, ValidationError> {
    let path = raw.trim();
    if !path.starts_with('/')
        || path.contains('?')
        || path.contains('#')
        || path.contains("..")
        || path.contains("//")
        || path.contains('\\')
        || (path.len() > 1 && path.ends_with('/'))
    {
        return Err(ValidationError::InvalidRoutePath);
    }
    Ok(path.to_string())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RiskLevel {
    /// Read-only observation (status, lists, redacted logs).
    L0,
    /// Draft/safe mutations and read-only upstream probing.
    L1,
    /// High-impact changes requiring explicit trusted approval.
    L2,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MigrationState {
    Legacy,
    Parallel,
    GatewayOnly,
    Rollback,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpstreamAuthType {
    None,
    StaticBearer,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolMode {
    DenyAll,
    AllowList,
    AllowAll,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolEffect {
    Allow,
    Deny,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OAuthClientStatus {
    Registered,
    Disabled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GrantStatus {
    Active,
    Revoked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum DiagnosticCode {
    Discovery401,
    UnknownClient,
    ConsentRequired,
    TokenExpired,
    TokenRevoked,
    TokenReplayDetected,
    AudienceMismatch,
    ToolForbidden,
    MethodDisabled,
    ProjectPaused,
    RouteUnpublished,
    UpstreamAuthFailed,
    UpstreamUnreachable,
    UpstreamProtocolError,
    TunnelDegraded,
    StorageError,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ServiceHealthState {
    Initializing,
    Healthy,
    Degraded,
    Unavailable,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
pub struct HealthDimensions {
    pub process_alive: bool,
    pub http_reachable: bool,
    pub protocol_ready: bool,
    pub auth_ready: bool,
    pub public_reachable: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Project {
    pub id: String,
    pub slug: Slug,
    pub name: String,
    pub description: String,
    pub enabled: bool,
    pub migration_state: MigrationState,
    pub legacy_public_url: Option<String>,
    pub revision: i64,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UpstreamConfig {
    pub id: String,
    pub project_id: String,
    pub endpoint: String,
    pub auth_type: UpstreamAuthType,
    /// Opaque reference ID into `secrets` table; raw secret value is never serialized.
    pub secret_id: Option<String>,
    pub timeout_ms: u64,
    pub sse_keepalive_secs: u64,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RouteConfig {
    pub id: String,
    pub project_id: String,
    pub hostname: String,
    pub path: String,
    pub resource_uri: String,
    pub issuer_id: String,
    pub published: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectPolicy {
    pub project_id: String,
    pub revision: i64,
    pub tool_mode: ToolMode,
    pub allow_resources: bool,
    pub allow_prompts: bool,
    pub allowed_tools: Vec<String>,
    pub denied_tools: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IssuerConfig {
    pub id: String,
    pub issuer_uri: String,
    pub enabled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GrantSummary {
    pub id: String,
    pub client_id: String,
    pub client_name: Option<String>,
    pub route_id: String,
    pub project_id: String,
    pub resource_uri: String,
    pub scope: String,
    pub offline_access: bool,
    pub status: GrantStatus,
    pub created_at: DateTime<Utc>,
    pub last_used_at: Option<DateTime<Utc>>,
    pub revoked_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuditEvent {
    pub id: String,
    pub actor: String,
    pub action: String,
    pub target: String,
    pub diagnostic_code: Option<DiagnosticCode>,
    pub outcome: String,
    pub request_id: Option<String>,
    pub details: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

pub fn new_prefixed_id(prefix: &str) -> String {
    format!("{prefix}_{}", uuid::Uuid::now_v7().simple())
}
