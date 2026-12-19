<script setup lang="ts">
import { ref } from "vue";
import { KeyRound, X } from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";

const { showOwnerInitModal, notify, refresh } = useGateway();

const username = ref("owner");
const password = ref("");
const confirmPassword = ref("");
const submitting = ref(false);
const errorMsg = ref("");

function close() {
  if (!submitting.value) showOwnerInitModal.value = false;
}

async function submit() {
  errorMsg.value = "";
  if (password.value.length < 8) {
    errorMsg.value = "所有者口令至少需要 8 位字符";
    return;
  }
  if (password.value !== confirmPassword.value) {
    errorMsg.value = "两次输入的口令不一致";
    return;
  }
  submitting.value = true;
  try {
    await gatewayApi.initOwner(username.value.trim() || "owner", password.value);
    notify("success", "所有者账号已初始化，现在可以开启 OAuth 网页授权");
    password.value = "";
    confirmPassword.value = "";
    showOwnerInitModal.value = false;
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
    <div v-if="showOwnerInitModal" class="modal" role="dialog" aria-modal="true" @keydown.esc="close">
      <div class="modal-wrap">
        <div class="modal-backdrop" @click="close" />
        <div class="modal-panel max-w-md">
          <div class="modal-header">
            <h3 class="modal-title">
              <KeyRound class="w-5 h-5" />
              初始化所有者账号
            </h3>
            <button type="button" class="modal-close" aria-label="关闭" @click="close">
              <X class="w-5 h-5" />
            </button>
          </div>

          <form class="modal-form" @submit.prevent="submit">
            <div class="modal-body">
              <p class="text-sm text-gray-600 dark:text-slate-300 leading-relaxed">
                用于 ChatGPT / Gemini 网页端授权同意页登录，以及审批高风险配置变更。为确保安全，仅允许在本机初始化。
              </p>

              <div>
                <label class="field-label">用户名</label>
                <input v-model="username" type="text" class="field-input" />
              </div>

              <div>
                <label class="field-label">设置口令（至少 8 位）</label>
                <input v-model="password" type="password" autocomplete="new-password" class="field-input" />
              </div>

              <div>
                <label class="field-label">再次确认口令</label>
                <input v-model="confirmPassword" type="password" autocomplete="new-password" class="field-input" />
              </div>

              <div v-if="errorMsg" class="form-error">{{ errorMsg }}</div>
            </div>

            <div class="modal-actions">
              <button type="button" class="btn btn-secondary flex-1" @click="close">取消</button>
              <button type="submit" class="btn btn-primary flex-1" :disabled="submitting">
                {{ submitting ? "保存中..." : "完成初始化" }}
              </button>
            </div>
          </form>
        </div>
      </div>
    </div>
  </Teleport>
</template>
