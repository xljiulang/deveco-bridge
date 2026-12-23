import { ref, type ComputedRef, type Ref } from "vue";
import { refreshQuota } from "../api";
import { formatError } from "../format";
import type { AppSnapshot } from "../types";

export function useQuotaState(options: {
  snapshot: Ref<AppSnapshot | null>;
  accountConnected: ComputedRef<boolean>;
  clear: () => void;
  report: (message: string) => void;
  showNotice: (message: string) => void;
}) {
  const quotaLoading = ref(false);

  async function loadQuota(quiet: boolean) {
    if (
      quotaLoading.value ||
      !options.accountConnected.value ||
      (quiet && document.visibilityState !== "visible")
    ) {
      return;
    }
    quotaLoading.value = true;
    if (!quiet) options.clear();
    try {
      const next = await refreshQuota();
      if (options.accountConnected.value) options.snapshot.value = next;
      if (!quiet) options.showNotice("额度已刷新");
    } catch (cause) {
      if (!quiet) options.report(formatError(cause));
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

  return { quotaLoading, loadQuota, refreshQuotaQuietly, refreshQuotaNow };
}
