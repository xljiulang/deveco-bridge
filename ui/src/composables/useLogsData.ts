import { computed, ref } from "vue";
import { getLogs, listHttpTraces } from "../api";
import { formatError } from "../format";
import type {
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

  const filteredLogs = computed(() => {
    const filtered =
      logFilter.value === "all"
        ? logs.value
        : logs.value.filter((entry) => entry.level === logFilter.value);
    return [...filtered].reverse();
  });

  async function loadLogs() {
    try {
      logs.value = await getLogs();
      options.clearLoadFailure("logs");
    } catch (cause) {
      options.setLoadFailure("logs", formatError(cause));
    }
  }

  async function loadHttpTraces() {
    try {
      httpTraces.value = await listHttpTraces();
      options.clearLoadFailure("traces");
    } catch (cause) {
      options.setLoadFailure("traces", formatError(cause));
    }
  }

  return {
    logMode,
    logFilter,
    logs,
    httpTraces,
    filteredLogs,
    loadLogs,
    loadHttpTraces,
  };
}
