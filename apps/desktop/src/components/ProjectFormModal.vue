<script setup lang="ts">
import { computed, ref, watch } from "vue";
import { PlusCircle, Server, X } from "lucide-vue-next";
import { gatewayApi } from "@/api/gateway";
import { useGateway } from "@/composables/useGateway";

const { showCreateProjectModal, snapshot, notify, refresh, openProjectDetail } = useGateway();

const name = ref("");
const slug = ref("");
const description = ref("");
const upstreamEndpoint = ref("http://127.0.0.1:8765/mcp");
const hostname = ref("");
const issuerId = ref("");
const legacyPublicUrl = ref("");
const submitting = ref(false);
const errorMsg = ref("");

const issuers = computed(() => snapshot.value?.issuers ?? []);

watch(showCreateProjectModal, (open) => {
  if (open) {
    errorMsg.value = "";
    if (!issuerId.value && issuers.value.length > 0) {
      issuerId.value = issuers.value[0].id;
    }
  }
});

const slugValid = computed(() => /^[a-z0-9](?:[a-z0-9-]{0,46}[a-z0-9])$/.test(slug.value.trim()));

function close() {
  if (!submitting.value) showCreateProjectModal.value = false;
}

async function submit() {
  errorMsg.value = "";
  if (!name.value.trim()) {
    errorMsg.value = "请填写服务显示名称";
    return;
  }
  if (!slugValid.value) {
    errorMsg.value = "短名需为 2~48 位小写字母、数字或单连字符（如 coding、wiki）";
    return;
  }
  if (!upstreamEndpoint.value.trim().startsWith("http")) {
    errorMsg.value = "本地 MCP 地址需为回环地址，例如 http://127.0.0.1:8765/mcp";
    return;
  }
  if (hostname.value.trim() && !issuerId.value) {
    errorMsg.value = "填写子域名时需先在「隧道与路由」页添加一个授权域名 (Issuer)";
    return;
  }

  submitting.value = true;
  try {
    const created = await gatewayApi.createProject({
      slug: slug.value.trim().toLowerCase(),
      name: name.value.trim(),
      description: description.value.trim() || undefined,
      upstream_endpoint: upstreamEndpoint.value.trim(),
      hostname: hostname.value.trim() || undefined,
      issuer_id: hostname.value.trim() ? issuerId.value : undefined,
      legacy_public_url: legacyPublicUrl.value.trim() || undefined,
    });
    notify("success", `MCP 服务「${created.project.name}」已创建（默认未公开发布）`);
    name.value = "";
    slug.value = "";
    description.value = "";
    hostname.value = "";
    legacyPublicUrl.value = "";
    showCreateProjectModal.value = false;
    await refresh(true);
    openProjectDetail(created.project.id);
  } catch (err) {
    errorMsg.value = err instanceof Error ? err.message : String(err);
  } finally {
    submitting.value = false;
  }
}
</script>

<template>
  <Teleport to="body">
    <div v-if="showCreateProjectModal" class="modal" role="dialog" aria-modal="true" @keydown.esc="close">
      <div class="modal-wrap">
        <div class="modal-backdrop" @click="close" />
        <div class="modal-panel max-w-lg">
          <div class="modal-header">
            <h3 class="modal-title">
              <Server class="w-5 h-5" />
              添加 MCP 服务
            </h3>
            <button type="button" class="modal-close" aria-label="关闭" @click="close">
              <X class="w-5 h-5" />
            </button>
          </div>

          <form class="modal-form" @submit.prevent="submit">
            <div class="modal-body">
              <div class="grid grid-cols-2 gap-3">
                <div>
                  <label class="field-label">显示名称 *</label>
                  <input v-model="name" type="text" placeholder="Coding Tools" class="field-input" />
                </div>
                <div>
                  <label class="field-label">唯一短名 (Slug) *</label>
                  <input
                    v-model="slug"
                    type="text"
                    placeholder="coding"
                    class="field-input mono"
                    :class="slug && !slugValid ? '!border-red-500' : ''"
                  />
                </div>
              </div>

              <div>
                <label class="field-label">本地 MCP 地址（仅限本机回环）*</label>
                <input
                  v-model="upstreamEndpoint"
                  type="text"
                  placeholder="http://127.0.0.1:8765/mcp"
                  class="field-input mono"
                />
              </div>

              <div class="grid grid-cols-2 gap-3">
                <div>
                  <label class="field-label">公网子域名（可选）</label>
                  <input
                    v-model="hostname"
                    type="text"
                    placeholder="coding.example.com"
                    class="field-input mono"
                  />
                </div>
                <div>
                  <label class="field-label">授权服务器 (Issuer)</label>
                  <select v-model="issuerId" class="field-input">
                    <option value="">暂不绑定</option>
                    <option v-for="iss in issuers" :key="iss.id" :value="iss.id">
                      {{ iss.issuer_uri }}
                    </option>
                  </select>
                </div>
              </div>

              <div>
                <label class="field-label">旧独立入口地址（可选，迁移提示用）</label>
                <input
                  v-model="legacyPublicUrl"
                  type="text"
                  placeholder="https://old-coding.example.com/mcp"
                  class="field-input mono"
                />
              </div>

              <div>
                <label class="field-label">服务说明</label>
                <input v-model="description" type="text" placeholder="简要描述用途" class="field-input" />
              </div>

              <div class="info-box text-xs text-blue-800 dark:text-blue-200">
                新项目默认仅本地可见且工具权限为「全部拒绝」。创建后请点击卡片上的测试按钮拉取工具并勾选白名单，再确认发布。
              </div>

              <div v-if="errorMsg" class="form-error">{{ errorMsg }}</div>
            </div>

            <div class="modal-actions">
              <button type="button" class="btn btn-secondary flex-1" @click="close">取消</button>
              <button type="submit" class="btn btn-primary flex-1" :disabled="submitting">
                <PlusCircle class="w-4 h-4" />
                {{ submitting ? "创建中..." : "添加服务" }}
              </button>
            </div>
          </form>
        </div>
      </div>
    </div>
  </Teleport>
</template>
