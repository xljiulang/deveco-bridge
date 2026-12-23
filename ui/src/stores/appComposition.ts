import { onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  activateAccount,
  cancelLogin as cancelLoginApi,
  logout,
  openExternal,
  openHttpTrace,
  openLogsFolder,
  refreshModels,
  removeAccount,
  saveSettings,
  startGateway,
  startLogin,
  stopGateway,
} from "../api";
import { formatError, validatePort } from "../format";
import { useLogsData } from "../composables/useLogsData";
import { useNoticeState } from "../composables/useNoticeState";
import { useQuotaState } from "../composables/useQuotaState";
import { useSessionState } from "../composables/useSessionState";
import type {
  AppSnapshot,
  LogLevelFilter,
} from "../types";

export type AppTab = "connect" | "settings" | "logs" | "about";
export type { LogMode } from "../composables/useLogsData";
export const PROJECT_HOME_URL =
  "https://github.com/xljiulang/deveco-bridge";

export function useAppComposition() {
  const tab = ref<AppTab>("connect");
  const busy = ref(false);
  const {
    snapshot,
    settingsDraft,
    settingsDirty,
    accountConnected,
    gatewayListening,
    ready,
    baseUrl,
    accounts,
    models,
    quotaBucket,
    statusLabel,
    errors,
    applySettingsDraft,
    applySnapshotState,
    refresh,
    dismissError,
  } = useSessionState();
  const {
    error,
    report,
    clear,
    setLoadFailure,
    clearLoadFailure,
    clearAll,
  } = errors;
  const {
    logMode,
    logFilter,
    logs,
    httpTraces,
    filteredLogs,
    runtimeLogsState,
    httpTracesState,
    loadLogs,
    loadHttpTraces,
  } = useLogsData({ setLoadFailure, clearLoadFailure });
  const {
    notice,
    copiedKey,
    clearNotice,
    showNotice,
    markCopied,
    clearTransientFeedback,
    dispose: disposeNotices,
  } = useNoticeState();
  const accountBusy = ref<string | null>(null);
  const pendingRemoval = ref<{ userName: string; displayName: string } | null>(
    null,
  );
  let unlisten: UnlistenFn | undefined;
  let logTimer: number | undefined;
  let quotaTimer: number | undefined;
  const { quotaLoading, quotaState, refreshQuotaQuietly, refreshQuotaNow } =
    useQuotaState({
      snapshot,
      accountConnected,
      quotaBucket,
      clear,
      report,
      showNotice,
    });
  const logLevelOptions: Array<{ value: LogLevelFilter; label: string }> = [
    { value: "all", label: "全部" },
    { value: "info", label: "Info" },
    { value: "warn", label: "Warn" },
    { value: "error", label: "Error" },
  ];
  const httpLogOptions: Array<{ value: "abnormal" | "all"; label: string }> = [
    { value: "abnormal", label: "仅异常" },
    { value: "all", label: "所有请求" },
  ];
  function reportError(message: string) {
    report(message);
  }

  async function run(action: () => Promise<unknown>, success?: string) {
    if (busy.value) return;
    busy.value = true;
    clearAll();
    try {
      await action();
      await refresh();
      if (success) showNotice(success);
    } catch (cause) {
      report(formatError(cause));
      await refresh();
    } finally {
      busy.value = false;
    }
  }

  async function login() {
    await run(
      () => startLogin(),
      "已打开系统浏览器，请完成华为账号登录",
    );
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
    const account = accounts.value.find((item) => item.userName === userName);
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

  async function toggleGateway() {
    await run(
      () => (gatewayListening.value ? stopGateway() : startGateway()),
      gatewayListening.value ? "本地网关已停止" : "本地网关已启动",
    );
  }

  async function updateModels() {
    await run(() => refreshModels(), "模型目录已刷新");
  }

  async function save() {
    const port = Number(settingsDraft.localPort);
    const validation = validatePort(port);
    if (validation) {
      return;
    }
    await run(async () => {
      snapshot.value = await saveSettings({
        ...settingsDraft,
        localPort: port,
      });
      applySettingsDraft(snapshot.value.settings);
    }, "设置已保存");
  }

  async function copyValue(key: string, value: string) {
    try {
      await navigator.clipboard.writeText(value);
      markCopied(key);
    } catch (cause) {
      report(formatError(cause));
    }
  }

  async function openLogs() {
    clearTransientFeedback();
    tab.value = "logs";
    await Promise.all([loadLogs(), loadHttpTraces()]);
  }

  async function openTrace(id: string) {
    try {
      await openHttpTrace(id);
    } catch (cause) {
      report(formatError(cause));
    }
  }

  async function showLogsFolder() {
    try {
      await openLogsFolder();
    } catch (cause) {
      report(formatError(cause));
    }
  }

  async function openUrl(url: string) {
    try {
      await openExternal(url);
    } catch (cause) {
      report(formatError(cause));
    }
  }

  async function openProjectHome() {
    await openUrl(PROJECT_HOME_URL);
  }

  function openConnect() {
    clearTransientFeedback();
    tab.value = "connect";
  }

  function openSettings() {
    clearTransientFeedback();
    tab.value = "settings";
  }

  function openAbout() {
    clearTransientFeedback();
    tab.value = "about";
  }

  function handleVisibilityChange() {
    if (document.visibilityState === "visible") {
      void refreshQuotaQuietly();
    }
  }

  onMounted(async () => {
    await refresh();
    if (accountConnected.value && !quotaBucket.value) {
      void refreshQuotaQuietly();
    }
    await Promise.all([loadLogs(), loadHttpTraces()]);
    unlisten = await listen<AppSnapshot>("app://state", (event) => {
      applySnapshotState(event.payload);
      if (tab.value === "logs") {
        void loadLogs();
        void loadHttpTraces();
      }
    });
    logTimer = window.setInterval(() => {
      if (document.visibilityState === "visible" && tab.value === "logs") {
        if (logMode.value === "runtime") void loadLogs();
        else void loadHttpTraces();
      }
    }, 30_000);
    quotaTimer = window.setInterval(() => {
      void refreshQuotaQuietly();
    }, 60_000);
    document.addEventListener("visibilitychange", handleVisibilityChange);
  });

  onBeforeUnmount(() => {
    unlisten?.();
    disposeNotices();
    if (logTimer) window.clearInterval(logTimer);
    if (quotaTimer) window.clearInterval(quotaTimer);
    document.removeEventListener("visibilitychange", handleVisibilityChange);
  });

  return reactive({
    snapshot,
    tab,
    logMode,
    logFilter,
    busy,
    quotaLoading,
    quotaState,
    accountBusy,
    error,
    notice,
    logs,
    filteredLogs,
    runtimeLogsState,
    httpTraces,
    httpTracesState,
    copiedKey,
    pendingRemoval,
    settingsDraft,
    settingsDirty,
    accountConnected,
    gatewayListening,
    ready,
    baseUrl,
    accounts,
    models,
    quotaBucket,
    statusLabel,
    logLevelOptions,
    httpLogOptions,
    login,
    cancelLogin,
    switchAccount,
    signOut,
    requestRemoveAccount,
    cancelRemoveAccount,
    confirmRemoveAccount,
    toggleGateway,
    updateModels,
    refreshQuotaNow,
    save,
    copyValue,
    loadLogs,
    loadHttpTraces,
    openLogs,
    openTrace,
    showLogsFolder,
    openUrl,
    openProjectHome,
    openConnect,
    openSettings,
    openAbout,
    refresh,
    dismissError,
    reportError,
    clearNotice,
  });
}

export type AppComposition = ReturnType<typeof useAppComposition>;

