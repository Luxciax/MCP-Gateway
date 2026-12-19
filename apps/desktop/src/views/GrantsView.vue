<script setup lang="ts">
import { computed, ref } from "vue";
import { Ban, KeyRound } from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";
import type { GrantSummary } from "@/types/gateway";

const { snapshot, notify, executeOrPromptPlan } = useGateway();

const filterStatus = ref<"all" | "active" | "revoked">("all");
const revokingId = ref<string | null>(null);

const grants = computed(() => {
  const list = snapshot.value?.grants ?? [];
  if (filterStatus.value === "all") return list;
  return list.filter((g) => g.status === filterStatus.value);
});

function formatTime(iso: string | null) {
  if (!iso) return "—";
  try {
    return new Date(iso).toLocaleString("zh-CN", { hour12: false });
  } catch {
    return iso;
  }
}

async function revokeGrant(grant: GrantSummary) {
  revokingId.value = grant.id;
  try {
    const plan = await gatewayApi.planRevokeGrant(grant.id);
    await executeOrPromptPlan(plan, "已撤销授权并立即终止关联会话");
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    revokingId.value = null;
  }
}
</script>

<template>
  <div>
    <div class="page-header">
      <div>
        <h1 class="page-title">
          <KeyRound class="w-8 h-8 text-blue-600 dark:text-cyan-400" />
          OAuth 网页授权
        </h1>
        <p class="text-gray-600 dark:text-slate-400 mt-1">
          管理已连接的 ChatGPT / Gemini 授权记录，撤销后令牌与活跃会话即时失效
        </p>
      </div>
      <div class="flex gap-1 bg-gray-200/80 dark:bg-slate-800 p-1 rounded-lg">
        <button
          v-for="tab in [
            { id: 'all', label: '全部' },
            { id: 'active', label: '生效中' },
            { id: 'revoked', label: '已撤销' },
          ]"
          :key="tab.id"
          type="button"
          class="px-3 py-1.5 text-xs font-medium rounded-md transition cursor-pointer"
          :class="
            filterStatus === tab.id
              ? 'bg-white dark:bg-slate-900 text-gray-900 dark:text-slate-100 shadow-xs'
              : 'text-gray-600 dark:text-slate-400 hover:text-gray-900'
          "
          @click="filterStatus = tab.id as 'all' | 'active' | 'revoked'"
        >
          {{ tab.label }}
        </button>
      </div>
    </div>

    <div class="card">
      <div class="card-header">
        <KeyRound class="w-5 h-5" />
        <h2 class="text-lg font-semibold">客户端授权清单（{{ grants.length }}）</h2>
      </div>
      <div class="overflow-x-auto">
        <table class="data-table">
          <thead>
            <tr>
              <th>客户端</th>
              <th>授权目标资源</th>
              <th>范围与刷新</th>
              <th>最近使用</th>
              <th>状态</th>
              <th class="text-right">操作</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-gray-200 dark:divide-slate-800">
            <tr v-if="grants.length === 0">
              <td colspan="6" class="table-empty">
                <KeyRound class="empty-icon" />
                <p>暂无网页端 OAuth 授权记录</p>
              </td>
            </tr>
            <tr v-for="g in grants" :key="g.id">
              <td>
                <div class="font-semibold text-gray-900 dark:text-slate-100">
                  {{ g.client_name || "动态注册客户端" }}
                </div>
                <div class="text-xs mono text-gray-400 truncate max-w-44" :title="g.client_id">
                  {{ g.client_id }}
                </div>
              </td>
              <td>
                <div class="mono text-blue-700 dark:text-cyan-300">{{ g.resource_uri }}</div>
                <div class="text-xs mono text-gray-400">{{ g.project_id }}</div>
              </td>
              <td>
                <code class="code-chip">{{ g.scope }}</code>
                <div class="text-xs text-gray-500 mt-1">
                  {{ g.offline_access ? "允许自动刷新" : "仅短期访问" }}
                </div>
              </td>
              <td>
                <div>{{ formatTime(g.last_used_at) }}</div>
                <div class="text-xs text-gray-400">创建于 {{ formatTime(g.created_at) }}</div>
              </td>
              <td>
                <span class="badge badge-solid" :class="g.status === 'active' ? 'badge-success' : 'badge-danger'">
                  {{ g.status === "active" ? "生效中" : "已撤销" }}
                </span>
              </td>
              <td class="text-right">
                <button
                  v-if="g.status === 'active'"
                  type="button"
                  class="btn btn-danger btn-sm"
                  :disabled="revokingId === g.id"
                  @click="revokeGrant(g)"
                >
                  <Ban class="w-3.5 h-3.5" />
                  撤销
                </button>
                <span v-else class="text-xs text-gray-400">{{ formatTime(g.revoked_at) }}</span>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
