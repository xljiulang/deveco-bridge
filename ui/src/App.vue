<script setup lang="ts">
import { AlertTriangle, CheckCircle2, X } from "@lucide/vue";
import { nextTick, ref, watch } from "vue";
import AppSidebar from "./components/AppSidebar.vue";
import AppContextMenu from "./components/AppContextMenu.vue";
import ConnectView from "./components/ConnectView.vue";
import SettingsView from "./components/SettingsView.vue";
import LogsView from "./components/LogsView.vue";
import AboutView from "./components/AboutView.vue";
import { useDesktopApp } from "./composables/useDesktopApp";

const app = useDesktopApp();
const confirmDialog = ref<HTMLElement | null>(null);
let previousFocus: HTMLElement | null = null;

function focusableElements(): HTMLElement[] {
  if (!confirmDialog.value) return [];
  return Array.from(
    confirmDialog.value.querySelectorAll<HTMLElement>(
      'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])',
    ),
  );
}

function onDialogKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.preventDefault();
    app.cancelRemoveAccount();
    return;
  }
  if (event.key !== "Tab") return;
  const items = focusableElements();
  if (items.length === 0) {
    event.preventDefault();
    confirmDialog.value?.focus();
    return;
  }
  const first = items[0];
  const last = items[items.length - 1];
  if (event.shiftKey && (document.activeElement === first || document.activeElement === confirmDialog.value)) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}

watch(
  () => app.pendingRemoval,
  async (pending, previous) => {
    if (pending && !previous) {
      const active = document.activeElement;
      previousFocus =
        active instanceof HTMLElement && active !== document.body ? active : null;
      await nextTick();
      const preferred =
        confirmDialog.value?.querySelector<HTMLElement>("[data-autofocus]") ??
        focusableElements()[0] ??
        confirmDialog.value;
      preferred?.focus();
    } else if (!pending && previous) {
      await nextTick();
      const target =
        previousFocus && document.contains(previousFocus)
          ? previousFocus
          : document.querySelector<HTMLElement>(".account-trigger");
      target?.focus();
      previousFocus = null;
    }
  },
  { immediate: true },
);
</script>

<template>
  <AppContextMenu @error="app.reportError" />
  <div
    class="shell"
    :inert="Boolean(app.pendingRemoval)"
    :aria-hidden="app.pendingRemoval ? 'true' : undefined"
  >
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
        ref="confirmDialog"
        class="confirm-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="remove-account-title"
        aria-describedby="remove-account-description"
        tabindex="-1"
        @keydown="onDialogKeydown"
      >
        <span class="card-label">移除账号</span>
        <h2 id="remove-account-title">从本机移除 {{ app.pendingRemoval.displayName }}？</h2>
        <p id="remove-account-description">保存的华为登录凭据会从本机删除，之后需要重新登录。</p>
        <div class="confirm-actions">
          <button data-autofocus class="secondary" :disabled="app.busy" @click="app.cancelRemoveAccount">取消</button>
          <button class="danger" :disabled="app.busy" @click="app.confirmRemoveAccount">移除账号</button>
        </div>
      </section>
    </div>
  </Teleport>
</template>
