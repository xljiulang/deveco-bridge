import { reactive } from "vue";
import { useQuotaState } from "../composables/useQuotaState";
import type { createSessionStore } from "./sessionStore";
import type { createUiStore } from "./uiStore";

type UiStore = ReturnType<typeof createUiStore>;
type SessionStore = ReturnType<typeof createSessionStore>;

export function createQuotaStore(ui: UiStore, session: SessionStore) {
  const quota = useQuotaState({
    snapshot: () => session.snapshot,
    setSnapshot: (value) => {
      session.snapshot = value;
    },
    accountConnected: () => session.accountConnected,
    quotaBucket: () => session.quotaBucket,
    clear: ui.errors.clear,
    report: ui.reportError,
    showNotice: ui.showNotice,
  });
  let quotaTimer: number | undefined;

  function handleVisibilityChange() {
    if (document.visibilityState === "visible") {
      void quota.refreshQuotaQuietly();
    }
  }

  function start() {
    stop();
    quotaTimer = window.setInterval(() => {
      void quota.refreshQuotaQuietly();
    }, 60_000);
    document.addEventListener("visibilitychange", handleVisibilityChange);
  }

  function stop() {
    if (quotaTimer !== undefined) window.clearInterval(quotaTimer);
    quotaTimer = undefined;
    document.removeEventListener("visibilitychange", handleVisibilityChange);
  }

  return reactive({
    quotaState: quota.quotaState,
    loadQuota: quota.loadQuota,
    refreshQuotaQuietly: quota.refreshQuotaQuietly,
    refreshQuotaNow: quota.refreshQuotaNow,
    start,
    stop,
  });
}
