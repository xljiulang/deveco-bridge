import { computed, ref } from "vue";
import { getLogs, listHttpTraces } from "../api";
import { formatError } from "../format";
import type {
  AsyncState,
  AsyncStatus,
  HttpTraceSummary,
  LogEntry,
  LogLevelFilter,
} from "../types";

export type LogMode = "runtime" | "http";

export function useLogsData(options: {
  setLoadFailure: (source: "logs" | "traces", message: string) => void;
  clearLoadFailure: (source: "logs" | "traces") => void;
}) {
  const logMode = ref<LogMode>("runtime");
  const logFilter = ref<LogLevelFilter>("all");
  const logs = ref<LogEntry[]>([]);
  const httpTraces = ref<HttpTraceSummary[]>([]);
  const runtimeLogsStatus = ref<AsyncStatus>("idle");
  const httpTracesStatus = ref<AsyncStatus>("idle");
  const runtimeLogsError = ref<string | null>(null);
  const httpTracesError = ref<string | null>(null);

  const filteredLogs = computed(() => {
    const filtered =
      logFilter.value === "all"
        ? logs.value
        : logs.value.filter((entry) => entry.level === logFilter.value);
    return [...filtered].reverse();
  });
  const runtimeLogsState = computed<AsyncState<LogEntry[]>>(() => ({
    status: runtimeLogsStatus.value,
    data: logs.value,
    error: runtimeLogsError.value,
  }));
  const httpTracesState = computed<AsyncState<HttpTraceSummary[]>>(() => ({
    status: httpTracesStatus.value,
    data: httpTraces.value,
    error: httpTracesError.value,
  }));

  async function loadLogs() {
    if (runtimeLogsStatus.value === "loading") return;
    runtimeLogsStatus.value = "loading";
    runtimeLogsError.value = null;
    try {
      logs.value = await getLogs();
      runtimeLogsStatus.value = "success";
      options.clearLoadFailure("logs");
    } catch (cause) {
      runtimeLogsError.value = formatError(cause);
      runtimeLogsStatus.value = "error";
      options.setLoadFailure("logs", runtimeLogsError.value);
    }
  }

  async function loadHttpTraces() {
    if (httpTracesStatus.value === "loading") return;
    httpTracesStatus.value = "loading";
    httpTracesError.value = null;
    try {
      httpTraces.value = await listHttpTraces();
      httpTracesStatus.value = "success";
      options.clearLoadFailure("traces");
    } catch (cause) {
      httpTracesError.value = formatError(cause);
      httpTracesStatus.value = "error";
      options.setLoadFailure("traces", httpTracesError.value);
    }
  }

  return {
    logMode,
    logFilter,
    logs,
    httpTraces,
    filteredLogs,
    runtimeLogsState,
    httpTracesState,
    loadLogs,
    loadHttpTraces,
  };
}
