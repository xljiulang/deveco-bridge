import { flushPromises, mount } from "@vue/test-utils";
import { defineComponent } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  getSnapshot: vi.fn(),
  dismissError: vi.fn(),
  cancelLogin: vi.fn(),
  refreshQuota: vi.fn(),
  getLogs: vi.fn(),
  listHttpTraces: vi.fn(),
  listen: vi.fn(),
}));

vi.mock("../api", () => ({
  activateAccount: vi.fn(),
  cancelLogin: mocks.cancelLogin,
  dismissError: mocks.dismissError,
  getLogs: mocks.getLogs,
  getSnapshot: mocks.getSnapshot,
  listHttpTraces: mocks.listHttpTraces,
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

vi.mock("@tauri-apps/api/event", () => ({
  listen: mocks.listen,
}));

import { useAppComposition } from "../stores/appComposition";
import type { AppSnapshot } from "../types";

function snapshot(overrides: Partial<AppSnapshot> = {}): AppSnapshot {
  return {
    account: {
      state: "connected",
      userName: "alice",
      displayName: "alice",
    },
    accounts: [],
    gateway: {
      listening: true,
      port: 11234,
      baseUrl: "http://127.0.0.1:11234/v1",
    },
    settings: {
      localPort: 11234,
      httpLogFilter: "abnormal",
      launchAtLogin: true,
    },
    version: "0.1.0",
    logsPath: "logs",
    httpLogsPath: "traces",
    models: [],
    quota: {
      hourly: {
        enabled: true,
        periodHours: 24,
        total: 100,
        used: 10,
        remaining: 90,
      },
      fetchedAt: 1,
    },
    loginInProgress: false,
    ...overrides,
  };
}

const Harness = defineComponent({
  setup() {
    const app = useAppComposition();
    return { app };
  },
  template:
    '<div :data-dirty="app.settingsDirty" :data-port="app.settingsDraft.localPort" :data-launch="app.settingsDraft.launchAtLogin"></div>',
});

describe("useAppComposition", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    mocks.getSnapshot.mockResolvedValue(snapshot());
    mocks.dismissError.mockResolvedValue(snapshot());
    mocks.cancelLogin.mockResolvedValue(snapshot());
    mocks.refreshQuota.mockResolvedValue(snapshot());
    mocks.getLogs.mockResolvedValue([]);
    mocks.listHttpTraces.mockResolvedValue([]);
    mocks.listen.mockResolvedValue(() => undefined);
    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
  });

  afterEach(() => {
    vi.useRealTimers();
  });

  it("hydrates saved settings before deciding whether the form is dirty", async () => {
    const wrapper = mount(Harness);
    await flushPromises();

    expect(wrapper.attributes("data-launch")).toBe("true");
    expect(wrapper.attributes("data-dirty")).toBe("false");
    wrapper.unmount();
  });

  it("applies complete app state events without re-fetching", async () => {
    let handler: ((event: { payload: AppSnapshot }) => void) | undefined;
    mocks.listen.mockImplementationOnce(
      (_event: string, callback: (event: { payload: AppSnapshot }) => void) => {
        handler = callback;
        return Promise.resolve(() => undefined);
      },
    );
    const wrapper = mount(Harness);
    await flushPromises();
    handler?.({ payload: snapshot({ version: "pushed" }) });
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    expect(app.snapshot?.version).toBe("pushed");
    expect(mocks.getSnapshot).toHaveBeenCalledTimes(1);
    wrapper.unmount();
  });

  it("refreshes quota every minute while visible and refreshes on visibility restore", async () => {
    const wrapper = mount(Harness);
    await flushPromises();
    expect(mocks.refreshQuota).not.toHaveBeenCalled();

    await vi.advanceTimersByTimeAsync(60_000);
    await flushPromises();
    expect(mocks.refreshQuota).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "hidden",
    });
    await vi.advanceTimersByTimeAsync(60_000);
    await flushPromises();
    expect(mocks.refreshQuota).toHaveBeenCalledTimes(1);

    Object.defineProperty(document, "visibilityState", {
      configurable: true,
      value: "visible",
    });
    document.dispatchEvent(new Event("visibilitychange"));
    await flushPromises();
    expect(mocks.refreshQuota).toHaveBeenCalledTimes(2);
    wrapper.unmount();
  });

  it("refreshes quota manually with a visible loading state", async () => {
    let resolveRefresh!: (value: AppSnapshot) => void;
    mocks.refreshQuota.mockImplementationOnce(
      () =>
        new Promise<AppSnapshot>((resolve) => {
          resolveRefresh = resolve;
        }),
    );
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    const pending = app.refreshQuotaNow();
    expect(app.quotaLoading).toBe(true);
    resolveRefresh(snapshot({ version: "quota-refreshed" }));
    await pending;
    await flushPromises();

    expect(app.quotaLoading).toBe(false);
    expect(app.snapshot?.version).toBe("quota-refreshed");
    expect(app.notice).toBe("额度已刷新");
    wrapper.unmount();
  });

  it("filters runtime logs by level in reverse order", async () => {
    mocks.getLogs.mockResolvedValueOnce([
      { time: "1", level: "info", message: "old info" },
      { time: "2", level: "warn", message: "old warn" },
      { time: "3", level: "error", message: "old error" },
      { time: "4", level: "info", message: "new info" },
    ]);

    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    expect(app.logFilter).toBe("all");
    expect(app.filteredLogs.map((entry) => entry.message)).toEqual([
      "new info",
      "old error",
      "old warn",
      "old info",
    ]);

    app.logFilter = "info";
    expect(app.filteredLogs.map((entry) => entry.message)).toEqual([
      "new info",
      "old info",
    ]);

    wrapper.unmount();
  });

  it("ignores stale snapshot responses", async () => {
    let resolveFirst!: (value: AppSnapshot) => void;
    let resolveSecond!: (value: AppSnapshot) => void;
    mocks.getSnapshot
      .mockResolvedValueOnce(snapshot())
      .mockImplementationOnce(
        () => new Promise<AppSnapshot>((resolve) => (resolveFirst = resolve)),
      )
      .mockImplementationOnce(
        () => new Promise<AppSnapshot>((resolve) => (resolveSecond = resolve)),
      );

    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    const first = app.refresh();
    const second = app.refresh();
    resolveSecond(snapshot({ version: "new" }));
    await second;
    resolveFirst(snapshot({ version: "old" }));
    await first;

    expect(app.snapshot?.version).toBe("new");
    wrapper.unmount();
  });

  it("clears a snapshot error when the backend recovers", async () => {
    mocks.getSnapshot.mockResolvedValueOnce(
      snapshot({
        account: {
          state: "connected",
          userName: "alice",
          displayName: "alice",
          error: "华为登录已失效，请重新登录",
        },
      }),
    );
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    expect(app.error).toBe("华为登录已失效，请重新登录");
    await app.refresh();

    expect(app.error).toBeNull();
    wrapper.unmount();
  });

  it("clears a snapshot request error after a later successful refresh", async () => {
    mocks.getSnapshot.mockRejectedValueOnce(new Error("IPC 失败"));
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    expect(app.error).toBe("IPC 失败");
    await app.refresh();
    expect(app.error).toBeNull();
    wrapper.unmount();
  });

  it("keeps a local error when a later snapshot has no backend error", async () => {
    mocks.getSnapshot.mockResolvedValueOnce(
      snapshot({
        account: {
          state: "connected",
          userName: "alice",
          displayName: "alice",
          error: "旧的后端错误",
        },
      }),
    );
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    app.error = "监听端口必须在 1 到 65535 之间";
    await app.refresh();

    expect(app.error).toBe("监听端口必须在 1 到 65535 之间");
    wrapper.unmount();
  });

  it("surfaces component errors without treating them as snapshot state", async () => {
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    app.reportError("复制失败，请检查剪贴板权限");
    await app.refresh();

    expect(app.error).toBe("复制失败，请检查剪贴板权限");
    wrapper.unmount();
  });

  it("clears a log loading error after a later successful refresh", async () => {
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    mocks.getLogs.mockRejectedValueOnce(new Error("日志读取失败"));
    await app.loadLogs();
    expect(app.error).toBe("日志读取失败");

    await app.loadLogs();
    expect(app.error).toBeNull();
    wrapper.unmount();
  });

  it("cancels browser login and reports the outcome", async () => {
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    await app.cancelLogin();

    expect(mocks.cancelLogin).toHaveBeenCalledOnce();
    expect(app.notice).toBe("已取消登录");
    wrapper.unmount();
  });

  it("dismisses backend errors through the command", async () => {
    const wrapper = mount(Harness);
    await flushPromises();
    const app = (wrapper.vm as unknown as { app: ReturnType<typeof useAppComposition> }).app;

    app.error = "persistent error";
    await app.dismissError();

    expect(mocks.dismissError).toHaveBeenCalledOnce();
    expect(app.error).toBeNull();
    wrapper.unmount();
  });
});

