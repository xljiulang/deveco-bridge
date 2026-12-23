import { reactive, watch, type WatchStopHandle } from "vue";
import { openHttpTrace, openLogsFolder } from "../api";
import { useLogsData } from "../composables/useLogsData";
import { formatError } from "../format";
import type { LogLevelFilter } from "../types";
import type { createSessionStore } from "./sessionStore";
import type { createUiStore } from "./uiStore";

type UiStore = ReturnType<typeof createUiStore>;
type SessionStore = ReturnType<typeof createSessionStore>;

export function createLogsStore(ui: UiStore, session: SessionStore) {
  const data = useLogsData({
    setLoadFailure: ui.errors.setLoadFailure,
    clearLoadFailure: ui.errors.clearLoadFailure,
  });
  const logLevelOptions: Array<{ value: LogLevelFilter; label: string }> = [
    { value: "all", label: "全部" },
    { value: "info", label: "Info" },
    { value: "warn", label: "Warn" },
    { value: "error", label: "Error" },
  ];
  let logTimer: number | undefined;
  let traceTimer: number | undefined;
  let stopTabWatch: WatchStopHandle | undefined;

  async function loadAll() {
    await Promise.all([data.loadLogs(), data.loadHttpTraces()]);
  }

  async function openTrace(id: string) {
    try {
      await openHttpTrace(id);
    } catch (cause) {
      ui.reportError(formatError(cause));
    }
  }

  async function showLogsFolder() {
    try {
      await openLogsFolder();
    } catch (cause) {
      ui.reportError(formatError(cause));
    }
  }

  function start() {
    stop();
    stopTabWatch = watch(
      () => ui.tab,
      (tab) => {
        if (tab === "logs") void loadAll();
      },
      { immediate: true },
    );
    logTimer = window.setInterval(() => {
      if (
        document.visibilityState === "visible" &&
        ui.tab === "logs" &&
        data.logMode.value === "runtime"
      ) {
        void data.loadLogs();
      }
    }, 5_000);
    traceTimer = window.setInterval(() => {
      if (
        document.visibilityState === "visible" &&
        ui.tab === "logs" &&
        data.logMode.value === "http"
      ) {
        void data.loadHttpTraces();
      }
    }, 30_000);
  }

  function stop() {
    stopTabWatch?.();
    stopTabWatch = undefined;
    if (logTimer !== undefined) window.clearInterval(logTimer);
    logTimer = undefined;
    if (traceTimer !== undefined) window.clearInterval(traceTimer);
    traceTimer = undefined;
  }

  async function reloadForState() {
    if (ui.tab === "logs") await loadAll();
  }

  return reactive({
    ...data,
    get snapshot() {
      return session.snapshot;
    },
    logLevelOptions,
    loadAll,
    openTrace,
    showLogsFolder,
    start,
    stop,
    reloadForState,
  });
}
