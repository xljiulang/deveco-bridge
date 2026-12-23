import { computed, reactive, ref } from "vue";
import { dismissError as dismissErrorApi, getSnapshot } from "../api";
import { formatError, settingsEqual } from "../format";
import type { AppSnapshot, Settings } from "../types";
import { useAppErrorState } from "./useAppErrorState";

interface SessionErrorState {
  report: (message: string) => void;
  clear: () => void;
  setRefreshFailure: (message: string) => void;
  applySnapshot: (message: string | null) => void;
  clearAll: () => void;
}

export function useSessionState(
  errors: SessionErrorState = useAppErrorState(),
) {
  const snapshot = ref<AppSnapshot | null>(null);
  const settingsDraft = reactive<Settings>({
    localPort: 11234,
    httpLogFilter: "abnormal",
    launchAtLogin: false,
  });
  let settingsHydrated = false;
  let refreshGeneration = 0;

  const accountConnected = computed(
    () => snapshot.value?.account.state === "connected",
  );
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
    errors.applySnapshot(next.gateway.error ?? next.account.error ?? null);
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
      errors.setRefreshFailure(formatError(cause));
    }
  }

  async function dismissError() {
    const generation = ++refreshGeneration;
    errors.clearAll();
    try {
      const next = await dismissErrorApi();
      if (generation !== refreshGeneration) return;
      applySnapshotState(next);
    } catch (cause) {
      if (generation !== refreshGeneration) return;
      errors.report(formatError(cause));
    }
  }

  return {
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
    applySettingsDraft,
    applySnapshotState,
    refresh,
    dismissError,
  };
}
