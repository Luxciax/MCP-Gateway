use chrono::{DateTime, Utc};
use gateway_core::{
    AuditEvent, GrantSummary, HealthDimensions, MigrationState, Project, ProjectPolicy, RiskLevel,
    RouteConfig, ServiceHealthState, ToolMode, UpstreamAuthType, UpstreamConfig,
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

pub const API_VERSION: u32 = 1;
pub const NAMED_PIPE_PATH: &str = r"\\.\pipe\mcp-gateway-v2";
pub const MAX_IPC_FRAME_BYTES: usize = 1024 * 1024; // 1 MiB

/// Unified structured CLI / Management API envelope.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiResponse<T> {
    pub api_version: u32,
    pub ok: bool,
    pub request_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<T>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

impl<T> ApiResponse<T> {
    pub fn ok(request_id: impl Into<String>, data: T) -> Self {
        Self {
            api_version: API_VERSION,
            ok: true,
            request_id: request_id.into(),
            data: Some(data),
            error: None,
        }
    }

    pub fn err(request_id: impl Into<String>, error: ApiError) -> Self {
        Self {
            api_version: API_VERSION,
            ok: false,
            request_id: request_id.into(),
            data: None,
            error: Some(error),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub plan_id: Option<String>,
}

/// JSON-RPC 2.0 frame exchanged over the local Named Pipe (prefixed by 4-byte LE length).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcRequest {
    pub jsonrpc: String,
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IpcResponse {
    pub jsonrpc: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<ApiError>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub before: Value,
    pub after: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ChangePlanResponse {
    pub plan_id: String,
    pub project_id: Option<String>,
    pub base_revision: Option<i64>,
    pub risk: RiskLevel,
    pub approval_required: bool,
    pub changes: Vec<FieldChange>,
    pub expires_in_secs: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GatewayStatusResponse {
    pub version: String,
    pub service_state: ServiceHealthState,
    pub owner_initialized: bool,
    pub listen_addr: String,
    pub project_count: usize,
    pub published_route_count: usize,
    pub active_grant_count: usize,
    pub tunnel: TunnelStatusSummary,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TunnelStatusSummary {
    pub observed_service: String,
    pub ready_url: String,
    pub reachable: bool,
    pub ready_connections: Option<u32>,
    pub note: Option<String>,
    #[serde(default)]
    pub service_state: Option<String>,
    #[serde(default)]
    pub status: Option<String>,
    #[serde(default)]
    pub observed_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PendingPlanSummary {
    pub plan_id: String,
    pub project_id: Option<String>,
    pub action: String,
    pub risk_level: RiskLevel,
    pub approval_required: bool,
    pub approved_at: Option<DateTime<Utc>>,
    pub diff_json: Vec<FieldChange>,
    pub created_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DashboardSnapshotResponse {
    pub status: GatewayStatusResponse,
    pub projects: Vec<ProjectDetailResponse>,
    pub issuers: Vec<gateway_core::IssuerConfig>,
    pub grants: Vec<GrantSummary>,
    pub pending_plans: Vec<PendingPlanSummary>,
    pub recent_events: Vec<AuditEvent>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackupCreateResponse {
    pub path: String,
    pub size_bytes: u64,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct RecoveryExportResponse {
    pub package: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorItem {
    pub code: String,
    pub level: String,
    pub message: String,
    pub project_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorResponse {
    pub items: Vec<DoctorItem>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectDetailResponse {
    pub project: Project,
    pub upstream: Option<UpstreamConfig>,
    pub routes: Vec<RouteConfig>,
    pub policy: ProjectPolicy,
    pub health: HealthDimensions,
    pub has_legacy_entry: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateProjectRequest {
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub description: String,
    pub upstream_endpoint: String,
    #[serde(default = "default_auth_none")]
    pub auth_type: UpstreamAuthType,
    pub hostname: Option<String>,
    pub path: Option<String>,
    pub issuer_id: Option<String>,
    pub legacy_public_url: Option<String>,
}

fn default_auth_none() -> UpstreamAuthType {
    UpstreamAuthType::None
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlanProjectChangeRequest {
    pub project_ref: String,
    pub name: Option<String>,
    pub description: Option<String>,
    pub enabled: Option<bool>,
    pub published: Option<bool>,
    pub migration_state: Option<MigrationState>,
    pub legacy_public_url: Option<Option<String>>,
    pub upstream_endpoint: Option<String>,
    pub tool_mode: Option<ToolMode>,
    pub allowed_tools: Option<Vec<String>>,
    pub allow_resources: Option<bool>,
    pub allow_prompts: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyPlanRequest {
    pub plan_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeProjectRequest {
    pub project_ref: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeToolInfo {
    pub name: String,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProbeProjectResponse {
    pub project_id: String,
    pub health: HealthDimensions,
    pub protocol_version: Option<String>,
    pub server_name: Option<String>,
    pub discovered_tools: Vec<ProbeToolInfo>,
    pub diagnostic: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListGrantsRequest {
    pub project_ref: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ListGrantsResponse {
    pub grants: Vec<GrantSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RevokeGrantRequest {
    pub grant_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryLogsRequest {
    pub project_ref: Option<String>,
    pub limit: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryLogsResponse {
    pub events: Vec<AuditEvent>,
}

/// Metadata for local Admin MCP (`gwctl mcp-admin`) tool discovery.
#[derive(Debug, Clone, Copy, Serialize)]
pub struct AdminMcpToolSpec {
    pub name: &'static str,
    pub ipc_method: &'static str,
    pub default_risk: RiskLevel,
    pub summary: &'static str,
}

pub const ADMIN_MCP_TOOLS: &[AdminMcpToolSpec] = &[
    AdminMcpToolSpec {
        name: "dashboard_snapshot",
        ipc_method: "dashboard.snapshot",
        default_risk: RiskLevel::L0,
        summary: "读取网关、项目、授权、计划和近期审计。Get a dashboard snapshot.",
    },
    AdminMcpToolSpec {
        name: "plan_list",
        ipc_method: "plan.list",
        default_risk: RiskLevel::L0,
        summary: "列出有效且未执行的计划及差异。List unexpired, unapplied plans and diffs.",
    },
    AdminMcpToolSpec {
        name: "doctor",
        ipc_method: "doctor",
        default_risk: RiskLevel::L0,
        summary: "检查存储、隧道、路由和旧入口。Diagnose storage, tunnel, routes and legacy entries.",
    },
    AdminMcpToolSpec {
        name: "gateway_status",
        ipc_method: "gateway.status",
        default_risk: RiskLevel::L0,
        summary: "查询网关与隧道状态。Query gateway health, counts, and read-only Cloudflare tunnel status.",
    },
    AdminMcpToolSpec {
        name: "project_list",
        ipc_method: "project.list",
        default_risk: RiskLevel::L0,
        summary: "列出项目摘要。List project metadata.",
    },
    AdminMcpToolSpec {
        name: "project_get",
        ipc_method: "project.get",
        default_risk: RiskLevel::L0,
        summary: "按 ID 或 slug 读取项目详情。Get redacted details, route, policy, and health for one project.",
    },
    AdminMcpToolSpec {
        name: "project_create",
        ipc_method: "project.create",
        default_risk: RiskLevel::L1,
        summary: "新建未发布草稿。Create a new unpublished draft MCP project.",
    },
    AdminMcpToolSpec {
        name: "project_plan",
        ipc_method: "project.plan",
        default_risk: RiskLevel::L1,
        summary: "生成变更计划，不执行或批准。Generate a diff and risk assessment plan for a project configuration change.",
    },
    AdminMcpToolSpec {
        name: "project_apply",
        ipc_method: "project.apply",
        default_risk: RiskLevel::L1,
        summary: "Apply a previously planned change; L2 plans require trusted confirmation.",
    },
    AdminMcpToolSpec {
        name: "project_probe",
        ipc_method: "project.probe",
        default_risk: RiskLevel::L1,
        summary: "探测上游协议与工具列表。Run a read-only connectivity and tool discovery probe against an upstream MCP.",
    },
    AdminMcpToolSpec {
        name: "route_list",
        ipc_method: "route.list",
        default_risk: RiskLevel::L0,
        summary: "列出路由和发布状态。List configured public hostname/path routes and publish status.",
    },
    AdminMcpToolSpec {
        name: "grant_list",
        ipc_method: "grant.list",
        default_risk: RiskLevel::L0,
        summary: "列出 OAuth 授权。List OAuth grants for ChatGPT/Gemini and other authorized clients.",
    },
    AdminMcpToolSpec {
        name: "grant_revoke",
        ipc_method: "grant.revoke",
        default_risk: RiskLevel::L2,
        summary: "Plan or execute revocation of an OAuth grant and its active tokens/sessions.",
    },
    AdminMcpToolSpec {
        name: "health_get",
        ipc_method: "health.get",
        default_risk: RiskLevel::L0,
        summary: "查看网关、项目与隧道健康度。Get multi-dimensional health metrics for gateway, projects, and tunnel.",
    },
    AdminMcpToolSpec {
        name: "logs_query",
        ipc_method: "logs.query",
        default_risk: RiskLevel::L0,
        summary: "查询脱敏审计事件。Query redacted diagnostic and audit events.",
    },
];

#[cfg(windows)]
pub mod pipe;
