<script setup lang="ts">
import { computed, ref } from "vue";
import {
  Activity,
  AlertTriangle,
  ArrowRightCircle,
  CheckCircle,
  Clipboard,
  Edit,
  HelpCircle,
  Info,
  KeyRound,
  Link,
  PauseCircle,
  PlayCircle,
  PlusCircle,
  Save,
  Server,
  Tag,
  Wrench,
  X,
  XCircle,
} from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";
import type { ProbeProjectResponse, ProjectDetailResponse, ToolMode } from "@/types/gateway";

const {
  snapshot,
  showCreateProjectModal,
  offline,
  notify,
  copyText,
  refresh,
  executeOrPromptPlan,
} = useGateway();

const projects = computed(() => snapshot.value?.projects ?? []);
const issuers = computed(() => snapshot.value?.issuers ?? []);

// Per-card probe & expandable tools state
const probingId = ref<string | null>(null);
const probeMap = ref<Record<string, ProbeProjectResponse>>({});
const openToolsMap = ref<Record<string, boolean>>({});

// AuthMCP-style Edit Modal (header-orange)
const editingProject = ref<ProjectDetailResponse | null>(null);
const editToolMode = ref<ToolMode>("deny_all");
const editAllowedTools = ref<string[]>([]);
const editAllowResources = ref(false);
const editAllowPrompts = ref(false);
const editRouteHostname = ref("");
const editRouteIssuerId = ref("");
const editBearerValue = ref("");
const savingEdit = ref(false);

function cardStatus(p: ProjectDetailResponse): "online" | "offline" | "error" | "unknown" {
  if (!p.project.enabled) return "offline";
  if (p.health.protocol_ready) return "online";
  if (p.health.http_reachable) return "error";
  return "unknown";
}

function cardTintClass(p: ProjectDetailResponse): string {
  const st = cardStatus(p);
  if (st === "online") {
    return "border-green-600 bg-gradient-to-br from-green-50 to-emerald-50 dark:from-emerald-950/35 dark:to-slate-900";
  }
  if (st === "offline") {
    return "border-red-600 bg-gradient-to-br from-red-50 to-orange-50 dark:from-red-950/35 dark:to-slate-900";
  }
  if (st === "error") {
    return "border-amber-600 bg-gradient-to-br from-amber-50 to-yellow-50 dark:from-amber-950/35 dark:to-slate-900";
  }
  return "border-gray-400 bg-gradient-to-br from-gray-50 to-slate-50 dark:from-slate-900 dark:to-slate-900";
}

function openEditModal(p: ProjectDetailResponse) {
  editingProject.value = p;
  editToolMode.value = p.policy.tool_mode;
  editAllowedTools.value = [...p.policy.allowed_tools];
  editAllowResources.value = p.policy.allow_resources;
  editAllowPrompts.value = p.policy.allow_prompts;
  editRouteHostname.value = p.routes[0]?.hostname ?? "";
  editRouteIssuerId.value = p.routes[0]?.issuer_id ?? issuers.value[0]?.id ?? "";
  editBearerValue.value = "";
}

function closeEditModal() {
  if (!savingEdit.value) editingProject.value = null;
}

const editDiscoveredTools = computed(() => {
  const p = editingProject.value;
  if (!p) return [];
  const probed = probeMap.value[p.project.id]?.discovered_tools ?? [];
  const seen = new Set(probed.map((t) => t.name));
  const merged = [...probed];
  for (const name of p.policy.allowed_tools) {
    if (!seen.has(name)) {
      merged.push({ name, description: "当前白名单已包含" });
    }
  }
  return merged;
});

function toggleTool(toolName: string) {
  if (editAllowedTools.value.includes(toolName)) {
    editAllowedTools.value = editAllowedTools.value.filter((t) => t !== toolName);
  } else {
    editAllowedTools.value = [...editAllowedTools.value, toolName];
  }
}

