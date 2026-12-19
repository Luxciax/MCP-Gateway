<script setup lang="ts">
import { computed } from "vue";
import {
  Activity,
  AlertTriangle,
  CheckCircle,
  Clipboard,
  Gauge,
  Inbox,
  KeyRound,
  Network,
  RefreshCw,
  Send,
  Server,
  ShieldAlert,
  Timer,
  Wrench,
  Zap,
} from "lucide-vue-next";
import { useGateway } from "@/composables/useGateway";
import type { ProjectDetailResponse } from "@/types/gateway";

const {
  activeTab,
  snapshot,
  offline,
  offlineMessage,
  loading,
  meta,
  showOwnerInitModal,
  showCreateProjectModal,
  refresh,
  copyText,
  openApproval,
  openProjectDetail,
  navigateToLogs,
} = useGateway();

const projects = computed(() => snapshot.value?.projects ?? []);
const pendingPlans = computed(() => snapshot.value?.pending_plans ?? []);
const recentEvents = computed(() => snapshot.value?.recent_events ?? []);
const tunnel = computed(() => snapshot.value?.status.tunnel);

function projectHealthStatus(p: ProjectDetailResponse): "online" | "error" | "offline" {
  if (!p.project.enabled) return "offline";
  if (p.health.protocol_ready) return "online";
  if (p.health.http_reachable) return "error";
  return "offline";
}

function projectStatusText(p: ProjectDetailResponse): string {
  const st = projectHealthStatus(p);
  if (st === "online") return "在线";
  if (st === "error") return "待检协议";
  return p.project.enabled ? "未探测" : "已停用";
}

function activeGrantsFor(projectId: string) {
  return (snapshot.value?.grants ?? []).filter(
    (g) => g.project_id === projectId && g.status === "active",
  ).length;
}

const devStartCommand =
  "cargo run --bin gatewayd -- --console --listen 127.0.0.1:18787 --data-dir data";
</script>

