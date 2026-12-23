import type { QuotaBucket, Settings } from "./types";

export function formatTokens(value: number): string {
  if (!Number.isFinite(value)) return "--";
  if (value >= 1_000_000) {
    const millions = value / 1_000_000;
    return `${Number.isInteger(millions) ? millions : millions.toFixed(1)}M`;
  }
  if (value >= 1_000) return `${(value / 1_000).toFixed(1)}K`;
  return value.toLocaleString("zh-CN");
}

export function usagePercent(bucket: QuotaBucket | null | undefined): number {
  if (!bucket || bucket.total <= 0) return 0;
  return Math.min(100, Math.max(0, (bucket.used / bucket.total) * 100));
}

export function quotaPeriodLabel(periodHours: number): string {
  if (!Number.isFinite(periodHours) || periodHours <= 0) return "共享额度";
  if (periodHours <= 24) return "今日共享额度";
  if (periodHours <= 168) return "本周共享额度";
  return "本月共享额度";
}

export function formatBytes(value: number): string {
  if (value < 1024) return `${value} B`;
  if (value < 1024 * 1024) return `${(value / 1024).toFixed(1)} KiB`;
  return `${(value / 1024 / 1024).toFixed(1)} MiB`;
}

export function formatContextWindow(value: number): string {
  if (value >= 1024 * 1024) return `${(value / 1024 / 1024).toFixed(1)}M`;
  if (value >= 1024) return `${Math.round(value / 1024)}K`;
  return String(value);
}

export function formatLocalTimestamp(value: string): string {
  if (!/^\d{4}-\d{2}-\d{2}T/.test(value)) return value;
  const date = new Date(value);
  if (Number.isNaN(date.getTime())) return value;
  const pad = (part: number) => String(part).padStart(2, "0");
  return `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}:${pad(date.getSeconds())}`;
}

export function formatError(error: unknown): string {
  if (typeof error === "string") return error;
  if (
    typeof error === "object" &&
    error !== null &&
    "message" in error &&
    typeof error.message === "string"
  ) {
    return error.message;
  }
  return String(error);
}

export function validatePort(value: number): string | null {
  if (!Number.isInteger(value) || value < 1 || value > 65535) {
    return "监听端口必须在 1 到 65535 之间";
  }
  return null;
}

export function settingsEqual(draft: Settings, persisted: Settings): boolean {
  return (
    Number(draft.localPort) === Number(persisted.localPort) &&
    draft.httpLogFilter === persisted.httpLogFilter &&
    draft.launchAtLogin === persisted.launchAtLogin
  );
}
