import { mount } from "@vue/test-utils";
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
            { time: "2", level: "info", message: "filtered only" },
          ],
          httpTraces: [],
          showLogsFolder: vi.fn(),
          loadLogs: vi.fn(),
          loadHttpTraces: vi.fn(),
        } as never,
      },
    });

    expect(wrapper.find('[aria-label="日志级别"]').exists()).toBe(true);
    expect(wrapper.text()).toContain("filtered only");
    expect(wrapper.text()).not.toContain("raw only");
  });
});
