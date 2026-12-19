<script setup lang="ts">
import { ref } from "vue";
import { Clipboard, DatabaseBackup, KeyRound, Settings, ShieldCheck, Stethoscope } from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";
import type { DoctorCheckItem } from "@/types/gateway";

const { meta, offline, ownerInitialized, showOwnerInitModal, notify, copyText, updatePipeName } =
  useGateway();

const pipeInput = ref(meta.value.pipe_name);
const backingUp = ref(false);
const lastBackupInfo = ref<string | null>(null);

const ownerPwd = ref("");
const recoveryPassphrase = ref("");
const exportingRecovery = ref(false);
const exportedBundleJson = ref<string | null>(null);

const runningDoctor = ref(false);
const doctorChecks = ref<DoctorCheckItem[]>([]);

async function applyPipe() {
  try {
    await updatePipeName(pipeInput.value.trim());
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  }
}

async function runBackup() {
  backingUp.value = true;
  try {
    const res = await gatewayApi.createBackup();
    lastBackupInfo.value = `已生成一致性快照：${res.path}（${res.size_bytes} 字节）`;
    notify("success", "SQLite 一致性备份已完成");
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    backingUp.value = false;
  }
}

async function exportRecovery() {
  if (!ownerPwd.value || recoveryPassphrase.value.length < 12) {
    notify("error", "请输入所有者口令，并设置至少 12 位恢复包加密口令");
    return;
  }
  exportingRecovery.value = true;
  try {
    const res = await gatewayApi.exportRecoveryBundle(ownerPwd.value, recoveryPassphrase.value);
    exportedBundleJson.value = JSON.stringify(res.package ?? res, null, 2);
    ownerPwd.value = "";
    recoveryPassphrase.value = "";
    notify("success", "主密钥加密恢复包已生成，请离线妥善保存");
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    exportingRecovery.value = false;
  }
}

async function runDoctor() {
  runningDoctor.value = true;
  try {
    const res = await gatewayApi.runDoctor();
    doctorChecks.value = res.items ?? [];
    notify("info", `自检完成，共 ${doctorChecks.value.length} 项`);
  } catch (err) {
    notify("error", err instanceof Error ? err.message : String(err));
  } finally {
    runningDoctor.value = false;
  }
}
</script>

