import { describe, expect, it } from "vitest";
import { formatBytes, formatTokens, usagePercent } from "./format";

describe("format helpers", () => {
  it("formats the shared daily token pool", () => {
    expect(formatTokens(500_000_000)).toBe("500M");
    expect(formatTokens(12_500)).toBe("12.5K");
    expect(formatBytes(2048)).toBe("2.0 KiB");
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
  });
});
