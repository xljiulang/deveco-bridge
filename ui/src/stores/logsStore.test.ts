import { flushPromises } from "@vue/test-utils";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { createTestStores } from "../test-utils";

const mocks = vi.hoisted(() => ({
  getLogs: vi.fn(),
  listHttpTraces: vi.fn(),
}));

vi.mock("../api", () => ({
  activateAccount: vi.fn(),
  cancelLogin: vi.fn(),
  dismissError: vi.fn(),
  getLogs: mocks.getLogs,
  getSnapshot: vi.fn(),
  listHttpTraces: mocks.listHttpTraces,
  logout: vi.fn(),
  openExternal: vi.fn(),
  openHttpTrace: vi.fn(),
  openLogsFolder: vi.fn(),
  refreshModels: vi.fn(),
  refreshQuota: vi.fn(),
  removeAccount: vi.fn(),
  saveSettings: vi.fn(),
  startGateway: vi.fn(),
  startLogin: vi.fn(),
  stopGateway: vi.fn(),
}));

describe("logsStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getLogs.mockResolvedValue([]);
    mocks.listHttpTraces.mockResolvedValue([]);
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("filters runtime logs by level in reverse order", async () => {
    mocks.getLogs.mockResolvedValueOnce([
      { time: "1", level: "info", message: "old info" },
      { time: "2", level: "warn", message: "old warn" },
      { time: "3", level: "error", message: "old error" },
      { time: "4", level: "info", message: "new info" },
    ]);
    const stores = createTestStores();

    await stores.logs.loadLogs();

    expect(stores.logs.filteredLogs.map((entry) => entry.message)).toEqual([
      "new info",
      "old error",
      "old warn",
      "old info",
    ]);
    stores.logs.logFilter = "info";
    expect(stores.logs.filteredLogs.map((entry) => entry.message)).toEqual([
      "new info",
      "old info",
    ]);
  });

  it("clears a log loading error after a later successful refresh", async () => {
    mocks.getLogs
      .mockRejectedValueOnce(new Error("日志读取失败"))
      .mockResolvedValueOnce([]);
    const stores = createTestStores();

    await stores.logs.loadLogs();
    expect(stores.ui.error).toBe("日志读取失败");
    await stores.logs.loadLogs();
    expect(stores.ui.error).toBeNull();
  });

  it("loads both log datasets when the logs page becomes active", async () => {
    const stores = createTestStores();
    stores.logs.start();
    expect(mocks.getLogs).not.toHaveBeenCalled();

    stores.ui.openLogs();
    await flushPromises();

    expect(mocks.getLogs).toHaveBeenCalledOnce();
    expect(mocks.listHttpTraces).toHaveBeenCalledOnce();
    stores.logs.stop();
  });

  it("polls runtime logs every five seconds while the logs page is active", async () => {
    vi.useFakeTimers();
    const stores = createTestStores();
    stores.ui.openLogs();
    stores.logs.start();
    await flushPromises();
    vi.clearAllMocks();

    await vi.advanceTimersByTimeAsync(5_000);
    expect(mocks.getLogs).toHaveBeenCalledOnce();
    expect(mocks.listHttpTraces).not.toHaveBeenCalled();

    stores.ui.openSettings();
    vi.clearAllMocks();
    await vi.advanceTimersByTimeAsync(5_000);
    expect(mocks.getLogs).not.toHaveBeenCalled();
    stores.logs.stop();
  });

  it("polls HTTP traces every thirty seconds and stops while hidden or stopped", async () => {
    vi.useFakeTimers();
    const stores = createTestStores();
    stores.ui.openLogs();
    stores.logs.start();
    await flushPromises();
    stores.logs.logMode = "http";
    vi.clearAllMocks();

    await vi.advanceTimersByTimeAsync(29_999);
    expect(mocks.listHttpTraces).not.toHaveBeenCalled();
    await vi.advanceTimersByTimeAsync(1);
    expect(mocks.listHttpTraces).toHaveBeenCalledOnce();

    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "hidden",
    });
    await vi.advanceTimersByTimeAsync(30_000);
    expect(mocks.listHttpTraces).toHaveBeenCalledOnce();

    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
    await vi.advanceTimersByTimeAsync(30_000);
    expect(mocks.listHttpTraces).toHaveBeenCalledTimes(2);

    stores.logs.stop();
    await vi.advanceTimersByTimeAsync(30_000);
    expect(mocks.listHttpTraces).toHaveBeenCalledTimes(2);
  });

  it("does not overlap log requests while one is still loading", async () => {
    let resolveLogs!: (entries: never[]) => void;
    const stores = createTestStores();
    mocks.getLogs.mockImplementationOnce(
      () =>
        new Promise<never[]>((resolve) => {
          resolveLogs = resolve;
        }),
    );

    const first = stores.logs.loadLogs();
    const second = stores.logs.loadLogs();
    expect(mocks.getLogs).toHaveBeenCalledOnce();
    resolveLogs([]);
    await Promise.all([first, second]);
  });

  it("clears the corresponding source error when traces load successfully", async () => {
    mocks.listHttpTraces
      .mockRejectedValueOnce(new Error("Trace 读取失败"))
      .mockResolvedValueOnce([]);
    const stores = createTestStores();

    await stores.logs.loadHttpTraces();
    expect(stores.ui.error).toBe("Trace 读取失败");
    await stores.logs.loadHttpTraces();
    expect(stores.ui.error).toBeNull();
  });
});
