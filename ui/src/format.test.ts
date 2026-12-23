import { describe, expect, it } from "vitest";
import {
  formatBytes,
  formatLocalTimestamp,
  formatTokens,
  quotaPeriodLabel,
  settingsEqual,
  usagePercent,
  validatePort,
} from "./format";

describe("format helpers", () => {
  it("formats the shared daily token pool", () => {
    expect(formatTokens(500_000_000)).toBe("500M");
    expect(formatTokens(12_500)).toBe("12.5K");
    expect(formatBytes(2048)).toBe("2.0 KiB");
  });

  it("formats RFC3339 timestamps for log rows and keeps invalid values", () => {
    expect(
      formatLocalTimestamp("2026-12-19T19:16:44.713130600"),
    ).toBe("12-19 19:16:44");
    expect(formatLocalTimestamp("1")).toBe("1");
    expect(formatLocalTimestamp("not-a-date")).toBe("not-a-date");
  });

  it("calculates a bounded quota progress", () => {
    expect(
      usagePercent({
        enabled: true,
        periodHours: 24,
        total: 500_000_000,
        used: 303_926,
        remaining: 499_696_074,
      }),
    ).toBeCloseTo(0.0607852, 5);
    expect(quotaPeriodLabel(24)).toBe("今日共享额度");
    expect(quotaPeriodLabel(168)).toBe("本周共享额度");
    expect(quotaPeriodLabel(720)).toBe("本月共享额度");
  });

  it("validates gateway ports", () => {
    expect(validatePort(11234)).toBeNull();
    expect(validatePort(0)).toContain("1 到 65535");
    expect(validatePort(70000)).toContain("1 到 65535");
  });

  it("compares persisted settings with the draft", () => {
    const saved = {
      localPort: 11234,
      httpLogFilter: "abnormal" as const,
      launchAtLogin: false,
    };
    expect(settingsEqual({ ...saved }, saved)).toBe(true);
    expect(settingsEqual({ ...saved, localPort: 11235 }, saved)).toBe(false);
  });
});