async function testServer(p: ProjectDetailResponse) {
  probingId.value = p.project.id;
  try {
    const res = await gatewayApi.probeProject(p.project.id);
    probeMap.value[p.project.id] = res;
    if (res.health.protocol_ready) {
      notify("success", `${p.project.name} 连接正常，发现 ${res.discovered_tools.length} 个工具`);
      openToolsMap.value[p.project.id] = true;
    } else {
      notify("error", `${p.project.name} 探测失败：${res.diagnostic ?? "无法完成 MCP 握手"}`);
    }
    await refresh(true);
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    probingId.value = null;
  }
}

async function togglePublish(p: ProjectDetailResponse) {
  const isPublished = p.routes.some((r) => r.published);
  if (!isPublished && p.routes.length === 0) {
    notify("error", "请先点击编辑按钮为该项目绑定子域名路由");
    openEditModal(p);
    return;
  }
  try {
    const plan = await gatewayApi.planProjectChange({
      project_ref: p.project.id,
      published: !isPublished,
    });
    await executeOrPromptPlan(plan, !isPublished ? "项目已公开发布" : "已暂停公网发布");
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  }
}

async function saveEditChanges() {
  const p = editingProject.value;
  if (!p) return;
  savingEdit.value = true;
  try {
    // 1. Update draft route if hostname & issuer provided and changed
    if (
      editRouteHostname.value.trim() &&
      editRouteIssuerId.value &&
      (editRouteHostname.value.trim().toLowerCase() !== (p.routes[0]?.hostname ?? "") ||
        editRouteIssuerId.value !== (p.routes[0]?.issuer_id ?? ""))
    ) {
      await gatewayApi.upsertRoute({
        project_ref: p.project.id,
        hostname: editRouteHostname.value.trim().toLowerCase(),
        issuer_id: editRouteIssuerId.value,
      });
    }

    // 2. Plan & apply policy change
    const plan = await gatewayApi.planProjectChange({
      project_ref: p.project.id,
      tool_mode: editToolMode.value,
      allowed_tools: editAllowedTools.value,
      allow_resources: editAllowResources.value,
      allow_prompts: editAllowPrompts.value,
    });
    editingProject.value = null;
    await executeOrPromptPlan(plan, "服务配置与工具策略已更新");
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    savingEdit.value = false;
  }
}

async function saveUpstreamBearer() {
  const p = editingProject.value;
  if (!p || !editBearerValue.value.trim()) {
    notify("error", "请输入上游 MCP 服务的静态 Bearer Token");
    return;
  }
  try {
    const plan = await gatewayApi.planSetSecret(p.project.id, editBearerValue.value.trim());
    editBearerValue.value = "";
    editingProject.value = null;
    await executeOrPromptPlan(plan, "上游凭据已加密保存");
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  }
}
</script>