<template>
  <div>
    <!-- Page Header (AuthMCP dashboard.html) -->
    <div class="page-header">
      <div>
        <h1 class="page-title">
          <Gauge class="w-8 h-8 text-blue-600 dark:text-cyan-400" />
          状态总览
        </h1>
        <p class="text-gray-600 dark:text-slate-400 mt-1">
          MCP Gateway 多项目本地服务、共享隧道与网页授权实时概览
        </p>
      </div>
      <div class="flex gap-2">
        <button
          v-if="!offline && snapshot && !snapshot.status.owner_initialized"
          type="button"
          class="btn btn-warning"
          @click="showOwnerInitModal = true"
        >
          <KeyRound class="w-4 h-4" />
          初始化所有者口令
        </button>
        <button type="button" class="btn btn-primary" @click="refresh(false)">
          <RefreshCw class="w-4 h-4" :class="{ 'animate-spin': loading }" />
          刷新状态
        </button>
      </div>
    </div>

    <!-- Offline Alert -->
    <div v-if="offline" class="alert alert-error flex-col items-stretch gap-3">
      <div class="flex items-start gap-2.5">
        <AlertTriangle class="w-5 h-5 shrink-0 mt-0.5" />
        <div class="text-sm">
          <strong>未连接到本机后台服务（gatewayd）</strong>：目标管道
          <code class="code-chip mx-1">{{ meta.pipe_name }}</code>。{{ offlineMessage }}
        </div>
      </div>
      <div class="flex items-center gap-2">
        <code class="code-box flex-1">{{ devStartCommand }}</code>
        <button
          type="button"
          class="btn btn-secondary btn-sm shrink-0"
          @click="copyText(devStartCommand, '启动命令')"
        >
          <Clipboard class="w-3.5 h-3.5" />
          复制启动命令
        </button>
      </div>
    </div>

    <!-- Quick Actions Hero Banner (AuthMCP signature gradient bar) -->
    <div class="bg-gradient-to-r from-blue-600 to-cyan-600 rounded-xl shadow-lg p-6 mb-8">
      <h3 class="text-white text-lg font-semibold mb-4 flex items-center gap-2">
        <Zap class="w-5 h-5" />
        快捷操作
      </h3>
      <div class="grid grid-cols-1 md:grid-cols-3 gap-4">
        <button
          type="button"
          class="hero-action"
          :disabled="offline"
          @click="showCreateProjectModal = true"
        >
          <Server class="w-6 h-6 shrink-0" />
          <div>
            <div class="font-semibold">添加 MCP 服务</div>
            <div class="text-xs text-white/80">接入 DreamWiki / Coding Tools / MCPX</div>
          </div>
        </button>
        <button type="button" class="hero-action" @click="activeTab = 'tunnel'">
          <Network class="w-6 h-6 shrink-0" />
          <div>
            <div class="font-semibold">配置隧道与子域名</div>
            <div class="text-xs text-white/80">共享一条 Cloudflare 隧道</div>
          </div>
        </button>
        <button type="button" class="hero-action" @click="activeTab = 'ai-logs'">
          <Activity class="w-6 h-6 shrink-0" />
          <div>
            <div class="font-semibold">AI 控制面与日志</div>
            <div class="text-xs text-white/80">复制 gwctl mcp-admin 接入配置</div>
          </div>
        </button>
      </div>
    </div>

    <!-- 4 Left-Bordered Stat Cards (AuthMCP signature) -->
    <div class="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-6 mb-8">
      <!-- Gateway Endpoint -->
      <div class="stat-card border-blue-500">
        <div class="flex items-center justify-between gap-3">
          <div class="flex-1 min-w-0">
            <p class="text-sm font-medium text-gray-600 dark:text-slate-400">网关监听地址</p>
            <p class="text-xl font-bold text-gray-900 dark:text-slate-100 mt-2 mono truncate">
              {{ snapshot?.status.listen_addr || "未连接" }}
            </p>
            <p class="text-xs text-gray-500 dark:text-slate-400 mt-1">
              版本 v{{ snapshot?.status.version || meta.app_version }}
            </p>
          </div>
          <div class="p-3 bg-blue-100 dark:bg-blue-500/20 rounded-lg shrink-0">
            <Send class="w-6 h-6 text-blue-600 dark:text-blue-400" />
          </div>
        </div>
      </div>

      <!-- Active MCP Projects -->
      <div class="stat-card border-emerald-500">
        <div class="flex items-center justify-between gap-3">
          <div class="flex-1 min-w-0">
            <p class="text-sm font-medium text-gray-600 dark:text-slate-400">MCP 项目（发布 / 总数）</p>
            <p class="text-3xl font-bold text-gray-900 dark:text-slate-100 mt-2">
              <span class="text-emerald-600 dark:text-emerald-400">
                {{ snapshot?.status.published_route_count ?? 0 }}
              </span>
              <span class="text-xl text-gray-400"> / </span>
              <span class="text-gray-400">{{ snapshot?.status.project_count ?? 0 }}</span>
            </p>
            <p class="text-xs text-gray-500 dark:text-slate-400 mt-1">公网已发布 / 已登记</p>
          </div>
          <div class="p-3 bg-emerald-100 dark:bg-emerald-500/20 rounded-lg shrink-0">
            <Server class="w-6 h-6 text-emerald-600 dark:text-emerald-400" />
          </div>
        </div>
      </div>

      <!-- Shared Tunnel -->
      <div class="stat-card border-cyan-500">
        <div class="flex items-center justify-between gap-3">
          <div class="flex-1 min-w-0">
            <p class="text-sm font-medium text-gray-600 dark:text-slate-400">共享 Cloudflare 隧道</p>
            <p class="text-2xl font-bold text-gray-900 dark:text-slate-100 mt-2 truncate">
              <template v-if="tunnel?.reachable">
                在线 · {{ tunnel.ready_connections ?? 0 }} 通道
              </template>
              <template v-else>{{ offline ? "未连接" : "未就绪" }}</template>
            </p>
            <p class="text-xs text-gray-500 dark:text-slate-400 mt-1 truncate">
              {{ tunnel?.note || "只读监测 127.0.0.1:20241/ready" }}
            </p>
          </div>
          <div class="p-3 bg-cyan-100 dark:bg-cyan-500/20 rounded-lg shrink-0">
            <CheckCircle class="w-6 h-6 text-cyan-600 dark:text-cyan-400" />
          </div>
        </div>
      </div>

      <!-- Active OAuth Grants -->
      <div class="stat-card border-orange-500">
        <div class="flex items-center justify-between gap-3">
          <div class="flex-1 min-w-0">
            <p class="text-sm font-medium text-gray-600 dark:text-slate-400">活跃网页授权</p>
            <p class="text-3xl font-bold text-gray-900 dark:text-slate-100 mt-2">
              {{ snapshot?.status.active_grant_count ?? 0 }}
            </p>
            <p class="text-xs text-gray-500 dark:text-slate-400 mt-1">重启后持久保留</p>
          </div>
          <div class="p-3 bg-orange-100 dark:bg-orange-500/20 rounded-lg shrink-0">
            <Timer class="w-6 h-6 text-orange-600 dark:text-orange-400" />
          </div>
        </div>
      </div>
    </div>

    <!-- Pending L2 Warnings (AuthMCP Token Warnings style) -->
    <div v-if="pendingPlans.length > 0" class="mb-6">
      <div
        class="bg-gradient-to-r from-yellow-50 to-orange-50 dark:from-amber-950/40 dark:to-orange-950/30 border-l-4 border-yellow-400 rounded-lg shadow-sm p-5"
      >
        <div class="flex items-start gap-3">
          <ShieldAlert class="w-6 h-6 text-yellow-600 dark:text-amber-400 shrink-0 mt-0.5" />
          <div class="flex-1">
            <h3 class="text-lg font-bold text-yellow-900 dark:text-amber-200 mb-2">
              待确认的高风险变更（来自 AI 或命令行）
            </h3>
            <div class="space-y-2">
              <div
                v-for="plan in pendingPlans"
                :key="plan.plan_id"
                class="flex flex-wrap items-center justify-between gap-2 text-sm text-yellow-900 dark:text-amber-100 bg-white/70 dark:bg-slate-900/60 px-3.5 py-2 rounded-lg"
              >
                <div>
                  <strong class="mono">{{ plan.action }}</strong>
                  <span class="mx-2 text-xs opacity-75 mono">{{ plan.plan_id }}</span>
                </div>
                <button type="button" class="btn btn-warning btn-sm" @click="openApproval(plan)">
                  核对并批准
                </button>
              </div>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Main 2-Column Grid (AuthMCP dashboard.html) -->
    <div class="grid grid-cols-1 lg:grid-cols-2 gap-6">
      <!-- MCP Servers Health Card (Emerald Header) -->
      <div class="card">
        <div class="card-header header-emerald">
          <Server class="w-5 h-5" />
          <h2 class="text-lg font-semibold">MCP 服务三态健康</h2>
        </div>
        <div class="p-6">
          <div v-if="projects.length > 0" class="space-y-3">
            <div
              v-for="item in projects.slice(0, 6)"
              :key="item.project.id"
              class="p-4 bg-gray-50 dark:bg-slate-950/70 rounded-lg border-l-4 cursor-pointer hover:bg-gray-100/80 dark:hover:bg-slate-800/70 transition"
              :class="{
                'border-emerald-500': projectHealthStatus(item) === 'online',
                'border-red-500': projectHealthStatus(item) === 'error',
                'border-gray-400': projectHealthStatus(item) === 'offline',
              }"
              @click="openProjectDetail(item.project.id)"
            >
              <div class="flex items-center justify-between gap-2">
                <div class="flex items-center gap-3 min-w-0">
                  <Server
                    class="w-5 h-5 shrink-0"
                    :class="{
                      'text-emerald-600': projectHealthStatus(item) === 'online',
                      'text-red-600': projectHealthStatus(item) === 'error',
                      'text-gray-400': projectHealthStatus(item) === 'offline',
                    }"
                  />
                  <div class="min-w-0">
                    <div class="font-semibold text-gray-900 dark:text-slate-100 flex items-center gap-2">
                      <span class="truncate">{{ item.project.name }}</span>
                      <span v-if="item.has_legacy_entry" class="badge badge-warning">仍有旧入口</span>
                    </div>
                    <div class="text-xs text-gray-500 dark:text-slate-400 mono truncate">
                      {{ item.routes[0]?.resource_uri || item.upstream?.endpoint || "未配置" }}
                    </div>
                  </div>
                </div>
                <div class="flex items-center gap-1.5 shrink-0">
                  <span
                    class="badge"
                    :class="{
                      'badge-success': projectHealthStatus(item) === 'online',
                      'badge-danger': projectHealthStatus(item) === 'error',
                      'badge-neutral': projectHealthStatus(item) === 'offline',
                    }"
                  >
                    {{ projectStatusText(item) }}
                  </span>
                  <span class="badge badge-info">
                    {{ activeGrantsFor(item.project.id) }} 授权
                  </span>
                </div>
              </div>
            </div>
          </div>

          <div v-else class="text-center py-8 text-gray-500 dark:text-slate-400">
            <Inbox class="empty-icon" />
            <p>还没有配置任何 MCP 服务</p>
            <button
              type="button"
              class="text-blue-600 dark:text-cyan-400 hover:underline text-sm mt-2 cursor-pointer"
              :disabled="offline"
              @click="showCreateProjectModal = true"
            >
              添加你的第一个本地 MCP 服务
            </button>
          </div>
        </div>
      </div>

      <!-- Recent Audit / Diagnostics Card (Purple Header) -->
      <div class="card">
        <div class="card-header header-purple">
          <Wrench class="w-5 h-5" />
          <h2 class="text-lg font-semibold">最近审计与诊断事件</h2>
        </div>
        <div class="p-6">
          <div v-if="recentEvents.length > 0" class="space-y-3">
            <div
              v-for="(ev, idx) in recentEvents.slice(0, 6)"
              :key="ev.id"
              class="flex items-center gap-3 p-2.5 rounded-lg bg-gray-50 dark:bg-slate-950/70"
            >
              <div
                class="shrink-0 w-7 h-7 rounded-full bg-gradient-to-br from-purple-500 to-pink-500 flex items-center justify-center text-white font-bold text-xs"
              >
                {{ idx + 1 }}
              </div>
              <div class="flex-1 min-w-0">
                <div class="font-medium text-sm text-gray-900 dark:text-slate-100 mono truncate">
                  {{ ev.action }}
                </div>
                <div class="text-xs text-gray-500 dark:text-slate-400 mono truncate">
                  {{ ev.target }} · {{ new Date(ev.created_at).toLocaleTimeString("zh-CN", { hour12: false }) }}
                </div>
              </div>
              <span
                class="badge"
                :class="
                  ev.outcome === 'ok'
                    ? 'badge-success'
                    : ev.outcome === 'denied'
                      ? 'badge-warning'
                      : 'badge-danger'
                "
              >
                {{ ev.outcome }}
              </span>
            </div>
            <div class="text-center pt-1">
              <button
                type="button"
                class="text-blue-600 dark:text-cyan-400 hover:underline text-sm cursor-pointer"
                @click="navigateToLogs()"
              >
                查看全部日志
              </button>
            </div>
          </div>

          <div v-else class="text-center py-8 text-gray-500 dark:text-slate-400">
            <Wrench class="empty-icon" />
            <p>暂无调用与审计记录</p>
            <p class="text-xs mt-1">连接网关或通过 AI 工具操作后将在此实时显示</p>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
