import { ref } from "vue";

type LoadSource = "logs" | "traces";
type ErrorSource = "snapshot" | "refresh" | LoadSource;

export function useAppErrorState() {
  const error = ref<string | null>(null);
  const sourceErrors: Record<ErrorSource, string | null> = {
    snapshot: null,
    refresh: null,
    logs: null,
    traces: null,
  };

  function firstSourceError() {
    return (
      sourceErrors.snapshot ??
      sourceErrors.refresh ??
      sourceErrors.logs ??
      sourceErrors.traces ??
      null
    );
  }

  function report(message: string) {
    error.value = message;
  }

  function clear() {
    clearAll();
  }

  function setRefreshFailure(message: string) {
    sourceErrors.refresh = message;
    error.value = message;
  }

  function applySnapshot(next: string | null) {
    const previousRefresh = sourceErrors.refresh;
    const previousSnapshot = sourceErrors.snapshot;
    sourceErrors.refresh = null;
    sourceErrors.snapshot = next;
    if (previousRefresh && error.value === previousRefresh) {
      error.value = firstSourceError();
    } else if (previousSnapshot && error.value === previousSnapshot) {
      error.value = firstSourceError();
    } else if (next) {
      error.value = next;
    }
  }

  function setLoadFailure(source: LoadSource, message: string) {
    sourceErrors[source] = message;
    error.value = message;
  }

  function clearLoadFailure(source: LoadSource) {
    const previous = sourceErrors[source];
    sourceErrors[source] = null;
    if (previous && error.value === previous) {
      error.value = firstSourceError();
    }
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
