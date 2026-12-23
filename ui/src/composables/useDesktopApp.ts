import { computed, onBeforeUnmount, onMounted, reactive, ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  activateAccount,
  cancelLogin as cancelLoginApi,
  dismissError as dismissErrorApi,
  getSnapshot,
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
import { formatError, settingsEqual, validatePort } from "../format";
import { useAppErrorState } from "./useAppErrorState";
import { useLogsData } from "./useLogsData";
import { useNoticeState } from "./useNoticeState";
import { useQuotaState } from "./useQuotaState";
import type {
  AppSnapshot,
  LogLevelFilter,
  Settings,
} from "../types";

export type Tab = "connect" | "settings" | "logs" | "about";
export type { LogMode } from "./useLogsData";
export const PROJECT_HOME_URL =
  "https://github.com/xljiulang/deveco-bridge";

export function useDesktopApp() {
  const snapshot = ref<AppSnapshot | null>(null);
  const tab = ref<Tab>("connect");
  const busy = ref(false);
  const {
    error,
    report,
    clear,
    setRefreshFailure,
    applySnapshot,
    setLoadFailure,
    clearLoadFailure,
    clearAll,
  } = useAppErrorState();
  const {
    logMode,
    logFilter,
    logs,
    httpTraces,
    filteredLogs,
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
  const settingsDraft = reactive<Settings>({
    localPort: 11234,
    httpLogFilter: "abnormal",
    launchAtLogin: false,
  });
  let unlisten: UnlistenFn | undefined;
  let logTimer: number | undefined;
  let quotaTimer: number | undefined;
  let settingsHydrated = false;
  let refreshGeneration = 0;

  const accountConnected = computed(
    () => snapshot.value?.account.state === "connected",
  );
  const { quotaLoading, refreshQuotaQuietly, refreshQuotaNow } =
    useQuotaState({
      snapshot,
      accountConnected,
      clear,
      report,
      showNotice,
    });
  const gatewayListening = computed(
    () => snapshot.value?.gateway.listening ?? false,
  );
  const ready = computed(
    () => accountConnected.value && gatewayListening.value,
  );
  const baseUrl = computed(
    () =>
      snapshot.value?.gateway.baseUrl ??
      `http://127.0.0.1:${snapshot.value?.settings.localPort ?? 11234}/v1`,
  );
  const accounts = computed(() => snapshot.value?.accounts ?? []);
  const models = computed(() => snapshot.value?.models ?? []);
  const quotaBucket = computed(
    () =>
      snapshot.value?.quota?.hourly ??
      snapshot.value?.quota?.weekly ??
      snapshot.value?.quota?.monthly ??
      null,
  );
  const settingsDirty = computed(() => {
    const saved = snapshot.value?.settings;
    if (!saved) return false;
    return !settingsEqual(settingsDraft, saved);
  });
  const statusLabel = computed(() => {
    const account = snapshot.value?.account.state;
    if (snapshot.value?.loginInProgress || account === "signingIn") {
      return "等待浏览器授权";
    }
    if (account === "expired") return "登录已过期";
    if (account === "failed") return "登录失败";
    if (account !== "connected") return "未登录";
    if (snapshot.value?.gateway.error) return "网关异常";
    return gatewayListening.value ? "在线" : "网关已停止";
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
  function applySettingsDraft(settings: Settings) {
    settingsDraft.localPort = settings.localPort;
    settingsDraft.httpLogFilter = settings.httpLogFilter;
    settingsDraft.launchAtLogin = settings.launchAtLogin;
  }

  function applySnapshotState(next: AppSnapshot) {
    const shouldSyncDraft = !settingsHydrated || !settingsDirty.value;
    snapshot.value = next;
    if (shouldSyncDraft) {
      applySettingsDraft(next.settings);
      settingsHydrated = true;
    }
    applySnapshot(next.gateway.error ?? next.account.error ?? null);
    refreshGeneration += 1;
  }

  async function refresh() {
    const generation = ++refreshGeneration;
    try {
      const next = await getSnapshot();
      if (generation !== refreshGeneration) return;
      applySnapshotState(next);
    } catch (cause) {
      if (generation !== refreshGeneration) return;
      setRefreshFailure(formatError(cause));
    }
  }

  async function dismissError() {
    refreshGeneration += 1;
    clearAll();
    try {
      applySnapshotState(await dismissErrorApi());
    } catch (cause) {
      report(formatError(cause));
    }
  }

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
    accountBusy,
    error,
    notice,
    logs,
    filteredLogs,
    httpTraces,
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

export type DesktopApp = ReturnType<typeof useDesktopApp>;
