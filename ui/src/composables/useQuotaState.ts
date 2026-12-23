import { computed, ref, type ComputedRef, type Ref } from "vue";
import { refreshQuota } from "../api";
import { formatError } from "../format";
import type { AppSnapshot, AsyncState, AsyncStatus, QuotaBucket } from "../types";

export function useQuotaState(options: {
  snapshot: Ref<AppSnapshot | null>;
  accountConnected: ComputedRef<boolean>;
  quotaBucket: ComputedRef<QuotaBucket | null>;
  clear: () => void;
  report: (message: string) => void;
  showNotice: (message: string) => void;
}) {
  const quotaLoading = ref(false);
  const quotaStatus = ref<AsyncStatus>("idle");
  const quotaError = ref<string | null>(null);
  const quotaState = computed<AsyncState<QuotaBucket | null>>(() => ({
    status: quotaStatus.value,
    data: options.quotaBucket.value,
    error: quotaError.value,
  }));

  async function loadQuota(quiet: boolean) {
    if (
      quotaLoading.value ||
      !options.accountConnected.value ||
      (quiet && document.visibilityState !== "visible")
    ) {
      return;
    }
    quotaLoading.value = true;
    quotaStatus.value = "loading";
    quotaError.value = null;
    if (!quiet) options.clear();
    try {
      const next = await refreshQuota();
      if (options.accountConnected.value) options.snapshot.value = next;
      quotaStatus.value = "success";
      if (!quiet) options.showNotice("额度已刷新");
    } catch (cause) {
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
