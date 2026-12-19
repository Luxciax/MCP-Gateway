import { ref, computed } from "vue";
import {
  fetchDashboardSnapshot,
  gatewayApi,
  GatewayRpcError,
  getDesktopMeta,
  setPipeName as invokeSetPipeName,
} from "@/api/gateway";
import type {
  ChangePlanResponse,
  DashboardSnapshot,
  DesktopMeta,
  NavTab,
  PendingPlanSummary,
} from "@/types/gateway";

export interface ToastItem {
  id: number;
  kind: "success" | "error" | "info";
  message: string;
}

const activeTab = ref<NavTab>("dashboard");
const selectedProjectId = ref<string | null>(null);
const logFilterProject = ref<string>("");

const snapshot = ref<DashboardSnapshot | null>(null);
const meta = ref<DesktopMeta>({
  app_version: "0.1.0",
  pipe_name: "\\\\.\\pipe\\mcp-gateway-v2",
  platform: "windows",
});

const loading = ref(false);
const offline = ref(false);
const offlineMessage = ref<string | null>(null);
const lastUpdated = ref<string | null>(null);

const darkMode = ref(false);
const toasts = ref<ToastItem[]>([]);
let toastSeq = 0;

// Modals
const showOwnerInitModal = ref(false);
const showCreateProjectModal = ref(false);
const approvalPlan = ref<ChangePlanResponse | PendingPlanSummary | null>(null);

let pollTimer: number | null = null;

function applyTheme(dark: boolean) {
  darkMode.value = dark;
  if (typeof document !== "undefined") {
    document.documentElement.classList.toggle("dark", dark);
  }
  try {
    localStorage.setItem("mcp-gateway-theme", dark ? "dark" : "light");
  } catch {
    // ignore storage errors
  }
}

export function initTheme() {
  try {
    const saved = localStorage.getItem("mcp-gateway-theme");
    if (saved === "dark" || saved === "light") {
      applyTheme(saved === "dark");
      return;
    }
  } catch {
    // ignore
  }
  const prefersDark =
    typeof window !== "undefined" &&
    window.matchMedia?.("(prefers-color-scheme: dark)").matches;
  applyTheme(Boolean(prefersDark));
}

export function toggleTheme() {
  applyTheme(!darkMode.value);
}

export function notify(kind: ToastItem["kind"], message: string) {
  const id = ++toastSeq;
  toasts.value.push({ id, kind, message });
  window.setTimeout(() => {
    toasts.value = toasts.value.filter((t) => t.id !== id);
  }, 4200);
}

export async function copyText(text: string, label = "内容") {
  try {
    await navigator.clipboard.writeText(text);
    notify("success", `已复制${label}到剪贴板`);
  } catch {
    notify("error", "复制失败，请手动选中复制");
  }
}

export async function refresh(silent = false) {
  if (!silent) loading.value = true;
  try {
    const data = await fetchDashboardSnapshot();
    snapshot.value = data;
    offline.value = false;
    offlineMessage.value = null;
    lastUpdated.value = new Date().toLocaleTimeString("zh-CN", { hour12: false });
  } catch (err) {
    if (err instanceof GatewayRpcError && err.isOffline) {
      offline.value = true;
      offlineMessage.value = err.message;
    } else if (!silent) {
      notify("error", err instanceof Error ? err.message : String(err));
    }
  } finally {
    if (!silent) loading.value = false;
  }
}

export async function bootstrapDesktop() {
  initTheme();
  try {
    meta.value = await getDesktopMeta();
  } catch {
    // keep default
  }
  await refresh(false);
  if (pollTimer === null) {
    pollTimer = window.setInterval(() => {
      void refresh(true);
    }, 8000);
  }
}

export function stopPolling() {
  if (pollTimer !== null) {
    window.clearInterval(pollTimer);
    pollTimer = null;
  }
}

export async function updatePipeName(pipeName: string) {
  meta.value = await invokeSetPipeName(pipeName);
  notify("info", `已切换管道地址为 ${meta.value.pipe_name}`);
  await refresh(false);
}

export function openApproval(plan: ChangePlanResponse | PendingPlanSummary) {
  approvalPlan.value = plan;
}

export function navigateToLogs(projectId?: string) {
  logFilterProject.value = projectId ?? "";
  activeTab.value = "ai-logs";
}

export function openProjectDetail(projectId: string) {
  selectedProjectId.value = projectId;
  activeTab.value = "projects";
}

export async function executeOrPromptPlan(plan: ChangePlanResponse, successLabel: string) {
  if (plan.approval_required) {
    openApproval(plan);
    return;
  }
  await gatewayApi.applyPlan(plan.plan_id);
  notify("success", successLabel);
  await refresh(true);
}

export function useGateway() {
  const pendingCount = computed(() => snapshot.value?.pending_plans.length ?? 0);
  const ownerInitialized = computed(() => snapshot.value?.status.owner_initialized ?? true);

  return {
    activeTab,
    selectedProjectId,
    logFilterProject,
    snapshot,
    meta,
    loading,
    offline,
    offlineMessage,
    lastUpdated,
    darkMode,
    toasts,
    showOwnerInitModal,
    showCreateProjectModal,
    approvalPlan,
    pendingCount,
    ownerInitialized,
    refresh,
    toggleTheme,
    notify,
    copyText,
    openApproval,
    navigateToLogs,
    openProjectDetail,
    executeOrPromptPlan,
    updatePipeName,
  };
}
