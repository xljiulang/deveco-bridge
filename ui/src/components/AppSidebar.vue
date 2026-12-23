<script setup lang="ts">
import { Cable, Info, ScrollText, Settings as SettingsIcon } from "@lucide/vue";
import appIcon from "../assets/app-icon.png";
import SidebarAccountMenu from "./SidebarAccountMenu.vue";
import { useSessionStore, useUiStore } from "../stores/domainStores";

const session = useSessionStore();
const ui = useUiStore();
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
        :class="{ active: ui.tab === 'connect' }"
        :aria-current="ui.tab === 'connect' ? 'page' : undefined"
        @click="ui.openConnect"
      >
        <Cable :size="16" /><span>连接</span>
        <span class="nav-status" :class="{ live: session.ready }" aria-hidden="true" />
      </button>
      <button
        :class="{ active: ui.tab === 'settings' }"
        :aria-current="ui.tab === 'settings' ? 'page' : undefined"
        @click="ui.openSettings"
      >
        <SettingsIcon :size="16" /><span>设置</span>
      </button>
      <button
        :class="{ active: ui.tab === 'logs' }"
        :aria-current="ui.tab === 'logs' ? 'page' : undefined"
        @click="ui.openLogs"
      >
        <ScrollText :size="16" /><span>日志</span>
      </button>
      <button
        :class="{ active: ui.tab === 'about' }"
        :aria-current="ui.tab === 'about' ? 'page' : undefined"
        @click="ui.openAbout"
      >
        <Info :size="16" /><span>关于</span>
      </button>
    </nav>

    <SidebarAccountMenu />
  </aside>
</template>
