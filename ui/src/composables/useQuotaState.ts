import { computed, ref } from "vue";
import { refreshQuota } from "../api";
import { formatError } from "../format";
import type { AppSnapshot, AsyncState, AsyncStatus, QuotaBucket } from "../types";

export function useQuotaState(options: {
  snapshot: () => AppSnapshot | null;
  setSnapshot: (value: AppSnapshot) => void;
  accountConnected: () => boolean;
  quotaBucket: () => QuotaBucket | null;
  clear: () => void;
  report: (message: string) => void;
  showNotice: (message: string) => void;
}) {
  const quotaLoading = ref(false);
  const quotaStatus = ref<AsyncStatus>("idle");
  const quotaError = ref<string | null>(null);
  const quotaState = computed<AsyncState<QuotaBucket | null>>(() => ({
    status: quotaStatus.value,
    data: options.quotaBucket(),
    error: quotaError.value,
  }));

  async function loadQuota(quiet: boolean) {
    if (
      quotaLoading.value ||
      !options.accountConnected() ||
      (quiet && document.visibilityState !== "visible")
    ) {
      return;
    }
    quotaLoading.value = true;
    quotaStatus.value = "loading";
    quotaError.value = null;
    if (!quiet) options.clear();
    const requestedUserName = options.snapshot()?.account.userName ?? null;
    const isCurrentRequest = () =>
      options.accountConnected() &&
      (options.snapshot()?.account.userName ?? null) === requestedUserName;
    try {
      const next = await refreshQuota();
      if (!isCurrentRequest()) {
        quotaStatus.value = "idle";
        return;
      }
      options.setSnapshot(next);
      quotaStatus.value = "success";
      if (!quiet) options.showNotice("额度已刷新");
    } catch (cause) {
      if (!isCurrentRequest()) {
        quotaStatus.value = "idle";
        return;
      }
      quotaError.value = formatError(cause);
      quotaStatus.value = "error";
      if (!quiet) options.report(quotaError.value);
    } finally {
      quotaLoading.value = false;
    }
  }

  async function refreshQuotaQuietly() {
    await loadQuota(true);
  }

  async function refreshQuotaNow() {
    await loadQuota(false);
  }

  return {
    quotaLoading,
    quotaState,
    loadQuota,
    refreshQuotaQuietly,
    refreshQuotaNow,
  };
}
