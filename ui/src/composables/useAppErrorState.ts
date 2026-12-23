import { ref } from "vue";

type LoadSource = "logs" | "traces";

export function useAppErrorState() {
  const error = ref<string | null>(null);
  const sourceErrors: Record<"snapshot" | "refresh" | LoadSource, string | null> = {
    snapshot: null,
    refresh: null,
    logs: null,
    traces: null,
  };

  function report(message: string) {
    error.value = message;
  }

  function clear() {
    error.value = null;
  }

  function setRefreshFailure(message: string) {
    sourceErrors.refresh = message;
    error.value = message;
  }

  function applySnapshot(next: string | null) {
    if (sourceErrors.refresh && error.value === sourceErrors.refresh) {
      error.value = next;
    }
    sourceErrors.refresh = null;
    if (sourceErrors.snapshot && error.value === sourceErrors.snapshot) {
      error.value = next;
    } else if (next) {
      error.value = next;
    }
    sourceErrors.snapshot = next;
  }

  function setLoadFailure(source: LoadSource, message: string) {
    sourceErrors[source] = message;
    error.value = message;
  }

  function clearLoadFailure(source: LoadSource) {
    if (sourceErrors[source] && error.value === sourceErrors[source]) {
      error.value = null;
    }
    sourceErrors[source] = null;
  }

  function clearAll() {
    sourceErrors.snapshot = null;
    sourceErrors.refresh = null;
    sourceErrors.logs = null;
    sourceErrors.traces = null;
    error.value = null;
  }

  return {
    error,
    report,
    clear,
    setRefreshFailure,
    applySnapshot,
    setLoadFailure,
    clearLoadFailure,
    clearAll,
  };
}
