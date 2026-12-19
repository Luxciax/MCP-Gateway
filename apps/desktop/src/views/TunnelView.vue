<script setup lang="ts">
import { computed, ref } from "vue";
import { Clipboard, Globe, Network, PlusCircle, ShieldCheck } from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";

const { snapshot, offline, notify, copyText, refresh } = useGateway();

const newIssuerUri = ref("https://auth.example.com");
const savingIssuer = ref(false);

const tunnel = computed(() => snapshot.value?.status.tunnel);
const issuers = computed(() => snapshot.value?.issuers ?? []);
const allRoutes = computed(() =>
  (snapshot.value?.projects ?? []).flatMap((p) =>
    p.routes.map((r) => ({
      ...r,
      projectName: p.project.name,
      projectSlug: p.project.slug,
    })),
  ),
);

async function addIssuer() {
  if (!newIssuerUri.value.trim().startsWith("https://")) {
    notify("error", "授权服务器地址必须为 https:// 开头的域名");
    return;
  }
  savingIssuer.value = true;
  try {
    await gatewayApi.upsertIssuer(newIssuerUri.value.trim());
    notify("success", "授权服务器（Issuer）已保存");
    await refresh(true);
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    savingIssuer.value = false;
  }
}
</script>

<template>
  <div class="space-y-6">
    <div class="page-header !mb-6">
      <div>
        <h1 class="page-title">
          <Network class="w-8 h-8 text-blue-600 dark:text-cyan-400" />
          隧道与子域名路由
        </h1>
        <p class="text-gray-600 dark:text-slate-400 mt-1">
          只读观测本机现有 Cloudflare 隧道状态，多个项目子域名共用同一个回环端口
        </p>
      </div>
    </div>

    <!-- Cloudflared Card -->
    <div class="card">
      <div class="card-header header-cyan">
        <Network class="w-5 h-5" />
        <h2 class="text-lg font-semibold">
          本机共享隧道（{{ tunnel?.observed_service || "Cloudflared" }}）
        </h2>
        <span
          class="ml-auto badge badge-solid"
          :class="tunnel?.reachable ? 'badge-success' : offline ? 'badge-neutral' : 'badge-danger'"
        >
          {{
            tunnel?.reachable
              ? `在线 · ${tunnel.ready_connections ?? 0} 条连接`
              : tunnel?.note || "未就绪"
          }}
        </span>
      </div>
      <div class="p-6 space-y-4">
        <div class="text-sm text-gray-600 dark:text-slate-300 flex flex-wrap gap-4 mono">
          <span>Windows 服务：<strong>{{ tunnel?.service_state || "未知" }}</strong></span>
          <span>探活地址：<strong>{{ tunnel?.ready_url || "http://127.0.0.1:20241/ready" }}</strong></span>
        </div>

        <div class="info-box">
          <p class="text-sm font-semibold text-blue-900 dark:text-blue-200 mb-2">
            Cloudflare Zero Trust 控制台添加映射（全部指向同一网关地址）：
          </p>
          <div class="flex flex-wrap items-center justify-between gap-2 text-xs text-blue-800 dark:text-blue-300 mono">
            <span>
              授权域名 / 各项目子域名 → HTTP →
              <strong>http://{{ snapshot?.status.listen_addr || "127.0.0.1:18787" }}</strong>
            </span>
            <button
              type="button"
              class="btn btn-secondary btn-sm"
              @click="copyText(`http://${snapshot?.status.listen_addr || '127.0.0.1:18787'}`, '回环目标地址')"
            >
              <Clipboard class="w-3.5 h-3.5" />
              复制目标 URL
            </button>
          </div>
        </div>
      </div>
    </div>

    <!-- OAuth Issuers Card -->
    <div class="card">
      <div class="card-header">
        <ShieldCheck class="w-5 h-5" />
        <h2 class="text-lg font-semibold">授权服务器域名（OAuth Issuer）</h2>
      </div>
      <div class="p-6 space-y-4">
        <form class="flex flex-wrap gap-3" @submit.prevent="addIssuer">
          <input
            v-model="newIssuerUri"
            type="text"
            placeholder="https://auth.example.com"
            class="field-input mono flex-1 min-w-64"
          />
          <button type="submit" class="btn btn-primary" :disabled="offline || savingIssuer">
            <PlusCircle class="w-4 h-4" />
            添加授权域名
          </button>
        </form>

        <div v-if="issuers.length === 0" class="text-sm text-gray-500">
          尚未登记任何授权服务器域名。
        </div>
        <div v-else class="grid grid-cols-1 md:grid-cols-2 gap-3">
          <div
            v-for="iss in issuers"
            :key="iss.id"
            class="flex items-center justify-between p-3 bg-gray-50 dark:bg-slate-950 border border-gray-200 dark:border-slate-800 rounded-lg"
          >
            <div class="min-w-0">
              <div class="text-sm font-semibold mono text-gray-900 dark:text-slate-100 truncate">
                {{ iss.issuer_uri }}
              </div>
              <div class="text-xs mono text-gray-400">{{ iss.id }}</div>
            </div>
            <span class="badge" :class="iss.enabled ? 'badge-success' : 'badge-neutral'">
              {{ iss.enabled ? "已启用" : "已禁用" }}
            </span>
          </div>
        </div>
      </div>
    </div>

    <!-- Routes Table -->
    <div class="card">
      <div class="card-header header-emerald">
        <Globe class="w-5 h-5" />
        <h2 class="text-lg font-semibold">共享隧道下的路由清单（{{ allRoutes.length }}）</h2>
      </div>
      <div class="overflow-x-auto">
        <table class="data-table">
          <thead>
            <tr>
              <th>项目</th>
              <th>公网 MCP 地址</th>
              <th>发布状态</th>
              <th class="text-right">操作</th>
            </tr>
          </thead>
          <tbody class="divide-y divide-gray-200 dark:divide-slate-800">
            <tr v-if="allRoutes.length === 0">
              <td colspan="4" class="table-empty">暂无路由记录，请在「MCP 服务」页绑定子域名。</td>
            </tr>
            <tr v-for="rt in allRoutes" :key="rt.id">
              <td class="font-semibold text-gray-900 dark:text-slate-100">
                {{ rt.projectName }}
                <code class="code-chip ml-1">{{ rt.projectSlug }}</code>
              </td>
              <td class="mono text-blue-700 dark:text-cyan-300">{{ rt.resource_uri }}</td>
              <td>
                <span class="badge badge-solid" :class="rt.published ? 'badge-success' : 'badge-neutral'">
                  {{ rt.published ? "已发布" : "草稿" }}
                </span>
              </td>
              <td class="text-right">
                <button
                  type="button"
                  class="btn btn-secondary btn-sm"
                  @click="copyText(rt.resource_uri, '公网 MCP 地址')"
                >
                  <Clipboard class="w-3.5 h-3.5" />
                  复制
                </button>
              </td>
            </tr>
          </tbody>
        </table>
      </div>
    </div>
  </div>
</template>
