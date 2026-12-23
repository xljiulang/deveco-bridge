import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  createTestSnapshot,
  createTestStores,
  mountWithStores,
} from "../test-utils";
import type { AppSnapshot } from "../types";
import ConnectView from "./ConnectView.vue";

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

function stores(signedIn: boolean) {
  const result = createTestStores();
  result.session.snapshot = createTestSnapshot({
    account: {
      state: signedIn ? "connected" : "signedOut",
      displayName: signedIn ? "alice" : null,
      userName: signedIn ? "alice" : null,
    },
    gateway: {
      listening: signedIn,
      port: 11234,
      baseUrl: signedIn ? "http://127.0.0.1:11234/v1" : null,
      error: null,
    },
    models: signedIn
      ? [
          {
            id: "DeepSeek-V4.1-Flash-1017",
            displayName: "DeepSeek V4.1 Flash",
            contextWindow: 131072,
            maxOutputTokens: 8192,
            inputModalities: ["text"],
            supportsTools: true,
            supportsStreaming: true,
            supportsReasoning: true,
          },
          {
            id: "GLM-5.3",
            displayName: "GLM-5.3",
            contextWindow: 65536,
            maxOutputTokens: 4096,
            inputModalities: ["text"],
            supportsTools: true,
            supportsStreaming: true,
            supportsReasoning: false,
          },
        ]
      : [],
    quota: signedIn
      ? {
          hourly: {
            enabled: true,
            periodHours: 24,
            total: 500000000,
            used: 1000,
            remaining: 499999000,
          },
          fetchedAt: 1,
        }
      : null,
  });
  return result;
}

describe("ConnectView", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.refreshQuota.mockResolvedValue(createTestSnapshot());
  });

  it("offers independent Huawei login when signed out", () => {
    const wrapper = mountWithStores(ConnectView, stores(false));
    expect(wrapper.text()).toContain("登录华为账号");
    expect(wrapper.text()).toContain("不会读取或修改 DevEco Code");
  });

  it("shows the local endpoint, quota and model catalog when ready", () => {
    const wrapper = mountWithStores(ConnectView, stores(true));
    expect(wrapper.text()).toContain("http://127.0.0.1:11234/v1");
    expect(wrapper.text()).toContain("DeepSeek-V4.1-Flash-1017");
    expect(wrapper.text()).toContain("今日共享额度");
    expect(wrapper.text()).toContain("任意填写或留空");
    expect(wrapper.text()).toContain("客户端 API Key 可任意填写或留空");
    expect(wrapper.text()).not.toContain("网关只监听 127.0.0.1");
    expect(wrapper.text()).not.toContain("刷新额度");
    expect(wrapper.text()).not.toContain("连接流程");
    const glm = wrapper.findAll(".model-item")[1];
    expect(glm.text().match(/GLM-5\.3/g)?.length).toBe(1);
    expect(wrapper.get(".progress-track span").attributes("style")).toContain(
      "min-width: 2px",
    );
  });

  it("labels the account independently from the stopped gateway", () => {
    const ready = stores(true);
    ready.session.snapshot = {
      ...ready.session.snapshot!,
      gateway: {
        listening: false,
        port: 11234,
        baseUrl: "http://127.0.0.1:11234/v1",
        error: null,
      },
    };
    const wrapper = mountWithStores(ConnectView, ready);

    expect(wrapper.get(".account-card .badge").text()).toBe("已登录");
    expect(wrapper.text()).toContain("未监听");
    expect(wrapper.text()).not.toContain("代理在线");
  });

  it("embeds the endpoint copy action in the endpoint box", async () => {
    const ready = stores(true);
    const copyValue = vi
      .spyOn(ready.ui, "copyValue")
      .mockResolvedValue(undefined);
    const wrapper = mountWithStores(ConnectView, ready);

    const endpoint = wrapper.get(".endpoint-url");
    expect(endpoint.get("code").text()).toBe("http://127.0.0.1:11234/v1");
    const copy = endpoint.get("button");
    expect(copy.text()).toContain("复制地址");

    await copy.trigger("click");
    expect(copyValue).toHaveBeenCalledWith(
      "endpoint",
      "http://127.0.0.1:11234/v1",
    );

    const hint = wrapper.get(".hint-box");
    expect(endpoint.element.contains(hint.element)).toBe(false);
  });

  it("shows an actionable empty quota state and manual refresh", async () => {
    const ready = stores(true);
    ready.session.snapshot = {
      ...ready.session.snapshot!,
      quota: null,
    };
    const refreshQuotaNow = vi
      .spyOn(ready.quota, "refreshQuotaNow")
      .mockResolvedValue(undefined);
    const wrapper = mountWithStores(ConnectView, ready);

    expect(wrapper.text()).toContain("尚未读取额度信息");
    expect(wrapper.text()).toContain("重新读取额度");
    await wrapper.get(".quota-refresh").trigger("click");
    expect(refreshQuotaNow).toHaveBeenCalledTimes(1);
  });

  it("shows a loading state while quota is being read", async () => {
    const ready = stores(true);
    ready.session.snapshot = {
      ...ready.session.snapshot!,
      quota: null,
    };
    let resolveRefresh!: (value: AppSnapshot) => void;
    mocks.refreshQuota.mockImplementationOnce(
      () =>
        new Promise<AppSnapshot>((resolve) => {
          resolveRefresh = resolve;
        }),
    );
    const wrapper = mountWithStores(ConnectView, ready);
    const refresh = ready.quota.refreshQuotaNow();
    await wrapper.vm.$nextTick();

    expect(wrapper.text()).toContain("正在读取额度");
    expect(wrapper.get(".quota-refresh").attributes("disabled")).toBeDefined();
    resolveRefresh(createTestSnapshot());
    await refresh;
  });

  it("offers cancel while waiting for browser authorization", async () => {
    const signedOut = stores(false);
    signedOut.session.snapshot = {
      ...signedOut.session.snapshot!,
      loginInProgress: true,
    } satisfies AppSnapshot;
    const cancelLogin = vi
      .spyOn(signedOut.account, "cancelLogin")
      .mockResolvedValue(undefined);
    const wrapper = mountWithStores(ConnectView, signedOut);

    expect(wrapper.text()).toContain("正在等待浏览器授权");
    const cancel = wrapper
      .findAll("button")
      .find((button) => button.text().includes("取消登录"));
    expect(cancel).toBeTruthy();
    await cancel!.trigger("click");
    expect(cancelLogin).toHaveBeenCalledOnce();
  });
});
