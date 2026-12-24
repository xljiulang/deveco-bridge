import { describe, expect, it, vi } from "vitest";
import {
  createTestSnapshot,
  createTestStores,
  mountWithStores,
} from "../test-utils";
import LogsView from "./LogsView.vue";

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

describe("LogsView", () => {
  it("keeps log controls in the toolbar and path actions in their own row", () => {
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot({
      logsPath: "C:\\Users\\demo\\logs",
      httpLogsPath: "C:\\Users\\demo\\logs\\http-trace",
    });
    const wrapper = mountWithStores(LogsView, stores);

    const toolbar = wrapper.get(".log-toolbar");
    expect(toolbar.text()).toContain("运行日志");
    expect(toolbar.text()).toContain("HTTP 记录");
    expect(toolbar.text()).toContain("刷新");
    expect(toolbar.text()).not.toContain("打开目录");

    const pathRow = wrapper.get(".log-path-row");
    expect(pathRow.get(".code-path").text()).toBe("C:\\Users\\demo\\logs");
    expect(pathRow.get(".code-path").attributes("title")).toBe(
      "C:\\Users\\demo\\logs",
    );
    expect(pathRow.get(".log-folder-action").text()).toContain("打开目录");
  });

  it("renders filtered logs and exposes a level selector", async () => {
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot({
      logsPath: "C:\\Users\\demo\\logs",
      httpLogsPath: "C:\\Users\\demo\\logs\\http-trace",
    });
    stores.logs.logMode = "runtime";
    stores.logs.logFilter = "warn";
    mocks.getLogs.mockResolvedValueOnce([
      { time: "1", level: "info", message: "raw only" },
      { time: "2", level: "warn", message: "filtered only" },
    ]);
    await stores.logs.loadLogs();
    const wrapper = mountWithStores(LogsView, stores);

    expect(wrapper.find('[aria-label="日志级别"]').exists()).toBe(true);
    expect(wrapper.text()).toContain("C:\\Users\\demo\\logs");
    expect(wrapper.text()).toContain("filtered only");
    expect(wrapper.get(".log-time").text()).toBe("2");
    expect(wrapper.find(".log-header").exists()).toBe(false);
    expect(wrapper.findAll(".log-row")).toHaveLength(1);
    expect(wrapper.text()).not.toContain("raw only");

    stores.logs.logFilter = "info";
    await wrapper.vm.$nextTick();
    expect(wrapper.text()).toContain("raw only");
    expect(wrapper.text()).not.toContain("filtered only");
  });

  it("shows trace warnings, truncation badges and accessible labels", async () => {
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot({
      logsPath: "logs",
      httpLogsPath: "traces",
      settings: {
        localPort: 11234,
        httpLogFilter: "all",
        launchAtLogin: false,
      },
    });
    stores.logs.logMode = "http";
    mocks.listHttpTraces.mockResolvedValueOnce([
      {
        id: "trace-1",
        startedAt: "2026-12-15T00:00:00",
        method: "POST",
        path: "/v1/chat/completions",
        status: 502,
        elapsedMs: 123,
        protocol: "chat",
        stream: true,
        requestBytes: 100,
        responseBytes: 2048,
        requestTruncated: false,
        responseTruncated: true,
        result: "failed",
      },
    ]);
    await stores.logs.loadHttpTraces();
    const openTrace = vi
      .spyOn(stores.logs, "openTrace")
      .mockResolvedValue(undefined);
    const wrapper = mountWithStores(LogsView, stores);

    expect(wrapper.text()).toContain("请勿直接分享");
    expect(wrapper.text()).toContain("已截断");
    expect(wrapper.text()).toContain("记录所有请求");
    const row = wrapper.get(".http-log-row");
    expect(row.attributes("aria-label")).toContain("状态 502");
    expect(row.attributes("aria-label")).toContain("耗时 123 毫秒");
    expect(row.attributes("aria-label")).toContain("定位 meta.json");
    expect(row.get(".http-log-main small").text()).toBe("12-15 00:00:00");

    await row.trigger("click");
    expect(openTrace).toHaveBeenCalledWith("trace-1");
  });

  it("keeps existing runtime rows visible while a refresh is loading", async () => {
    const stores = createTestStores();
    mocks.getLogs.mockResolvedValueOnce([
      { time: "1", level: "info", message: "kept row" },
    ]);
    await stores.logs.loadLogs();
    let resolveRefresh!: (entries: never[]) => void;
    mocks.getLogs.mockImplementationOnce(
      () =>
        new Promise<never[]>((resolve) => {
          resolveRefresh = resolve;
        }),
    );
    const wrapper = mountWithStores(LogsView, stores);

    const pending = stores.logs.loadLogs();
    await wrapper.vm.$nextTick();

    expect(wrapper.findAll(".log-row")).toHaveLength(1);
    expect(wrapper.text()).toContain("kept row");
    expect(wrapper.text()).not.toContain("正在加载日志");

    resolveRefresh([]);
    await pending;
  });

  it("keeps existing HTTP traces visible while a refresh is loading", async () => {
    const stores = createTestStores();
    stores.logs.logMode = "http";
    mocks.listHttpTraces.mockResolvedValueOnce([
      {
        id: "trace-1",
        startedAt: "2026-12-15T00:00:00",
        method: "POST",
        path: "/v1/chat/completions",
        status: 200,
        elapsedMs: 12,
        protocol: "chat",
        stream: true,
        requestBytes: 10,
        responseBytes: 20,
        requestTruncated: false,
        responseTruncated: false,
        result: "completed",
      },
    ]);
    await stores.logs.loadHttpTraces();
    let resolveRefresh!: (traces: never[]) => void;
    mocks.listHttpTraces.mockImplementationOnce(
      () =>
        new Promise<never[]>((resolve) => {
          resolveRefresh = resolve;
        }),
    );
    const wrapper = mountWithStores(LogsView, stores);

    const pending = stores.logs.loadHttpTraces();
    await wrapper.vm.$nextTick();

    expect(wrapper.findAll(".http-log-row")).toHaveLength(1);
    expect(wrapper.text()).toContain("/v1/chat/completions");
    expect(wrapper.text()).not.toContain("正在加载 HTTP 记录");

    resolveRefresh([]);
    await pending;
  });
});
