import { mountWithAppProps as mount } from "../test-utils";
import { describe, expect, it, vi } from "vitest";
import LogsView from "./LogsView.vue";

describe("LogsView", () => {
  it("renders filtered logs and exposes a level selector", () => {
    const wrapper = mount(LogsView, {
      props: {
        app: {
          logMode: "runtime",
          logFilter: "all",
          logLevelOptions: [
            { value: "all", label: "全部" },
            { value: "info", label: "Info" },
            { value: "warn", label: "Warn" },
            { value: "error", label: "Error" },
          ],
          logs: [
            { time: "1", level: "info", message: "raw only" },
            { time: "2", level: "info", message: "filtered only" },
          ],
          filteredLogs: [
            {
              time: "2026-12-19T19:16:44.713130600",
              level: "warn",
              message: "filtered only",
            },
          ],
          snapshot: {
            logsPath: "C:\\Users\\demo\\logs",
            httpLogsPath: "C:\\Users\\demo\\logs\\http-trace",
            settings: { httpLogFilter: "abnormal" },
          },
          httpTraces: [],
          showLogsFolder: vi.fn(),
          loadLogs: vi.fn(),
          loadHttpTraces: vi.fn(),
        } as never,
      },
    });

    expect(wrapper.find('[aria-label="日志级别"]').exists()).toBe(true);
    expect(wrapper.text()).toContain("C:\\Users\\demo\\logs");
    expect(wrapper.text()).toContain("filtered only");
    expect(wrapper.get(".log-time").text()).toBe("12-19 19:16:44");
    expect(wrapper.get(".log-time").attributes("title")).toBe(
      "2026-12-19T19:16:44.713130600",
    );
    expect(wrapper.get(".log-header").text()).toContain("消息");
    expect(wrapper.text()).not.toContain("raw only");
  });

  it("shows trace warnings, truncation badges and accessible labels", async () => {
    const wrapper = mount(LogsView, {
      props: {
        app: {
          logMode: "http",
          logFilter: "all",
          logLevelOptions: [],
          filteredLogs: [],
          snapshot: {
            logsPath: "logs",
            httpLogsPath: "traces",
            settings: { httpLogFilter: "all" },
          },
          httpTraces: [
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
          ],
          showLogsFolder: vi.fn(),
          loadLogs: vi.fn(),
          loadHttpTraces: vi.fn(),
          openTrace: vi.fn(),
        } as never,
      },
    });

    expect(wrapper.text()).toContain("请勿直接分享");
    expect(wrapper.text()).toContain("已截断");
    expect(wrapper.text()).toContain("记录所有请求");
    const row = wrapper.get(".http-log-row");
    expect(row.attributes("aria-label")).toContain("状态 502");
    expect(row.attributes("aria-label")).toContain("耗时 123 毫秒");
    expect(row.get(".http-log-main small").text()).toBe("12-15 00:00:00");
  });
});
