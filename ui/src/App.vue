<script setup lang="ts">
import { AlertTriangle, CheckCircle2, X } from "@lucide/vue";
import AppSidebar from "./components/AppSidebar.vue";
import AppContextMenu from "./components/AppContextMenu.vue";
import ConfirmDialog from "./components/ConfirmDialog.vue";
import ConnectView from "./components/ConnectView.vue";
import SettingsView from "./components/SettingsView.vue";
import LogsView from "./components/LogsView.vue";
import AboutView from "./components/AboutView.vue";
import { useDesktopApp } from "./composables/useDesktopApp";
import { provideAppContext } from "./stores/appContext";
import { provideDomainStores } from "./stores/domainStores";

const app = useDesktopApp();
provideAppContext(app);
provideDomainStores(app);
</script>

<template>
  <AppContextMenu @error="app.reportError" />
  <div
    class="shell"
    :inert="Boolean(app.pendingRemoval)"
    :aria-hidden="app.pendingRemoval ? 'true' : undefined"
  >
    <AppSidebar />
    <main class="content">
      <div v-if="app.error" class="banner error" role="alert">
        <AlertTriangle :size="18" />
        <span>{{ app.error }}</span>
        <button class="icon-button" aria-label="关闭错误" @click="app.dismissError">
          <X :size="16" />
        </button>
      </div>
      <div v-if="app.notice" class="banner notice" role="status">
        <CheckCircle2 :size="18" />
        <span>{{ app.notice }}</span>
        <button class="icon-button" aria-label="关闭提示" @click="app.clearNotice">
          <X :size="16" />
        </button>
      </div>

      <ConnectView v-if="app.tab === 'connect'" />
      <SettingsView v-else-if="app.tab === 'settings'" />
      <LogsView v-else-if="app.tab === 'logs'" />
      <AboutView v-else />
    </main>
  </div>

  <ConfirmDialog
    :open="Boolean(app.pendingRemoval)"
    :title="app.pendingRemoval ? `从本机移除 ${app.pendingRemoval.displayName}？` : ''"
    description="保存的华为登录凭据会从本机删除，之后需要重新登录。"
    confirm-label="移除账号"
    :busy="app.busy"
    @cancel="app.cancelRemoveAccount"
    @confirm="app.confirmRemoveAccount"
  />
</template>
