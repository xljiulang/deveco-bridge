import { mountWithAppProps as mount } from "../test-utils";
import { describe, expect, it, vi } from "vitest";
import ConnectView from "./ConnectView.vue";

function app(signedIn: boolean) {
  return {
    snapshot: {
      account: {
        state: signedIn ? "connected" : "signedOut",
        displayName: signedIn ? "alice" : null,
        userName: signedIn ? "alice" : null,
      },
      accounts: [],
      gateway: {
        listening: signedIn,
        port: 11234,
        baseUrl: signedIn ? "http://127.0.0.1:11234/v1" : null,
        error: null,
      },
      settings: { localPort: 11234, httpLogFilter: "abnormal", launchAtLogin: false },
      version: "0.1.0",
      logsPath: "logs",
      httpLogsPath: "http-traces",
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
          }
        : null,
      loginInProgress: false,
    },
    accountConnected: signedIn,
    gatewayListening: signedIn,
    ready: signedIn,
    statusLabel: signedIn ? "在线" : "未登录",
    baseUrl: "http://127.0.0.1:11234/v1",
    models: signedIn
      ? [
          {
            id: "DeepSeek-V4.1-Flash-1017",
            displayName: "DeepSeek V4.1 Flash",
            contextWindow: 131072,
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
    quotaBucket: signedIn
      ? {
          enabled: true,
          periodHours: 24,
          total: 500000000,
          used: 1000,
          remaining: 499999000,
        }
      : null,
    busy: false,
    quotaLoading: false,
    copiedKey: null,
    pipelineSteps: [],
    login: () => undefined,
    cancelLogin: () => undefined,
    toggleGateway: () => undefined,
    updateQuota: () => undefined,
    updateModels: () => undefined,
    refreshQuotaNow: () => undefined,
    copyValue: () => undefined,
  };
}

describe("ConnectView", () => {
  it("offers independent Huawei login when signed out", () => {
    const wrapper = mount(ConnectView, { props: { app: app(false) as never } });
    expect(wrapper.text()).toContain("登录华为账号");
    expect(wrapper.text()).toContain("不会读取或修改 DevEco Code");
  });

  it("shows the local endpoint, quota and model catalog when ready", () => {
    const wrapper = mount(ConnectView, { props: { app: app(true) as never } });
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

  it("embeds the endpoint copy action in the endpoint box", async () => {
    const copyValue = vi.fn();
    const ready = app(true);
    ready.copyValue = copyValue;
    const wrapper = mount(ConnectView, { props: { app: ready as never } });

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
    const ready = app(true);
    ready.quotaBucket = null as never;
    const refreshQuotaNow = vi.fn();
    ready.refreshQuotaNow = refreshQuotaNow;
    const wrapper = mount(ConnectView, { props: { app: ready as never } });

    expect(wrapper.text()).toContain("尚未读取额度信息");
    expect(wrapper.text()).toContain("重新读取额度");
    await wrapper.get(".quota-refresh").trigger("click");
    expect(refreshQuotaNow).toHaveBeenCalledTimes(1);
  });

  it("shows a loading state while quota is being read", () => {
    const ready = app(true);
    ready.quotaBucket = null as never;
    ready.quotaLoading = true;
    const wrapper = mount(ConnectView, { props: { app: ready as never } });

    expect(wrapper.text()).toContain("正在读取额度");
    expect(wrapper.get(".quota-refresh").attributes("disabled")).toBeDefined();
  });

  it("offers cancel while waiting for browser authorization", async () => {
    const signedOut = app(false);
    signedOut.snapshot.loginInProgress = true;
    const cancelLogin = vi.fn();
    signedOut.cancelLogin = cancelLogin;
    const wrapper = mount(ConnectView, {
      props: { app: signedOut as never },
    });

    expect(wrapper.text()).toContain("正在等待浏览器授权");
    const cancel = wrapper
      .findAll("button")
      .find((button) => button.text().includes("取消登录"));
    expect(cancel).toBeTruthy();
    await cancel!.trigger("click");
    expect(cancelLogin).toHaveBeenCalledOnce();
  });
});
