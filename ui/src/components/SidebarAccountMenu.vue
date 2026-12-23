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
import type { DesktopApp } from "../composables/useDesktopApp";

const props = defineProps<{ app: DesktopApp }>();
const open = ref(false);
const trigger = ref<HTMLButtonElement | null>(null);
const panel = ref<HTMLElement | null>(null);
const panelStyle = ref<Record<string, string>>({});

async function positionPanel() {
  const rect = trigger.value?.getBoundingClientRect();
  if (!rect) return;
  await nextTick();
  const width = Math.max(260, Math.min(320, window.innerWidth - 16));
  const height = panel.value?.offsetHeight || 120;
  const left = Math.max(8, Math.min(rect.left, window.innerWidth - width - 8));
  const above = rect.top - height - 8;
  const below = rect.bottom + 8;
  const top =
    above >= 8
      ? above
      : Math.max(8, Math.min(below, window.innerHeight - height - 8));
  panelStyle.value = {
    left: `${left}px`,
    top: `${top}px`,
    width: `${width}px`,
  };
}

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
  await positionPanel();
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
  if (props.app.busy || props.app.accountBusy !== null) return;
  await props.app.switchAccount(userName);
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
      <div v-if="app.accounts.length === 0" class="account-empty">还没有已保存账号</div>
      <div
        v-for="account in app.accounts"
        :key="account.userName"
        class="saved-account-row"
        :class="{ active: account.active }"
      >
        <button
          class="saved-account-main"
          :disabled="app.busy || app.accountBusy !== null"
          @click="switchSavedAccount(account.userName)"
        >
          <span class="avatar small">
            <LoaderCircle
              v-if="app.accountBusy === account.userName"
              class="spin"
              :size="16"
              aria-hidden="true"
            />
            <template v-else>{{ account.displayName.slice(0, 1).toUpperCase() }}</template>
          </span>
          <span>
            <strong>{{ account.displayName }}</strong>
            <small>{{ account.active ? "当前账号" : "切换账号" }}</small>
          </span>
        </button>
        <button
          class="icon-button"
          :aria-label="`移除 ${account.displayName}`"
          :disabled="app.busy || app.accountBusy !== null"
          @click="removeAccount(() => app.requestRemoveAccount(account.userName))"
        >
          <Trash2 :size="14" />
        </button>
      </div>
      <div class="account-popover-actions">
        <button
          v-if="app.snapshot?.loginInProgress"
          class="secondary"
          :disabled="app.busy"
          @click="runAccountAction(app.cancelLogin)"
        >
          <X :size="15" />取消登录
        </button>
        <button
          v-else
          class="secondary"
          :disabled="app.busy || app.accountBusy !== null"
          @click="runAccountAction(app.login)"
        >
          <Plus :size="15" />添加华为账号
        </button>
        <button
          v-if="app.accountConnected"
          class="secondary"
          :disabled="app.busy || app.accountBusy !== null"
          @click="runAccountAction(app.signOut)"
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
          v-if="app.snapshot?.loginInProgress"
          class="spin"
          :size="18"
          aria-hidden="true"
        />
        <CircleUserRound v-else-if="!app.accountConnected" :size="21" />
        <template v-else>{{ (app.snapshot?.account.displayName || "H").slice(0, 1).toUpperCase() }}</template>
      </span>
      <span class="account-trigger-copy">
        <strong>{{ app.snapshot?.account.displayName || "登录华为账号" }}</strong>
        <small>{{ app.statusLabel }}</small>
      </span>
      <ChevronUp :size="15" :class="{ rotated: open }" />
    </button>
  </div>
</template>
