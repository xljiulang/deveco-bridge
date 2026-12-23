import { beforeEach, describe, expect, it, vi } from "vitest";
import { createUiStore, PROJECT_HOME_URL } from "./uiStore";

const mocks = vi.hoisted(() => ({
  openExternal: vi.fn(),
}));

vi.mock("../api", () => ({
  activateAccount: vi.fn(),
  cancelLogin: vi.fn(),
  dismissError: vi.fn(),
  getLogs: vi.fn(),
  getSnapshot: vi.fn(),
  listHttpTraces: vi.fn(),
  logout: vi.fn(),
  openExternal: mocks.openExternal,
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

describe("uiStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.openExternal.mockResolvedValue(undefined);
  });

  it("owns page navigation and transient feedback", () => {
    const ui = createUiStore();
    ui.showNotice("已保存");

    ui.openSettings();

    expect(ui.tab).toBe("settings");
    expect(ui.notice).toBeNull();
  });

  it("marks a copied value and reports clipboard failures", async () => {
    const writeText = vi.fn().mockResolvedValue(undefined);
    Object.defineProperty(navigator, "clipboard", {
      configurable: true,
      value: { writeText },
    });
    const ui = createUiStore();

    await ui.copyValue("endpoint", "http://127.0.0.1:11234/v1");
    expect(writeText).toHaveBeenCalledWith("http://127.0.0.1:11234/v1");
    expect(ui.copiedKey).toBe("endpoint");

    writeText.mockRejectedValueOnce(new Error("剪贴板不可用"));
    await ui.copyValue("model", "GLM-5.3");
    expect(ui.error).toBe("剪贴板不可用");
  });

  it("opens the project home through the system browser", async () => {
    const ui = createUiStore();

    await ui.openProjectHome();

    expect(mocks.openExternal).toHaveBeenCalledWith(PROJECT_HOME_URL);
  });

  it("keeps remaining and local errors when one async source recovers", () => {
    const ui = createUiStore();
    ui.errors.setLoadFailure("logs", "日志读取失败");
    ui.errors.setLoadFailure("traces", "Trace 读取失败");

    ui.errors.clearLoadFailure("traces");
    expect(ui.error).toBe("日志读取失败");

    ui.reportError("剪贴板不可用");
    ui.errors.clearLoadFailure("logs");
    expect(ui.error).toBe("剪贴板不可用");
  });
});
