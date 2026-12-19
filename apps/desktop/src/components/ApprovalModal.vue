<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { CheckCircle2, ShieldAlert, X } from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";

const { approvalPlan, notify, refresh } = useGateway();

const planChanges = computed(() => {
  const p = approvalPlan.value;
  if (!p) return [];
  return "changes" in p ? p.changes : p.diff_json;
});

const password = ref("");
const submitting = ref(false);
const errorMsg = ref("");

watch(approvalPlan, () => {
  password.value = "";
  errorMsg.value = "";
});

function close() {
  if (!submitting.value) approvalPlan.value = null;
}

function formatVal(v: unknown): string {
  if (v === null || v === undefined) return "（空）";
  if (typeof v === "boolean") return v ? "是" : "否";
  if (typeof v === "string") return v;
  return JSON.stringify(v);
}

async function confirmApproveAndApply() {
  const plan = approvalPlan.value;
  if (!plan) return;
  if (!password.value.trim()) {
    errorMsg.value = "请输入所有者管理口令以确认高风险变更";
    return;
  }
  submitting.value = true;
  errorMsg.value = "";
  try {
    await gatewayApi.approvePlan(plan.plan_id, password.value);
    await gatewayApi.applyPlan(plan.plan_id);
    notify("success", "已验证所有者身份并应用变更");
    approvalPlan.value = null;
    await refresh(true);
  } catch (err) {
    errorMsg.value = err instanceof Error ? err.message : String(err);
  } finally {
    submitting.value = false;
  }
}
</script>

<template>
  <Teleport to="body">
    <div v-if="approvalPlan" class="modal" role="dialog" aria-modal="true" @keydown.esc="close">
      <div class="modal-wrap">
        <div class="modal-backdrop" @click="close" />
        <div class="modal-panel max-w-lg">
          <div class="modal-header header-orange">
            <h3 class="modal-title">
              <ShieldAlert class="w-5 h-5" />
              高风险变更确认（L2）
            </h3>
            <button type="button" class="modal-close" aria-label="关闭" @click="close">
              <X class="w-5 h-5" />
            </button>
          </div>

          <form class="modal-form" @submit.prevent="confirmApproveAndApply">
            <div class="modal-body">
              <div class="field-notice">
                <span>
                  计划编号 <strong class="mono">{{ approvalPlan.plan_id }}</strong>：涉及公网发布、权限扩大、凭据写入或授权撤销，需所有者口令确认后方可执行。
                </span>
              </div>

              <div
                class="rounded-lg border border-gray-200 dark:border-slate-800 bg-gray-50 dark:bg-slate-950 divide-y divide-gray-200 dark:divide-slate-800 max-h-52 overflow-y-auto"
              >
                <div v-for="(ch, idx) in planChanges" :key="idx" class="px-3.5 py-2.5 text-xs space-y-1">
                  <div class="font-semibold text-gray-800 dark:text-slate-200 mono">{{ ch.field }}</div>
                  <div class="flex items-center gap-2 flex-wrap mono">
                    <span class="px-1.5 py-0.5 rounded bg-red-100 dark:bg-red-500/20 text-red-700 dark:text-red-300 line-through">
                      {{ formatVal(ch.before) }}
                    </span>
                    <span class="text-gray-400">→</span>
                    <span class="px-1.5 py-0.5 rounded bg-green-100 dark:bg-green-500/20 text-green-700 dark:text-green-300">
                      {{ formatVal(ch.after) }}
                    </span>
                  </div>
                </div>
                <div v-if="planChanges.length === 0" class="px-3.5 py-3 text-xs text-gray-500">
                  变更内容已由服务端脱敏校验。
                </div>
              </div>

              <div>
                <label class="field-label">所有者口令</label>
                <input
                  v-model="password"
                  type="password"
                  autocomplete="current-password"
                  placeholder="输入初始化时设置的所有者口令"
                  class="field-input"
                />
              </div>

              <div v-if="errorMsg" class="form-error">{{ errorMsg }}</div>
            </div>

            <div class="modal-actions">
              <button type="button" class="btn btn-secondary flex-1" :disabled="submitting" @click="close">
                取消
              </button>
              <button type="submit" class="btn btn-warning flex-1" :disabled="submitting">
                <CheckCircle2 class="w-4 h-4" />
                {{ submitting ? "验证中..." : "批准并执行" }}
              </button>
            </div>
          </form>
        </div>
      </div>
    </div>
  </Teleport>
</template>