<template>
  <div class="space-y-6">
    <div class="page-header !mb-6">
      <div>
        <h1 class="page-title">
          <Settings class="w-8 h-8 text-blue-600 dark:text-cyan-400" />
          系统设置与备份恢复
        </h1>
        <p class="text-gray-600 dark:text-slate-400 mt-1">
          管理本机命名管道连接、所有者初始化、数据库备份与跨重装加密恢复包
        </p>
      </div>
    </div>

    <div class="grid grid-cols-1 lg:grid-cols-2 gap-6">
      <!-- Named Pipe -->
      <div class="card">
        <div class="card-header">
          <ShieldCheck class="w-5 h-5" />
          <h2 class="text-lg font-semibold">本机命名管道</h2>
        </div>
        <div class="p-6 space-y-3">
          <p class="text-sm text-gray-600 dark:text-slate-300">
            仅限本机访问并自动核对服务身份；桌面端不直接读取 SQLite 数据库。
          </p>
          <div class="flex gap-2">
            <input v-model="pipeInput" type="text" class="field-input mono flex-1" />
            <button type="button" class="btn btn-primary shrink-0" @click="applyPipe">
              应用重连
            </button>
          </div>
        </div>
      </div>

      <!-- Owner -->
      <div class="card">
        <div class="card-header header-cyan">
          <KeyRound class="w-5 h-5" />
          <h2 class="text-lg font-semibold">所有者身份</h2>
          <span
            class="ml-auto badge badge-solid"
            :class="ownerInitialized ? 'badge-success' : 'badge-warning'"
          >
            {{ ownerInitialized ? "已初始化" : "未初始化" }}
          </span>
        </div>
        <div class="p-6 space-y-3">
          <p class="text-sm text-gray-600 dark:text-slate-300">
            用于公网 OAuth 登录同意页与审批 L2 高风险操作，仅允许在本机初始化。
          </p>
          <button
            v-if="!ownerInitialized"
            type="button"
            class="btn btn-primary"
            :disabled="offline"
            @click="showOwnerInitModal = true"
          >
            立即初始化所有者口令
          </button>
        </div>
      </div>

      <!-- Backup -->
      <div class="card">
        <div class="card-header header-emerald">
          <DatabaseBackup class="w-5 h-5" />
          <h2 class="text-lg font-semibold">一致性数据库备份</h2>
        </div>
        <div class="p-6 space-y-3">
          <p class="text-sm text-gray-600 dark:text-slate-300">
            使用 <code class="code-chip">VACUUM INTO</code> 在后台 <code class="code-chip">backups/</code> 目录生成在线快照。
          </p>
          <button
            type="button"
            class="btn btn-success"
            :disabled="offline || backingUp"
            @click="runBackup"
          >
            {{ backingUp ? "备份中..." : "立即创建备份" }}
          </button>
          <div v-if="lastBackupInfo" class="alert alert-success !mb-0 text-xs mono">
            {{ lastBackupInfo }}
          </div>
        </div>
      </div>

      <!-- Recovery Bundle -->
      <div class="card">
        <div class="card-header header-orange">
          <KeyRound class="w-5 h-5" />
          <h2 class="text-lg font-semibold">主密钥加密恢复包</h2>
        </div>
        <div class="p-6 space-y-3">
          <p class="text-sm text-gray-600 dark:text-slate-300">
            DPAPI 密钥绑定当前系统与运行账号；重装系统前请导出口令加密恢复包离线保存。
          </p>
          <div class="grid grid-cols-1 sm:grid-cols-2 gap-2">
            <input v-model="ownerPwd" type="password" placeholder="所有者登录口令" class="field-input" />
            <input
              v-model="recoveryPassphrase"
              type="password"
              placeholder="恢复包加密口令（≥12位）"
              class="field-input"
            />
          </div>
          <button
            type="button"
            class="btn btn-warning"
            :disabled="offline || exportingRecovery"
            @click="exportRecovery"
          >
            {{ exportingRecovery ? "生成中..." : "生成加密恢复包" }}
          </button>

          <div v-if="exportedBundleJson" class="space-y-2">
            <div class="flex justify-between items-center text-xs">
              <span class="font-semibold">密文恢复包 JSON：</span>
              <button
                type="button"
                class="btn btn-secondary btn-sm"
                @click="copyText(exportedBundleJson, '加密恢复包')"
              >
                <Clipboard class="w-3.5 h-3.5" />
                复制
              </button>
            </div>
            <pre class="code-box max-h-36 overflow-auto">{{ exportedBundleJson }}</pre>
          </div>
        </div>
      </div>
    </div>

    <!-- Doctor Card -->
    <div class="card">
      <div class="card-header header-indigo">
        <Stethoscope class="w-5 h-5" />
        <h2 class="text-lg font-semibold">网关一键自检（Doctor）</h2>
        <button
          type="button"
          class="ml-auto bg-white/15 hover:bg-white/25 text-white text-xs px-3 py-1.5 rounded-lg cursor-pointer disabled:opacity-50"
          :disabled="offline || runningDoctor"
          @click="runDoctor"
        >
          {{ runningDoctor ? "检测中..." : "运行自检" }}
        </button>
      </div>
      <div class="p-6">
        <p v-if="doctorChecks.length === 0" class="text-sm text-gray-500">
          点击右上角「运行自检」检查所有者状态、SQLite WAL、DPAPI 主密钥、Cloudflared 隧道与旧直连入口风险。
        </p>
        <div v-else class="divide-y divide-gray-200 dark:divide-slate-800">
          <div
            v-for="(chk, idx) in doctorChecks"
            :key="`${chk.code}-${idx}`"
            class="py-3 flex items-start justify-between gap-3 text-sm"
          >
            <div>
              <div class="font-semibold mono text-gray-900 dark:text-slate-100">
                {{ chk.code }}
                <span v-if="chk.project_id" class="text-xs text-gray-400 ml-1">({{ chk.project_id }})</span>
              </div>
              <div class="text-gray-600 dark:text-slate-300 text-xs mt-0.5">{{ chk.message }}</div>
            </div>
            <span class="badge badge-solid" :class="chk.level === 'ok' ? 'badge-success' : 'badge-warning'">
              {{ chk.level === "ok" ? "正常" : "警告" }}
            </span>
          </div>
        </div>
      </div>
    </div>
  </div>
</template>
