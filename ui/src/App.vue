<script setup lang="ts">
import { AlertTriangle, CheckCircle2, X } from "@lucide/vue";
import AppSidebar from "./components/AppSidebar.vue";
import AppContextMenu from "./components/AppContextMenu.vue";
import ConfirmDialog from "./components/ConfirmDialog.vue";
import ConnectView from "./components/ConnectView.vue";
import SettingsView from "./components/SettingsView.vue";
import LogsView from "./components/LogsView.vue";
import AboutView from "./components/AboutView.vue";
import { useAppComposition } from "./stores/appComposition";
import { createDomainStores, provideDomainStores } from "./stores/domainStores";

const app = useAppComposition();
const stores = createDomainStores(app);
provideDomainStores(stores);
const ui = stores.ui;
</script>

<template>
  <AppContextMenu @error="app.reportError" />
  <div
    class="shell"
    :inert="Boolean(ui.pendingRemoval)"
    :aria-hidden="ui.pendingRemoval ? 'true' : undefined"
  >
    <AppSidebar />
    <main class="content">
      <div v-if="ui.error" class="banner error" role="alert">
        <AlertTriangle :size="18" />
        <span>{{ ui.error }}</span>
        <button class="icon-button" aria-label="关闭错误" @click="ui.dismissError">
          <X :size="16" />
        </button>
      </div>
      <div v-if="ui.notice" class="banner notice" role="status">
        <CheckCircle2 :size="18" />
        <span>{{ ui.notice }}</span>
        <button class="icon-button" aria-label="关闭提示" @click="ui.clearNotice">
          <X :size="16" />
        </button>
      </div>

      <ConnectView v-if="ui.tab === 'connect'" />
      <SettingsView v-else-if="ui.tab === 'settings'" />
      <LogsView v-else-if="ui.tab === 'logs'" />
      <AboutView v-else />
    </main>
  </div>

  <ConfirmDialog
    :open="Boolean(ui.pendingRemoval)"
    :title="ui.pendingRemoval ? `从本机移除 ${ui.pendingRemoval.displayName}？` : ''"
    description="保存的华为登录凭据会从本机删除，之后需要重新登录。"
    confirm-label="移除账号"
    :busy="ui.busy"
    @cancel="ui.cancelRemoveAccount"
    @confirm="ui.confirmRemoveAccount"
  />
</template>

