<script setup lang="ts">
import { Cable, Info, ScrollText, Settings as SettingsIcon } from "@lucide/vue";
import appIcon from "../assets/app-icon.png";
import type { DesktopApp } from "../composables/useDesktopApp";
import SidebarAccountMenu from "./SidebarAccountMenu.vue";

defineProps<{ app: DesktopApp }>();
</script>

<template>
  <aside class="sidebar">
    <div class="brand">
      <img class="brand-mark" :src="appIcon" alt="" aria-hidden="true" />
      <div class="brand-copy">
        <div class="brand-name">DevEco Bridge</div>
        <div class="brand-sub">本机 AI 代理</div>
      </div>
    </div>

    <nav class="nav" aria-label="主导航">
      <button :class="{ active: app.tab === 'connect' }" @click="app.openConnect">
        <Cable :size="16" /><span>连接</span>
        <span class="nav-status" :class="{ live: app.ready }" />
      </button>
      <button :class="{ active: app.tab === 'settings' }" @click="app.openSettings">
        <SettingsIcon :size="16" /><span>设置</span>
      </button>
      <button :class="{ active: app.tab === 'logs' }" @click="app.openLogs">
        <ScrollText :size="16" /><span>日志</span>
      </button>
      <button :class="{ active: app.tab === 'about' }" @click="app.openAbout">
        <Info :size="16" /><span>关于</span>
      </button>
    </nav>

    <SidebarAccountMenu :app="app" />
  </aside>
</template>
