<script setup lang="ts">
import { computed, ref } from "vue";
import type { Component } from "vue";
import {
  Activity,
  Gauge,
  KeyRound,
  Moon,
  Network,
  PanelLeft,
  Server,
  Settings,
  ShieldCheck,
  Sun,
  TerminalSquare,
} from "lucide-vue-next";
import { useGateway } from "@/composables/useGateway";
import type { NavTab } from "@/types/gateway";

const { activeTab, snapshot, offline, darkMode, pendingCount, toggleTheme } = useGateway();

const sidebarOpen = ref(true);

interface NavItem {
  id: NavTab;
  label: string;
  icon: Component;
  badge?: number;
}

const navItems = computed<NavItem[]>(() => [
  { id: "dashboard", label: "状态总览", icon: Gauge, badge: pendingCount.value || undefined },
  {
    id: "projects",
    label: "MCP 服务",
    icon: Server,
    badge: snapshot.value?.projects.length || undefined,
  },
  { id: "tunnel", label: "隧道与路由", icon: Network },
  {
    id: "grants",
    label: "OAuth 授权",
    icon: KeyRound,
    badge: snapshot.value?.status.active_grant_count || undefined,
  },
  { id: "ai-logs", label: "AI 接入与日志", icon: TerminalSquare },
  { id: "settings", label: "系统设置", icon: Settings },
]);
</script>

<template>
  <aside
    :class="sidebarOpen ? 'w-64' : 'w-20'"
    class="bg-gradient-to-br from-blue-600 via-cyan-600 to-cyan-700 text-white transition-all duration-300 shadow-2xl flex flex-col shrink-0 h-full select-none z-20"
  >
    <!-- Header (AuthMCP base_shell.html style) -->
    <div class="p-5 border-b border-white/10">
      <div class="flex items-center justify-between">
        <div v-show="sidebarOpen" class="flex items-center space-x-3 slide-in min-w-0">
          <ShieldCheck class="w-8 h-8 shrink-0" />
          <div class="min-w-0">
            <h2 class="text-xl font-bold leading-tight truncate">MCP Gateway</h2>
            <p class="text-xs text-white/75 truncate">桌面控制面板</p>
          </div>
        </div>
        <button
          type="button"
          class="p-2 hover:bg-white/10 rounded-lg transition-colors cursor-pointer"
          :class="!sidebarOpen ? 'mx-auto' : ''"
          title="展开/收起侧栏"
          @click="sidebarOpen = !sidebarOpen"
        >
          <PanelLeft class="w-5 h-5" />
        </button>
      </div>
    </div>

    <!-- Navigation (AuthMCP admin/base.html style) -->
    <nav class="flex-1 px-3 py-5 space-y-1 overflow-y-auto">
      <button
        v-for="item in navItems"
        :key="item.id"
        type="button"
        class="w-full flex items-center px-3 py-3 rounded-lg transition-all cursor-pointer"
        :class="activeTab === item.id ? 'bg-white/20 shadow-lg' : 'hover:bg-white/10'"
        :title="!sidebarOpen ? item.label : undefined"
        @click="activeTab = item.id"
      >
        <component :is="item.icon" class="w-5 h-5 min-w-[20px] shrink-0" />
        <span v-show="sidebarOpen" class="ml-3 font-medium text-sm slide-in truncate">
          {{ item.label }}
        </span>
        <span
          v-if="sidebarOpen && item.badge"
          class="ml-auto px-2 py-0.5 text-[11px] font-bold rounded-full"
          :class="
            item.id === 'dashboard' && pendingCount > 0
              ? 'bg-amber-400 text-amber-950'
              : 'bg-white/20 text-white'
          "
        >
          {{ item.badge }}
        </span>
        <span
          v-else-if="sidebarOpen && activeTab === item.id"
          class="ml-auto w-1.5 h-1.5 bg-white rounded-full"
        />
      </button>
    </nav>

    <!-- Connection & Theme Footer -->
    <div class="p-3 border-t border-white/10 space-y-1">
      <div
        v-show="sidebarOpen"
        class="flex items-center gap-2 px-3 py-2 rounded-lg bg-black/15 text-xs text-white/90"
      >
        <Activity class="w-4 h-4 shrink-0" :class="offline ? 'text-amber-300' : 'text-emerald-300'" />
        <span class="truncate">
          {{ offline ? "后台服务未连接" : "后台服务运行中" }}
        </span>
      </div>

      <button
        type="button"
        class="w-full flex items-center px-3 py-2.5 rounded-lg hover:bg-white/10 transition-all cursor-pointer text-sm"
        :title="darkMode ? '切换浅色模式' : '切换深色模式'"
        @click="toggleTheme"
      >
        <Sun v-if="darkMode" class="w-5 h-5 min-w-[20px]" />
        <Moon v-else class="w-5 h-5 min-w-[20px]" />
        <span v-show="sidebarOpen" class="ml-3 font-medium slide-in">
          {{ darkMode ? "浅色外观" : "深色外观" }}
        </span>
      </button>
    </div>

    <!-- Version footer -->
    <div v-show="sidebarOpen" class="px-3 pb-3 border-t border-white/10">
      <div class="flex items-center justify-between px-3 pt-3 text-xs text-white/60">
        <span>v{{ snapshot?.status.version ?? "0.1.0" }}</span>
        <span>关窗缩托盘不断线</span>
      </div>
    </div>
  </aside>
</template>
