<script setup lang="ts">
import { onMounted, onUnmounted } from "vue";
import { AlertCircle, CheckCircle2, Info } from "lucide-vue-next";
import Sidebar from "@/components/Sidebar.vue";
import ApprovalModal from "@/components/ApprovalModal.vue";
import OwnerInitModal from "@/components/OwnerInitModal.vue";
import ProjectFormModal from "@/components/ProjectFormModal.vue";
import DashboardView from "@/views/DashboardView.vue";
import ProjectsView from "@/views/ProjectsView.vue";
import TunnelView from "@/views/TunnelView.vue";
import GrantsView from "@/views/GrantsView.vue";
import AiLogsView from "@/views/AiLogsView.vue";
import SettingsView from "@/views/SettingsView.vue";
import { bootstrapDesktop, stopPolling, useGateway } from "@/composables/useGateway";

const { activeTab, toasts } = useGateway();

onMounted(() => {
  void bootstrapDesktop();
});

onUnmounted(() => {
  stopPolling();
});
</script>

<template>
  <div class="flex h-screen bg-gray-50 dark:bg-slate-950 overflow-hidden">
    <Sidebar />

    <!-- Main Content (AuthMCP base_shell.html layout) -->
    <main class="flex-1 overflow-y-auto">
      <div class="max-w-7xl mx-auto px-4 sm:px-6 lg:px-8 py-8 fade-in">
        <DashboardView v-if="activeTab === 'dashboard'" />
        <ProjectsView v-else-if="activeTab === 'projects'" />
        <TunnelView v-else-if="activeTab === 'tunnel'" />
        <GrantsView v-else-if="activeTab === 'grants'" />
        <AiLogsView v-else-if="activeTab === 'ai-logs'" />
        <SettingsView v-else-if="activeTab === 'settings'" />
      </div>
    </main>

    <!-- Modals -->
    <ApprovalModal />
    <OwnerInitModal />
    <ProjectFormModal />

    <!-- AuthMCP-style Top-Right Global Toast Container -->
    <div class="fixed top-4 right-4 z-[100] space-y-2 pointer-events-none max-w-md">
      <div
        v-for="t in toasts"
        :key="t.id"
        class="text-white px-5 py-3 rounded-lg shadow-lg pointer-events-auto flex items-center gap-2 text-sm font-medium"
        :class="
          t.kind === 'success'
            ? 'bg-green-600'
            : t.kind === 'error'
              ? 'bg-red-600'
              : 'bg-blue-600'
        "
      >
        <CheckCircle2 v-if="t.kind === 'success'" class="w-4 h-4 shrink-0" />
        <AlertCircle v-else-if="t.kind === 'error'" class="w-4 h-4 shrink-0" />
        <Info v-else class="w-4 h-4 shrink-0" />
        <span>{{ t.message }}</span>
      </div>
    </div>
  </div>
</template>
