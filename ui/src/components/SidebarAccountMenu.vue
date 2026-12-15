<script setup lang="ts">
import { ChevronUp, CircleUserRound, LogOut, Plus, Trash2 } from "@lucide/vue";
import { nextTick, onBeforeUnmount, onMounted, ref } from "vue";
import type { DesktopApp } from "../composables/useDesktopApp";

defineProps<{ app: DesktopApp }>();
const open = ref(false);
const root = ref<HTMLElement | null>(null);
const trigger = ref<HTMLButtonElement | null>(null);

async function close(returnFocus = false) {
  if (!open.value) return;
  open.value = false;
  if (returnFocus) {
    await nextTick();
    trigger.value?.focus();
  }
}

function toggle() {
  open.value = !open.value;
}

async function runAccountAction(action: () => Promise<unknown> | unknown) {
  open.value = false;
  await action();
  await nextTick();
  trigger.value?.focus();
}

function removeAccount(action: () => void) {
  open.value = false;
  action();
}

function handleDocumentPointerDown(event: PointerEvent) {
  if (
    open.value &&
    root.value &&
    event.target instanceof Node &&
    !root.value.contains(event.target)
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

onMounted(() => {
  document.addEventListener("pointerdown", handleDocumentPointerDown);
  document.addEventListener("keydown", handleDocumentKeyDown);
});

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", handleDocumentPointerDown);
  document.removeEventListener("keydown", handleDocumentKeyDown);
});
</script>

<template>
  <div ref="root" class="account-menu">
    <section v-if="open" class="account-popover" aria-label="账号菜单">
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
          @click="runAccountAction(() => app.switchAccount(account.userName))"
        >
          <span class="avatar small">{{ account.displayName.slice(0, 1).toUpperCase() }}</span>
          <span>
            <strong>{{ account.displayName }}</strong>
            <small>{{ account.active ? "当前账号" : "切换账号" }}</small>
          </span>
        </button>
        <button
          class="icon-button"
          :aria-label="`移除 ${account.displayName}`"
          @click="removeAccount(() => app.requestRemoveAccount(account.userName))"
        >
          <Trash2 :size="14" />
        </button>
      </div>
      <div class="account-popover-actions">
        <button class="secondary" :disabled="app.busy" @click="runAccountAction(app.login)">
          <Plus :size="15" />添加华为账号
        </button>
        <button v-if="app.accountConnected" class="secondary" :disabled="app.busy" @click="runAccountAction(app.signOut)">
          <LogOut :size="15" />退出当前账号
        </button>
      </div>
    </section>

    <button
      ref="trigger"
      class="account-trigger"
      type="button"
      aria-haspopup="true"
      :aria-expanded="open"
      @click="toggle"
    >
      <span class="avatar">
        <CircleUserRound v-if="!app.accountConnected" :size="21" />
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
