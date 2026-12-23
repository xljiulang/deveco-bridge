<script setup lang="ts">
import { Cable, Info, ScrollText, Settings as SettingsIcon } from "@lucide/vue";
import appIcon from "../assets/app-icon.png";
import type { DesktopApp } from "../composables/useDesktopApp";
import SidebarAccountMenu from "./SidebarAccountMenu.vue";
import { injectAppContext } from "../stores/appContext";

const props = defineProps<{ app?: DesktopApp }>();
const app = injectAppContext(props.app);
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
      <button
        :class="{ active: app.tab === 'connect' }"
        :aria-current="app.tab === 'connect' ? 'page' : undefined"
        @click="app.openConnect"
      >
        <Cable :size="16" /><span>连接</span>
        <span class="nav-status" :class="{ live: app.ready }" aria-hidden="true" />
      </button>
      <button
        :class="{ active: app.tab === 'settings' }"
        :aria-current="app.tab === 'settings' ? 'page' : undefined"
        @click="app.openSettings"
      >
        <SettingsIcon :size="16" /><span>设置</span>
      </button>
      <button
        :class="{ active: app.tab === 'logs' }"
        :aria-current="app.tab === 'logs' ? 'page' : undefined"
        @click="app.openLogs"
      >
        <ScrollText :size="16" /><span>日志</span>
      </button>
      <button
        :class="{ active: app.tab === 'about' }"
        :aria-current="app.tab === 'about' ? 'page' : undefined"
        @click="app.openAbout"
      >
        <Info :size="16" /><span>关于</span>
      </button>
    </nav>

    <SidebarAccountMenu />
  </aside>
</template>
