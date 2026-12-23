<script setup lang="ts">
import {
  ChevronUp,
  CircleUserRound,
  LoaderCircle,
  LogOut,
  Plus,
  Trash2,
  X,
} from "@lucide/vue";
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import { useFloatingPanel } from "../composables/useFloatingPanel";
import { useAccountStore, useSessionStore } from "../stores/domainStores";

const session = useSessionStore();
const account = useAccountStore();
const open = ref(false);
const trigger = ref<HTMLButtonElement | null>(null);
const panel = ref<HTMLElement | null>(null);
const { style: panelStyle, position: positionPanel } = useFloatingPanel({
  trigger,
  panel,
  preferredWidth: () => Math.max(260, Math.min(320, window.innerWidth - 16)),
  estimateHeight: () => 120,
  gap: 8,
  preferAbove: true,
});

async function close(returnFocus = false) {
  if (!open.value) return;
  open.value = false;
  if (returnFocus) {
    await nextTick();
    trigger.value?.focus();
  }
}

async function toggle() {
  if (open.value) {
    await close(true);
    return;
  }
  open.value = true;
  positionPanel();
  await nextTick();
  positionPanel();
  panel.value
    ?.querySelector<HTMLButtonElement>(
      ".saved-account-main:not(:disabled), .account-popover-actions button:not(:disabled)",
    )
    ?.focus();
}

async function runAccountAction(action: () => Promise<unknown> | unknown) {
  open.value = false;
  await action();
  await nextTick();
  trigger.value?.focus();
}

async function switchSavedAccount(userName: string) {
  if (account.busy || account.accountBusy !== null) return;
  await account.switchAccount(userName);
  await nextTick();
  open.value = false;
  trigger.value?.focus();
}

function removeAccount(action: () => void) {
  open.value = false;
  action();
}

function handleDocumentPointerDown(event: PointerEvent) {
  if (
    open.value &&
    event.target instanceof Node &&
    !trigger.value?.contains(event.target) &&
    !panel.value?.contains(event.target)
  ) {
    void close();
  }
}

function handleDocumentKeyDown(event: KeyboardEvent) {
  if (event.key === "Escape" && open.value) {
    event.preventDefault();
    void close(true);
  }
}

function handleViewportChange() {
  if (open.value) void positionPanel();
}

onMounted(() => {
  document.addEventListener("pointerdown", handleDocumentPointerDown);
  document.addEventListener("keydown", handleDocumentKeyDown);
  window.addEventListener("resize", handleViewportChange);
  window.addEventListener("scroll", handleViewportChange, true);
});

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", handleDocumentPointerDown);
  document.removeEventListener("keydown", handleDocumentKeyDown);
  window.removeEventListener("resize", handleViewportChange);
  window.removeEventListener("scroll", handleViewportChange, true);
});
</script>

<template>
  <div class="account-menu">
    <Teleport to="body">
      <section
        v-if="open"
        ref="panel"
        class="account-popover"
        role="dialog"
        aria-label="账号菜单"
        :style="panelStyle"
      >
      <div v-if="session.accounts.length === 0" class="account-empty">还没有已保存账号</div>
      <div
        v-for="savedAccount in session.accounts"
        :key="savedAccount.userName"
        class="saved-account-row"
        :class="{ active: savedAccount.active }"
      >
        <button
          class="saved-account-main"
          :disabled="account.busy || account.accountBusy !== null"
          @click="switchSavedAccount(savedAccount.userName)"
        >
          <span class="avatar small">
            <LoaderCircle
              v-if="account.accountBusy === savedAccount.userName"
              class="spin"
              :size="16"
              aria-hidden="true"
            />
            <template v-else>{{ savedAccount.displayName.slice(0, 1).toUpperCase() }}</template>
          </span>
          <span>
            <strong>{{ savedAccount.displayName }}</strong>
            <small>{{ savedAccount.active ? "当前账号" : "切换账号" }}</small>
          </span>
        </button>
        <button
          class="icon-button"
          :aria-label="`移除 ${savedAccount.displayName}`"
          :disabled="account.busy || account.accountBusy !== null"
          @click="removeAccount(() => account.requestRemoveAccount(savedAccount.userName))"
        >
          <Trash2 :size="14" />
        </button>
      </div>
      <div class="account-popover-actions">
        <button
          v-if="session.snapshot?.loginInProgress"
          class="secondary"
          :disabled="account.busy"
          @click="runAccountAction(account.cancelLogin)"
        >
          <X :size="15" />取消登录
        </button>
        <button
          v-else
          class="secondary"
          :disabled="account.busy || account.accountBusy !== null"
          @click="runAccountAction(account.login)"
        >
          <Plus :size="15" />添加华为账号
        </button>
        <button
          v-if="session.accountConnected"
          class="secondary"
          :disabled="account.busy || account.accountBusy !== null"
          @click="runAccountAction(account.signOut)"
        >
          <LogOut :size="15" />退出当前账号
        </button>
      </div>
      </section>
    </Teleport>

    <button
      ref="trigger"
      class="account-trigger"
      type="button"
      aria-haspopup="true"
      :aria-expanded="open"
      @click="toggle"
    >
      <span class="avatar">
        <LoaderCircle
          v-if="session.snapshot?.loginInProgress"
          class="spin"
          :size="18"
          aria-hidden="true"
        />
        <CircleUserRound v-else-if="!session.accountConnected" :size="21" />
        <template v-else>{{ (session.snapshot?.account.displayName || "H").slice(0, 1).toUpperCase() }}</template>
      </span>
      <span class="account-trigger-copy">
        <strong>{{ session.snapshot?.account.displayName || "登录华为账号" }}</strong>
        <small>{{ session.statusLabel }}</small>
      </span>
      <ChevronUp :size="15" :class="{ rotated: open }" />
    </button>
  </div>
</template>