<template>
  <div>
    <!-- Page Header (AuthMCP mcp_servers.html) -->
    <div class="page-header">
      <div>
        <h1 class="page-title">
          <Server class="w-8 h-8 text-blue-600 dark:text-cyan-400" />
          MCP 服务管理
        </h1>
        <p class="text-gray-600 dark:text-slate-400 mt-1">
          管理本机后端 MCP 连接、工具白名单与独立公网子域名入口
        </p>
      </div>
      <button
        type="button"
        class="btn btn-primary"
        :disabled="offline"
        @click="showCreateProjectModal = true"
      >
        <PlusCircle class="w-4 h-4" />
        添加服务
      </button>
    </div>

    <!-- Gateway Endpoints Info Box (AuthMCP signature info-box) -->
    <div class="info-box mb-6">
      <div class="flex items-start gap-3">
        <Info class="w-5 h-5 text-blue-600 dark:text-blue-400 mt-0.5 shrink-0" />
        <div class="flex-1 text-sm">
          <p class="font-semibold text-blue-900 dark:text-blue-200 mb-1">
            独立子域名隔离模式（默认关闭聚合入口 /mcp）：
          </p>
          <p class="text-blue-800 dark:text-blue-300">
            每个项目在下方拥有专属公网 MCP 地址（如 <code class="code-chip">https://coding.example.com/mcp</code>），全部共用同一条本机 Cloudflare 隧道，彼此授权令牌完全隔离。
          </p>
        </div>
      </div>
    </div>

    <!-- Empty State -->
    <div
      v-if="projects.length === 0"
      class="bg-blue-50 dark:bg-blue-950/30 border border-blue-200 dark:border-blue-500/30 rounded-lg p-8 text-center"
    >
      <Info class="w-8 h-8 text-blue-600 dark:text-cyan-400 mx-auto mb-2" />
      <p class="text-blue-900 dark:text-blue-200 font-medium">
        尚未添加任何 MCP 服务。点击右上角「添加服务」，或让 AI 通过 <code class="code-chip">gwctl mcp-admin</code> 自动创建。
      </p>
    </div>

    <!-- AuthMCP 2-Column Tinted Server Cards Grid -->
    <div v-else class="grid grid-cols-1 lg:grid-cols-2 gap-6">
      <div
        v-for="item in projects"
        :key="item.project.id"
        class="card border-l-4 hover:shadow-md transition-shadow"
        :class="cardTintClass(item)"
      >
        <div class="p-4">
          <div class="flex justify-between items-start gap-3">
            <!-- Left Content -->
            <div class="flex-1 min-w-0">
              <div class="flex items-center gap-2 mb-2 flex-wrap">
                <CheckCircle
                  v-if="cardStatus(item) === 'online'"
                  class="w-5 h-5 text-green-600 shrink-0"
                />
                <XCircle
                  v-else-if="cardStatus(item) === 'offline'"
                  class="w-5 h-5 text-red-600 shrink-0"
                />
                <AlertTriangle
                  v-else-if="cardStatus(item) === 'error'"
                  class="w-5 h-5 text-amber-600 shrink-0"
                />
                <HelpCircle v-else class="w-5 h-5 text-gray-500 shrink-0" />

                <h3 class="text-lg font-bold text-gray-900 dark:text-slate-100 truncate">
                  {{ item.project.name }}
                </h3>
                <span v-if="!item.project.enabled" class="badge badge-solid badge-neutral">
                  已停用
                </span>
              </div>

              <p
                v-if="item.project.description"
                class="text-gray-700 dark:text-slate-300 text-sm mb-2 line-clamp-2"
              >
                {{ item.project.description }}
              </p>

              <!-- Metadata rows -->
              <div class="space-y-1.5 text-sm">
                <p class="text-gray-700 dark:text-slate-300 flex items-center gap-1.5">
                  <Link class="w-3.5 h-3.5 text-gray-500 shrink-0" />
                  <code class="code-chip truncate">{{ item.upstream?.endpoint || "未配置上游" }}</code>
                </p>
                <p class="text-gray-700 dark:text-slate-300 flex items-center gap-1.5">
                  <Tag class="w-3.5 h-3.5 text-gray-500 shrink-0" />
                  <code class="code-chip">{{ item.project.slug }}</code>
                  <span class="text-xs text-gray-500 dark:text-slate-400">
                    策略：<strong>{{ item.policy.tool_mode }}</strong>
                  </span>
                </p>
              </div>

              <!-- AuthMCP Signature Blue-Cyan Gateway Endpoint Box -->
              <div
                class="mt-3 p-2.5 bg-gradient-to-r from-blue-100 to-cyan-100 dark:from-blue-950/60 dark:to-cyan-950/60 border-l-2 border-blue-600 rounded"
              >
                <p class="text-xs font-bold text-blue-900 dark:text-blue-200 mb-1 flex items-center gap-1">
                  <ArrowRightCircle class="w-3.5 h-3.5" />
                  公网 Gateway 入口（贴入 ChatGPT / Gemini）
                </p>
                <div v-if="item.routes.length > 0" class="flex items-center gap-1.5">
                  <code class="flex-1 text-xs text-blue-800 dark:text-cyan-200 font-mono font-semibold truncate">
                    {{ item.routes[0].resource_uri }}
                  </code>
                  <button
                    type="button"
                    class="btn-icon btn-icon-primary"
                    title="复制完整公网地址"
                    @click="copyText(item.routes[0].resource_uri, '公网 MCP 地址')"
                  >
                    <Clipboard class="w-3.5 h-3.5" />
                  </button>
                </div>
                <div v-else class="text-xs text-blue-800/80 dark:text-blue-300">
                  尚未绑定子域名，请点击右侧编辑按钮设置。
                </div>
              </div>

              <!-- Solid Badges Row -->
              <div class="flex items-center gap-2 mt-3 flex-wrap">
                <span
                  class="badge badge-solid"
                  :class="item.routes.some((r) => r.published) ? 'badge-success' : 'badge-neutral'"
                >
                  {{ item.routes.some((r) => r.published) ? "已公开发布" : "仅本地草稿" }}
                </span>
                <span class="badge badge-solid badge-info">
                  {{
                    probeMap[item.project.id]?.discovered_tools.length ??
                    item.policy.allowed_tools.length
                  }}
                  工具
                </span>
                <span
                  v-if="item.upstream?.auth_type === 'static_bearer'"
                  class="badge badge-solid badge-success"
                >
                  <KeyRound class="w-3 h-3" />
                  上游已加密认证
                </span>
                <span v-if="item.has_legacy_entry" class="badge badge-solid badge-warning">
                  <AlertTriangle class="w-3 h-3" />
                  仍有旧入口
                </span>
              </div>

              <!-- Legacy Direct Warning -->
              <div
                v-if="item.has_legacy_entry"
                class="mt-2 p-2 bg-amber-100 dark:bg-amber-950/60 border-l-2 border-amber-600 rounded"
              >
                <p class="text-xs text-amber-900 dark:text-amber-200 flex items-start gap-1.5 font-medium">
                  <AlertTriangle class="w-3.5 h-3.5 mt-0.5 shrink-0" />
                  <span class="truncate">旧直连入口：{{ item.project.legacy_public_url }}</span>
                </p>
              </div>

              <!-- Collapsible Tools Drawer (AuthMCP style) -->
              <div class="mt-3">
                <button
                  type="button"
                  class="btn btn-secondary btn-sm"
                  @click="openToolsMap[item.project.id] = !openToolsMap[item.project.id]"
                >
                  <Wrench class="w-3.5 h-3.5" />
                  {{ openToolsMap[item.project.id] ? "收起工具" : "查看工具" }}
                  ({{
                    probeMap[item.project.id]?.discovered_tools.length ??
                    item.policy.allowed_tools.length
                  }})
                </button>
                <div
                  v-if="openToolsMap[item.project.id]"
                  class="mt-2 p-2.5 bg-gray-100 dark:bg-slate-950 rounded border border-gray-300 dark:border-slate-700"
                >
                  <div
                    v-if="
                      (probeMap[item.project.id]?.discovered_tools.length ?? 0) === 0 &&
                      item.policy.allowed_tools.length === 0
                    "
                    class="text-xs text-gray-500"
                  >
                    暂无工具缓存，请点击右侧“测试连接”按钮自动探测。
                  </div>
                  <div v-else class="flex flex-wrap gap-1.5">
                    <span
                      v-for="toolName in (
                        probeMap[item.project.id]?.discovered_tools.map((t) => t.name) ??
                        item.policy.allowed_tools
                      )"
                      :key="toolName"
                      class="px-2 py-1 text-xs rounded border mono"
                      :class="
                        item.policy.tool_mode === 'allow_all' ||
                        item.policy.allowed_tools.includes(toolName)
                          ? 'bg-white dark:bg-slate-900 border-green-400 text-green-800 dark:text-green-300'
                          : 'bg-white dark:bg-slate-900 border-gray-300 dark:border-slate-700 text-gray-600 dark:text-slate-400'
                      "
                    >
                      {{ toolName }}
                    </span>
                  </div>
                </div>
              </div>
            </div>

            <!-- Right-Side Vertical Framed Action Buttons (AuthMCP mcp_servers.html signature) -->
            <div class="flex flex-col gap-1.5 shrink-0">
              <button
                type="button"
                class="btn-icon btn-framed btn-icon-primary"
                title="编辑路由、工具白名单与凭据"
                @click="openEditModal(item)"
              >
                <Edit class="w-4 h-4" />
              </button>
              <button
                type="button"
                class="btn-icon btn-framed btn-icon-info"
                title="检查连接并探测上游工具"
                :disabled="probingId === item.project.id"
                @click="testServer(item)"
              >
                <Activity class="w-4 h-4" :class="{ 'animate-pulse': probingId === item.project.id }" />
              </button>
              <button
                type="button"
                class="btn-icon btn-framed"
                :class="
                  item.routes.some((r) => r.published)
                    ? 'btn-icon-warning'
                    : 'btn-icon-primary'
                "
                :title="item.routes.some((r) => r.published) ? '暂停公网发布' : '发布到公网'"
                @click="togglePublish(item)"
              >
                <PauseCircle v-if="item.routes.some((r) => r.published)" class="w-4 h-4" />
                <PlayCircle v-else class="w-4 h-4" />
              </button>
            </div>
          </div>
        </div>
      </div>
    </div>

    <!-- Edit Server Modal (AuthMCP orange header modal) -->
    <Teleport to="body">
      <div
        v-if="editingProject"
        class="modal"
        role="dialog"
        aria-modal="true"
        @keydown.esc="closeEditModal"
      >
        <div class="modal-wrap">
          <div class="modal-backdrop" @click="closeEditModal" />
          <div class="modal-panel max-w-2xl">
            <div class="modal-header header-orange">
              <h3 class="modal-title">
                <Edit class="w-5 h-5" />
                编辑服务：{{ editingProject.project.name }}
              </h3>
              <button type="button" class="modal-close" aria-label="关闭" @click="closeEditModal">
                <X class="w-5 h-5" />
              </button>
            </div>

            <div class="modal-body">
              <!-- Route Binding -->
              <div class="space-y-2">
                <div class="text-sm font-semibold text-gray-800 dark:text-slate-100">
                  子域名路由绑定
                </div>
                <div class="grid grid-cols-1 sm:grid-cols-2 gap-3">
                  <div>
                    <label class="field-label">公网子域名</label>
                    <input
                      v-model="editRouteHostname"
                      type="text"
                      placeholder="coding.example.com"
                      class="field-input mono"
                    />
                  </div>
                  <div>
                    <label class="field-label">授权服务器 (Issuer)</label>
                    <select v-model="editRouteIssuerId" class="field-input">
                      <option value="">选择 Issuer</option>
                      <option v-for="iss in issuers" :key="iss.id" :value="iss.id">
                        {{ iss.issuer_uri }}
                      </option>
                    </select>
                  </div>
                </div>
              </div>

              <!-- Tool Policy -->
              <div class="space-y-3 pt-3 border-t border-gray-200 dark:border-slate-800">
                <div class="flex items-center justify-between">
                  <div class="text-sm font-semibold text-gray-800 dark:text-slate-100">
                    工具与协议能力策略
                  </div>
                  <button
                    type="button"
                    class="text-xs text-blue-600 dark:text-cyan-400 hover:underline cursor-pointer"
                    @click="testServer(editingProject)"
                  >
                    重新探测上游工具
                  </button>
                </div>

                <div class="grid grid-cols-3 gap-2">
                  <button
                    v-for="opt in [
                      { value: 'deny_all', label: '全部拒绝', sub: '默认最安全' },
                      { value: 'allow_list', label: '白名单放行', sub: '按需勾选工具' },
                      { value: 'allow_all', label: '放行全部', sub: '高风险 L2 审批' },
                    ]"
                    :key="opt.value"
                    type="button"
                    class="p-2.5 rounded-lg border text-left transition cursor-pointer"
                    :class="
                      editToolMode === opt.value
                        ? 'border-blue-600 bg-blue-50 dark:bg-blue-950/40'
                        : 'border-gray-200 dark:border-slate-700 hover:bg-gray-50 dark:hover:bg-slate-800'
                    "
                    @click="editToolMode = opt.value as ToolMode"
                  >
                    <div class="text-xs font-bold text-gray-900 dark:text-slate-100">{{ opt.label }}</div>
                    <div class="text-[11px] text-gray-500 dark:text-slate-400">{{ opt.sub }}</div>
                  </button>
                </div>

                <div v-if="editToolMode === 'allow_list'" class="space-y-2">
                  <div
                    v-if="editDiscoveredTools.length === 0"
                    class="field-notice"
                  >
                    尚未探测到工具，请点击右上角「重新探测上游工具」自动获取工具列表。
                  </div>
                  <div
                    v-else
                    class="max-h-44 overflow-y-auto rounded-lg border border-gray-200 dark:border-slate-800 divide-y divide-gray-100 dark:divide-slate-800"
                  >
                    <label
                      v-for="tool in editDiscoveredTools"
                      :key="tool.name"
                      class="flex items-start gap-2.5 px-3 py-2 text-xs hover:bg-gray-50 dark:hover:bg-slate-800/60 cursor-pointer"
                    >
                      <input
                        type="checkbox"
                        class="field-check mt-0.5"
                        :checked="editAllowedTools.includes(tool.name)"
                        @change="toggleTool(tool.name)"
                      />
                      <div class="min-w-0">
                        <div class="font-semibold mono text-gray-900 dark:text-slate-100">{{ tool.name }}</div>
                        <div v-if="tool.description" class="text-gray-500 dark:text-slate-400 truncate">
                          {{ tool.description }}
                        </div>
                      </div>
                    </label>
                  </div>
                </div>

                <div class="flex gap-5 text-xs">
                  <label class="inline-flex items-center gap-2 cursor-pointer">
                    <input v-model="editAllowResources" type="checkbox" class="field-check" />
                    <span>开放 MCP Resources</span>
                  </label>
                  <label class="inline-flex items-center gap-2 cursor-pointer">
                    <input v-model="editAllowPrompts" type="checkbox" class="field-check" />
                    <span>开放 MCP Prompts</span>
                  </label>
                </div>
              </div>

              <!-- Upstream Static Bearer Secret -->
              <div class="space-y-2 pt-3 border-t border-gray-200 dark:border-slate-800">
                <div class="text-sm font-semibold text-gray-800 dark:text-slate-100">
                  更新上游静态 Bearer 凭据（DPAPI 加密，永不回显）
                </div>
                <div class="flex gap-2">
                  <input
                    v-model="editBearerValue"
                    type="password"
                    placeholder="输入本地 MCP 服务的 Bearer Token"
                    class="field-input mono flex-1"
                  />
                  <button
                    type="button"
                    class="btn btn-secondary shrink-0"
                    @click="saveUpstreamBearer"
                  >
                    <KeyRound class="w-4 h-4" />
                    单独加密写入
                  </button>
                </div>
              </div>
            </div>

            <div class="modal-actions">
              <button type="button" class="btn btn-secondary flex-1" @click="closeEditModal">
                取消
              </button>
              <button
                type="button"
                class="btn btn-primary flex-1"
                :disabled="savingEdit"
                @click="saveEditChanges"
              >
                <Save class="w-4 h-4" />
                {{ savingEdit ? "保存中..." : "保存路由与策略" }}
              </button>
            </div>
          </div>
        </div>
      </div>
    </Teleport>
  </div>
</template>
