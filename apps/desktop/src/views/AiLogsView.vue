<script setup lang="ts">
import { computed, ref } from "vue";
import { Bot, Clipboard, RefreshCw, TerminalSquare } from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";
import type { AuditEvent } from "@/types/gateway";

const { snapshot, logFilterProject, notify, copyText } = useGateway();

const outcomeFilter = ref<"all" | "ok" | "denied" | "error">("all");
const customEvents = ref<AuditEvent[] | null>(null);
const loadingLogs = ref(false);

const projects = computed(() => snapshot.value?.projects ?? []);

const events = computed(() => {
  const source = customEvents.value ?? snapshot.value?.recent_events ?? [];
  return source.filter((e) => {
    if (logFilterProject.value && e.target !== logFilterProject.value) return false;
    if (outcomeFilter.value !== "all" && e.outcome !== outcomeFilter.value) return false;
    return true;
  });
});

async function reloadLogs() {
  loadingLogs.value = true;
  try {
    const res = await gatewayApi.queryLogs(logFilterProject.value || undefined, 120);
    customEvents.value = res.events ?? [];
    notify("info", `已加载 ${customEvents.value.length} 条脱敏事件`);
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    loadingLogs.value = false;
  }
}

const aiMcpSnippet = JSON.stringify(
  {
    mcpServers: {
      "mcp-gateway-admin": {
        command: "C:\\Program Files\\MCP Gateway\\gwctl.exe",
        args: ["mcp-admin"],
      },
    },
  },
  null,
  2,
);

const cliCheatsheet = `# 查看状态与一键自检
gwctl status --json
gwctl doctor --json

# 让 AI 或命令行直接添加项目并探测工具
gwctl project create wiki "DreamWiki" http://127.0.0.1:8080/mcp --json
gwctl project probe wiki --json

# 生成发布或白名单变更计划（高危操作需主人在面板确认）
gwctl project plan wiki --changes '{"published":true,"tool_mode":"allow_list","allowed_tools":["search"]}' --json
gwctl plan list --json`;
</script>

<template>
  <div class="space-y-6">
    <div class="page-header !mb-6">
      <div>
        <h1 class="page-title">
          <TerminalSquare class="w-8 h-8 text-blue-600 dark:text-cyan-400" />
          AI 接入与审计日志
        </h1>
        <p class="text-gray-600 dark:text-slate-400 mt-1">
          将本机管理型 MCP（gwctl mcp-admin）接入 AI 助手直接配置网关，并查看脱敏操作日志
        </p>
      </div>
    </div>

    <!-- AI Integration 2-Column Cards -->
    <div class="grid grid-cols-1 lg:grid-cols-2 gap-6">
      <div class="card">
        <div class="card-header header-indigo">
          <Bot class="w-5 h-5" />
          <h2 class="text-lg font-semibold">AI 直接管理配置（stdio MCP）</h2>
          <button
            type="button"
            class="ml-auto bg-white/15 hover:bg-white/25 text-white text-xs px-2.5 py-1 rounded-lg inline-flex items-center gap-1 cursor-pointer"
            @click="copyText(aiMcpSnippet, 'AI 管理 MCP 配置')"
          >
            <Clipboard class="w-3.5 h-3.5" />
            复制 JSON
          </button>
        </div>
        <div class="p-6 space-y-3">
          <p class="text-sm text-gray-600 dark:text-slate-300">
            AI 可直接查状态（L0）、建草稿/测连接/提变更计划（L1）；公开发布、改密钥、撤权等高危变更会出现在总览页等待你点确认。
          </p>
          <pre class="code-box whitespace-pre overflow-x-auto">{{ aiMcpSnippet }}</pre>
        </div>
      </div>

      <div class="card">
        <div class="card-header header-emerald">
          <TerminalSquare class="w-5 h-5" />
          <h2 class="text-lg font-semibold">gwctl 命令行速查（--json）</h2>
          <button
            type="button"
            class="ml-auto bg-white/15 hover:bg-white/25 text-white text-xs px-2.5 py-1 rounded-lg inline-flex items-center gap-1 cursor-pointer"
            @click="copyText(cliCheatsheet, 'gwctl 命令示例')"
          >
            <Clipboard class="w-3.5 h-3.5" />
            复制命令
          </button>
        </div>
        <div class="p-6">
          <pre class="code-box whitespace-pre overflow-x-auto">{{ cliCheatsheet }}</pre>
        </div>
      </div>
    </div>

    <!-- Audit Logs Table -->
    <div class="card">
      <div class="card-header header-purple flex-wrap gap-3">
        <TerminalSquare class="w-5 h-5" />
        <h2 class="text-lg font-semibold">脱敏审计与故障日志</h2>
        <div class="ml-auto flex flex-wrap items-center gap-2">
          <select
            v-model="logFilterProject"
            class="px-2.5 py-1 text-xs rounded-lg bg-white/95 text-gray-800 border-0"
          >
            <option value="">全部目标</option>
            <option v-for="p in projects" :key="p.project.id" :value="p.project.id">
              {{ p.project.name }} ({{ p.project.slug }})
            </option>
          </select>
          <select
            v-model="outcomeFilter"
            class="px-2.5 py-1 text-xs rounded-lg bg-white/95 text-gray-800 border-0"
          >
            <option value="all">全部结果</option>
            <option value="ok">成功 (ok)</option>
            <option value="denied">已拒绝 (denied)</option>
            <option value="error">错误 (error)</option>
          </select>
          <button
            type="button"
            class="bg-white/15 hover:bg-white/25 text-white text-xs px-2.5 py-1 rounded-lg inline-flex items-center gap-1 cursor-pointer"
            :disabled="loadingLogs"
            @click="reloadLogs"
          >
            <RefreshCw class="w-3.5 h-3.5" :class="{ 'animate-spin': loadingLogs }" />
            刷新
          </button>
        </div>
      </div>
      <div class="overflow-x-auto">
        <table class="data-table">
          <thead>
            <tr>
              <th>时间</th>
              <th>动作</th>
              <th>目标</th>
              <th>诊断码</th>
              <th>结果</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-gray-200 dark:divide-slate-800">
            <tr v-if="events.length === 0">
              <td colspan="5" class="table-empty">当前筛选条件下暂无日志记录。</td>
            </tr>
            <tr v-for="ev in events" :key="ev.id">
              <td class="mono text-xs whitespace-nowrap">
                {{ new Date(ev.created_at).toLocaleString("zh-CN", { hour12: false }) }}
              </td>
              <td class="font-semibold mono text-gray-900 dark:text-slate-100">{{ ev.action }}</td>
              <td class="mono">{{ ev.target }}</td>
              <td class="mono text-xs">{{ ev.diagnostic_code || "—" }}</td>
              <td>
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
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
