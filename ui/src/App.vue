<script setup lang="ts">
import { AlertTriangle, CheckCircle2, X } from "@lucide/vue";
import AppSidebar from "./components/AppSidebar.vue";
import AppContextMenu from "./components/AppContextMenu.vue";
import ConnectView from "./components/ConnectView.vue";
import SettingsView from "./components/SettingsView.vue";
import LogsView from "./components/LogsView.vue";
import AboutView from "./components/AboutView.vue";
import { useDesktopApp } from "./composables/useDesktopApp";

const app = useDesktopApp();
</script>

<template>
  <AppContextMenu />
  <div class="shell">
    <AppSidebar :app="app" />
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

      <ConnectView v-if="app.tab === 'connect'" :app="app" />
      <SettingsView v-else-if="app.tab === 'settings'" :app="app" />
      <LogsView v-else-if="app.tab === 'logs'" :app="app" />
      <AboutView v-else :app="app" />
    </main>
  </div>

  <Teleport to="body">
    <div v-if="app.pendingRemoval" class="confirm-backdrop" @click.self="app.cancelRemoveAccount">
      <section
        class="confirm-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="remove-account-title"
      >
        <span class="card-label">移除账号</span>
        <h2 id="remove-account-title">从本机移除 {{ app.pendingRemoval.displayName }}？</h2>
        <p>保存的华为登录凭据会从本机删除，之后需要重新登录。</p>
        <div class="confirm-actions">
          <button class="secondary" :disabled="app.busy" @click="app.cancelRemoveAccount">取消</button>
          <button class="danger" :disabled="app.busy" @click="app.confirmRemoveAccount">移除账号</button>
        </div>
      </section>
    </div>
  </Teleport>
</template>
