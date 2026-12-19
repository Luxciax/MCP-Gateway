import { invoke } from "@tauri-apps/api/core";
import type {
  AuditEvent,
  ChangePlanResponse,
  DashboardSnapshot,
  DesktopMeta,
  DoctorCheckItem,
  GatewayStatusResponse,
  GrantSummary,
  IssuerConfig,
  PendingPlanSummary,
  ProbeProjectResponse,
  Project,
  ProjectDetailResponse,
  RouteConfig,
} from "@/types/gateway";

export class GatewayRpcError extends Error {
  code: string;
  planId?: string;
  isOffline: boolean;

  constructor(code: string, message: string, options?: { planId?: string; isOffline?: boolean }) {
    super(message);
    this.name = "GatewayRpcError";
    this.code = code;
    this.planId = options?.planId;
    this.isOffline = options?.isOffline ?? false;
  }
}

function isTauriRuntime(): boolean {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window;
}

interface RawRpcEnvelope {
  result?: unknown;
  error?: {
    code: string;
    message: string;
    retryable?: boolean;
    plan_id?: string | null;
  };
}

export async function gatewayRpc<T = unknown>(
  method: string,
  params: Record<string, unknown> = {},
): Promise<T> {
  if (!isTauriRuntime()) {
    throw new GatewayRpcError(
      "NO_TAURI_RUNTIME",
      "当前处于纯浏览器预览模式，请通过 Tauri 桌面端连接本机 gatewayd 命名管道。",
      { isOffline: true },
    );
  }
  try {
    const raw = await invoke<RawRpcEnvelope>("gateway_rpc", { method, params });
    if (raw.error) {
      throw new GatewayRpcError(raw.error.code, raw.error.message, {
        planId: raw.error.plan_id ?? undefined,
      });
    }
    return raw.result as T;
  } catch (err: unknown) {
    if (err instanceof GatewayRpcError) throw err;
    const msg = err instanceof Error ? err.message : String(err);
    const offline =
      msg.includes("os error 2") ||
      msg.includes("PIPE_UNAVAILABLE") ||
      msg.includes("找不到指定的文件") ||
      msg.includes("connect");
    throw new GatewayRpcError(offline ? "PIPE_UNAVAILABLE" : "IPC_ERROR", msg, {
      isOffline: offline,
    });
  }
}

export async function getDesktopMeta(): Promise<DesktopMeta> {
  if (!isTauriRuntime()) {
    return {
      app_version: "0.1.0",
      pipe_name: "\\\\.\\pipe\\mcp-gateway-v2",
      platform: "web-preview",
    };
  }
  return invoke<DesktopMeta>("get_desktop_meta");
}

export async function setPipeName(pipeName: string): Promise<DesktopMeta> {
  if (!isTauriRuntime()) {
    return { app_version: "0.1.0", pipe_name: pipeName, platform: "web-preview" };
  }
  return invoke<DesktopMeta>("set_pipe_name", { pipeName });
}

/**
 * Fetches full dashboard state. Prefers single-roundtrip `dashboard.snapshot` (Phase 1),
 * and gracefully falls back to composing Phase 0 RPCs if connected to an older daemon.
 */
export async function fetchDashboardSnapshot(): Promise<DashboardSnapshot> {
  try {
    const snap = await gatewayRpc<DashboardSnapshot>("dashboard.snapshot");
    if (snap && snap.status) {
      return {
        status: snap.status,
        projects: snap.projects ?? [],
        issuers: snap.issuers ?? [],
        grants: snap.grants ?? [],
        pending_plans: snap.pending_plans ?? [],
        recent_events: snap.recent_events ?? [],
      };
    }
  } catch (err) {
    if (err instanceof GatewayRpcError && err.code !== "METHOD_NOT_FOUND") {
      throw err;
    }
  }

  // Fallback composition for Phase 0 daemon
  const [status, projectList, issuers, grantsResp, logsResp] = await Promise.all([
    gatewayRpc<GatewayStatusResponse>("gateway.status"),
    gatewayRpc<Project[]>("project.list"),
    gatewayRpc<IssuerConfig[]>("issuer.list"),
    gatewayRpc<{ grants: GrantSummary[] }>("grant.list"),
    gatewayRpc<{ events: AuditEvent[] }>("logs.query", { limit: 60 }),
  ]);

  const projects = await Promise.all(
    projectList.map((p) => gatewayRpc<ProjectDetailResponse>("project.get", { project_ref: p.id })),
  );

  let pending_plans: PendingPlanSummary[] = [];
  try {
    const planResp = await gatewayRpc<{ plans?: PendingPlanSummary[] } | PendingPlanSummary[]>(
      "plan.list",
    );
    pending_plans = Array.isArray(planResp) ? planResp : (planResp.plans ?? []);
  } catch {
    pending_plans = [];
  }

  return {
    status,
    projects,
    issuers,
    grants: grantsResp.grants ?? [],
    pending_plans,
    recent_events: logsResp.events ?? [],
  };
}

export const gatewayApi = {
  initOwner: (username: string, password: string) =>
    gatewayRpc<{ initialized: boolean }>("owner.init", { username, password }),

  upsertIssuer: (issuer_uri: string) =>
    gatewayRpc<IssuerConfig>("issuer.upsert", { issuer_uri }),

  createProject: (payload: {
    slug: string;
    name: string;
    description?: string;
    upstream_endpoint: string;
    hostname?: string;
    issuer_id?: string;
    legacy_public_url?: string;
  }) => gatewayRpc<ProjectDetailResponse>("project.create", payload),

  upsertRoute: (payload: { project_ref: string; hostname: string; issuer_id: string }) =>
    gatewayRpc<RouteConfig>("route.upsert", payload),

  probeProject: (project_ref: string) =>
    gatewayRpc<ProbeProjectResponse>("project.probe", { project_ref }),

  planProjectChange: (payload: Record<string, unknown>) =>
    gatewayRpc<ChangePlanResponse>("project.plan", payload),

  planSetSecret: (project_ref: string, secret: string) =>
    gatewayRpc<ChangePlanResponse>("secret.set", { project_ref, secret }),

  planRevokeGrant: (grant_id: string) =>
    gatewayRpc<ChangePlanResponse>("grant.revoke", { grant_id }),

  approvePlan: (plan_id: string, password: string) =>
    gatewayRpc<{ project_id: string; approved: boolean; applied: boolean }>("plan.approve", {
      plan_id,
      password,
    }),

  applyPlan: (plan_id: string) =>
    gatewayRpc<{ project_id: string; approved: boolean; applied: boolean }>("project.apply", {
      plan_id,
    }),

  createBackup: () => gatewayRpc<{ path: string; size_bytes: number }>("backup.create"),

  exportRecoveryBundle: (owner_password: string, recovery_password: string) =>
    gatewayRpc<{ package: unknown }>("recovery.export", {
      password: owner_password,
      recovery_password,
    }),

  runDoctor: () => gatewayRpc<{ items: DoctorCheckItem[] }>("doctor"),

  queryLogs: (project_ref?: string, limit = 100) =>
    gatewayRpc<{ events: AuditEvent[] }>("logs.query", {
      ...(project_ref ? { project_ref } : {}),
      limit,
    }),
};
