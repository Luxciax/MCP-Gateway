export type ServiceHealthState = "initializing" | "healthy" | "degraded" | "unavailable";
export type RiskLevel = "l0" | "l1" | "l2";
export type MigrationState = "legacy" | "parallel" | "gateway_only" | "rollback";
export type UpstreamAuthType = "none" | "static_bearer";
export type ToolMode = "deny_all" | "allow_list" | "allow_all";
export type GrantStatus = "active" | "revoked";

export interface HealthDimensions {
  process_alive: boolean;
  http_reachable: boolean;
  protocol_ready: boolean;
  auth_ready: boolean;
  public_reachable: boolean | null;
}

export interface TunnelStatusSummary {
  observed_service: string;
  service_state?: string | null;
  status?: string | null;
  observed_at?: string | null;
  ready_url: string;
  reachable: boolean;
  ready_connections: number | null;
  note: string | null;
}

export interface GatewayStatusResponse {
  version: string;
  service_state: ServiceHealthState;
  owner_initialized: boolean;
  listen_addr: string;
  project_count: number;
  published_route_count: number;
  active_grant_count: number;
  tunnel: TunnelStatusSummary;
  updated_at: string;
}

export interface Project {
  id: string;
  slug: string;
  name: string;
  description: string;
  enabled: boolean;
  migration_state: MigrationState;
  legacy_public_url: string | null;
  revision: number;
  created_at: string;
  updated_at: string;
}

export interface UpstreamConfig {
  id: string;
  project_id: string;
  endpoint: string;
  auth_type: UpstreamAuthType;
  secret_id: string | null;
  timeout_ms: number;
  sse_keepalive_secs: number;
  enabled: boolean;
}

export interface RouteConfig {
  id: string;
  project_id: string;
  hostname: string;
  path: string;
  resource_uri: string;
  issuer_id: string;
  published: boolean;
}

export interface ProjectPolicy {
  project_id: string;
  revision: number;
  tool_mode: ToolMode;
  allow_resources: boolean;
  allow_prompts: boolean;
  allowed_tools: string[];
  denied_tools: string[];
}

export interface ProjectDetailResponse {
  project: Project;
  upstream: UpstreamConfig | null;
  routes: RouteConfig[];
  policy: ProjectPolicy;
  health: HealthDimensions;
  has_legacy_entry: boolean;
}

export interface IssuerConfig {
  id: string;
  issuer_uri: string;
  enabled: boolean;
}

export interface GrantSummary {
  id: string;
  client_id: string;
  client_name: string | null;
  route_id: string;
  project_id: string;
  resource_uri: string;
  scope: string;
  offline_access: boolean;
  status: GrantStatus;
  created_at: string;
  last_used_at: string | null;
  revoked_at: string | null;
}

export interface AuditEvent {
  id: string;
  actor: string;
  action: string;
  target: string;
  diagnostic_code: string | null;
  outcome: "ok" | "denied" | "error" | string;
  request_id: string | null;
  details: Record<string, unknown>;
  created_at: string;
}

export interface FieldChange {
  field: string;
  before: unknown;
  after: unknown;
}

export interface ChangePlanResponse {
  plan_id: string;
  project_id: string | null;
  base_revision: number | null;
  risk: RiskLevel;
  approval_required: boolean;
  changes: FieldChange[];
  expires_in_secs: number;
}

export interface PendingPlanSummary {
  plan_id: string;
  project_id: string | null;
  action: string;
  risk_level: RiskLevel;
  approval_required: boolean;
  approved_at: string | null;
  diff_json: FieldChange[];
  created_at: string;
  expires_at: string;
}

export interface ProbeToolInfo {
  name: string;
  description: string | null;
}

export interface ProbeProjectResponse {
  project_id: string;
  health: HealthDimensions;
  protocol_version: string | null;
  server_name: string | null;
  discovered_tools: ProbeToolInfo[];
  diagnostic: string | null;
}

export interface DashboardSnapshot {
  status: GatewayStatusResponse;
  projects: ProjectDetailResponse[];
  issuers: IssuerConfig[];
  grants: GrantSummary[];
  pending_plans: PendingPlanSummary[];
  recent_events: AuditEvent[];
}

export interface DoctorCheckItem {
  code: string;
  level: "ok" | "warning" | string;
  message: string;
  project_id: string | null;
}

export interface DesktopMeta {
  app_version: string;
  pipe_name: string;
  platform: string;
}

export type NavTab = "dashboard" | "projects" | "tunnel" | "grants" | "ai-logs" | "settings";
