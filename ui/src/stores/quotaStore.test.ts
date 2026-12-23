import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createTestSnapshot, createTestStores } from "../test-utils";
import type { AppSnapshot } from "../types";

const mocks = vi.hoisted(() => ({
  refreshQuota: vi.fn(),
}));

vi.mock("../api", () => ({
  activateAccount: vi.fn(),
  cancelLogin: vi.fn(),
  dismissError: vi.fn(),
  getLogs: vi.fn(),
  getSnapshot: vi.fn(),
  listHttpTraces: vi.fn(),
  logout: vi.fn(),
  openExternal: vi.fn(),
  openHttpTrace: vi.fn(),
  openLogsFolder: vi.fn(),
  refreshModels: vi.fn(),
  refreshQuota: mocks.refreshQuota,
  removeAccount: vi.fn(),
  saveSettings: vi.fn(),
  startGateway: vi.fn(),
  startLogin: vi.fn(),
  stopGateway: vi.fn(),
}));

describe("quotaStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.refreshQuota.mockResolvedValue(createTestSnapshot());
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("refreshes every minute while visible and on visibility restore", async () => {
    vi.useFakeTimers();
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot();
    stores.quota.start();

    await vi.advanceTimersByTimeAsync(60_000);
    expect(mocks.refreshQuota).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "hidden",
    });
    await vi.advanceTimersByTimeAsync(60_000);
    expect(mocks.refreshQuota).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
    await Promise.resolve();
    await Promise.resolve();
    expect(mocks.refreshQuota).toHaveBeenCalledTimes(2);
    stores.quota.stop();
  });

  it("shows loading and a notice during a manual quota refresh", async () => {
    let resolveRefresh!: (value: AppSnapshot) => void;
    mocks.refreshQuota.mockImplementationOnce(
      () =>
        new Promise<AppSnapshot>((resolve) => {
          resolveRefresh = resolve;
        }),
    );
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot();

    const pending = stores.quota.refreshQuotaNow();
    expect(stores.quota.quotaState.status).toBe("loading");
    resolveRefresh(createTestSnapshot({ version: "quota-refreshed" }));
    await pending;

    expect(stores.quota.quotaState.status).toBe("success");
    expect(stores.session.snapshot?.version).toBe("quota-refreshed");
    expect(stores.ui.notice).toBe("额度已刷新");
  });

  it("discards a quota response after the active account changes", async () => {
    let resolveRefresh!: (value: AppSnapshot) => void;
    mocks.refreshQuota.mockImplementationOnce(
      () =>
        new Promise<AppSnapshot>((resolve) => {
          resolveRefresh = resolve;
        }),
    );
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot();

    const pending = stores.quota.refreshQuotaNow();
    const bobSnapshot = createTestSnapshot({
      account: {
        state: "connected",
        userName: "bob",
        displayName: "bob",
      },
      version: "bob",
    });
    stores.session.snapshot = bobSnapshot;
    resolveRefresh(createTestSnapshot({ version: "stale-alice" }));
    await pending;

    expect(stores.session.snapshot).toEqual(bobSnapshot);
    expect(stores.quota.quotaState.status).toBe("idle");
    expect(stores.ui.notice).toBeNull();
  });
});
