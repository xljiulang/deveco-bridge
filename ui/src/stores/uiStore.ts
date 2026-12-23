import { reactive, ref } from "vue";
import { openExternal } from "../api";
import { useAppErrorState } from "../composables/useAppErrorState";
import { useNoticeState } from "../composables/useNoticeState";
import { formatError } from "../format";

export type AppTab = "connect" | "settings" | "logs" | "about";
export const PROJECT_HOME_URL =
  "https://github.com/xljiulang/deveco-bridge";

export function createUiStore() {
  const tab = ref<AppTab>("connect");
  const errors = useAppErrorState();
  const notices = useNoticeState();

  function reportError(message: string) {
    errors.report(message);
  }

  function clearTransientFeedback() {
    notices.clearTransientFeedback();
  }

  function navigate(next: AppTab) {
    clearTransientFeedback();
    tab.value = next;
  }

  async function copyValue(key: string, value: string) {
    try {
      await navigator.clipboard.writeText(value);
      notices.markCopied(key);
    } catch (cause) {
      reportError(formatError(cause));
    }
  }

  async function openUrl(url: string) {
    try {
      await openExternal(url);
    } catch (cause) {
      reportError(formatError(cause));
    }
  }

  async function openProjectHome() {
    await openUrl(PROJECT_HOME_URL);
  }

  return reactive({
    tab,
    error: errors.error,
    notice: notices.notice,
    copiedKey: notices.copiedKey,
    errors,
    reportError,
    clearNotice: notices.clearNotice,
    showNotice: notices.showNotice,
    clearTransientFeedback,
    dispose: notices.dispose,
    copyValue,
    openUrl,
    openProjectHome,
    openConnect: () => navigate("connect"),
    openSettings: () => navigate("settings"),
    openLogs: () => navigate("logs"),
    openAbout: () => navigate("about"),
  });
}
