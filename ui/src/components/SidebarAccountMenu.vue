<script setup lang="ts">
import { ChevronUp, CircleUserRound, LogOut, Plus, Trash2 } from "@lucide/vue";
import { ref } from "vue";
import type { DesktopApp } from "../composables/useDesktopApp";

defineProps<{ app: DesktopApp }>();
const open = ref(false);
</script>

<template>
  <div class="account-menu">
    <button v-if="open" class="account-popover" type="button" @click="open = false">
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
          @click.stop="app.switchAccount(account.userName)"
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
          @click.stop="app.requestRemoveAccount(account.userName)"
        >
          <Trash2 :size="14" />
        </button>
      </div>
      <div class="account-popover-actions">
        <button class="secondary" :disabled="app.busy" @click.stop="app.login">
          <Plus :size="15" />登录另一个华为账号
        </button>
        <button v-if="app.accountConnected" class="secondary" :disabled="app.busy" @click.stop="app.signOut">
          <LogOut :size="15" />退出当前账号
        </button>
      </div>
    </button>

    <button class="account-trigger" type="button" @click="open = !open">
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
