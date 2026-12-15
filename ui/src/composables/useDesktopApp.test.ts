import { flushPromises, mount } from "@vue/test-utils";
import { defineComponent } from "vue";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  getSnapshot: vi.fn(),
  refreshQuota: vi.fn(),
  getLogs: vi.fn(),
  listHttpTraces: vi.fn(),
  listen: vi.fn(),
}));

vi.mock("../api", () => ({
  activateAccount: vi.fn(),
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

import { useDesktopApp } from "./useDesktopApp";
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
    const app = useDesktopApp();
    return { app };
  },
  template:
    '<div :data-dirty="app.settingsDirty" :data-port="app.settingsDraft.localPort" :data-launch="app.settingsDraft.launchAtLogin"></div>',
});

describe("useDesktopApp", () => {
  beforeEach(() => {
    vi.useFakeTimers();
    vi.clearAllMocks();
    mocks.getSnapshot.mockResolvedValue(snapshot());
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
});
