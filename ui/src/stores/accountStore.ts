import { reactive, ref } from "vue";
import {
  activateAccount,
  cancelLogin as cancelLoginApi,
  logout,
  removeAccount,
  startLogin,
} from "../api";
import { formatError } from "../format";
import type { createSessionStore } from "./sessionStore";
import type { createUiStore } from "./uiStore";

type UiStore = ReturnType<typeof createUiStore>;
type SessionStore = ReturnType<typeof createSessionStore>;

export function createAccountStore(ui: UiStore, session: SessionStore) {
  const busy = ref(false);
  const accountBusy = ref<string | null>(null);
  const pendingRemoval = ref<{ userName: string; displayName: string } | null>(
    null,
  );

  async function run(action: () => Promise<unknown>, success?: string) {
    if (busy.value) return;
    busy.value = true;
    ui.errors.clearAll();
    try {
      await action();
      if (success) ui.showNotice(success);
    } catch (cause) {
      ui.reportError(formatError(cause));
    } finally {
      busy.value = false;
    }
  }

  async function login() {
    await run(() => startLogin(), "已打开系统浏览器，请完成华为账号登录");
  }

  async function cancelLogin() {
    await run(() => cancelLoginApi(), "已取消登录");
  }

  async function switchAccount(userName: string) {
    if (busy.value || accountBusy.value) return;
    accountBusy.value = userName;
    try {
      await run(() => activateAccount(userName), "账号已切换");
    } finally {
      accountBusy.value = null;
    }
  }

  async function signOut() {
    await run(() => logout(), "已退出当前账号");
  }

  function requestRemoveAccount(userName: string) {
    const account = session.accounts.find(
      (item) => item.userName === userName,
    );
    pendingRemoval.value = {
      userName,
      displayName: account?.displayName || userName,
    };
  }

  function cancelRemoveAccount() {
    pendingRemoval.value = null;
  }

  async function confirmRemoveAccount() {
    const pending = pendingRemoval.value;
    if (!pending) return;
    pendingRemoval.value = null;
    await run(() => removeAccount(pending.userName), "账号已从本机移除");
  }

  return reactive({
    busy,
    accountBusy,
    pendingRemoval,
    login,
    cancelLogin,
    switchAccount,
    signOut,
    requestRemoveAccount,
    cancelRemoveAccount,
    confirmRemoveAccount,
  });
}
