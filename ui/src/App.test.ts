import { flushPromises, mount, shallowMount } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  app: {
    tab: "connect",
    error: "加载失败",
    notice: "已保存",
    pendingRemoval: null as { userName: string; displayName: string } | null,
    accounts: [],
    snapshot: null,
    busy: false,
    ready: false,
    statusLabel: "未登录",
    accountConnected: false,
    baseUrl: "",
    dismissError: vi.fn(),
    reportError: vi.fn(),
    clearNotice: vi.fn(),
    cancelRemoveAccount: vi.fn(),
    confirmRemoveAccount: vi.fn(),
    login: vi.fn(),
    switchAccount: vi.fn(),
    signOut: vi.fn(),
    requestRemoveAccount: vi.fn(),
    openConnect: vi.fn(),
    openSettings: vi.fn(),
    openLogs: vi.fn(),
    openAbout: vi.fn(),
  },
}));

vi.mock("./stores/createAppStores", () => ({
  createAppStores: () => ({
    ui: mocks.app,
    session: mocks.app,
    account: mocks.app,
    logs: mocks.app,
    quota: mocks.app,
  }),
}));

import App from "./App.vue";

describe("App", () => {
  it("dismisses errors and notices through the desktop app API", async () => {
    const wrapper = shallowMount(App);

    await wrapper.get('[aria-label="关闭错误"]').trigger("click");
    expect(mocks.app.dismissError).toHaveBeenCalledOnce();

    await wrapper.get('[aria-label="关闭提示"]').trigger("click");
    expect(mocks.app.clearNotice).toHaveBeenCalledOnce();
    wrapper.unmount();
  });

  it("focuses the removal dialog and closes it with Escape", async () => {
    mocks.app.pendingRemoval = { userName: "alice", displayName: "alice" };
    const wrapper = mount(App, { attachTo: document.body });
    await flushPromises();

    const dialog = document.body.querySelector(".confirm-dialog");
    expect(dialog).not.toBeNull();
    expect(document.activeElement?.textContent).toContain("取消");

    dialog!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    expect(mocks.app.cancelRemoveAccount).toHaveBeenCalledOnce();

    mocks.app.pendingRemoval = null;
    wrapper.unmount();
  });
});

