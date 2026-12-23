import { flushPromises, mount, shallowMount } from "@vue/test-utils";
import { nextTick } from "vue";
import { describe, expect, it, vi } from "vitest";
import type { AppStores } from "./stores/domainStores";

const captured = vi.hoisted(() => ({
  stores: undefined as unknown,
}));

vi.mock("./stores/createAppStores", async () => {
  const { createTestStores } = await import("./test-utils");
  return {
    createAppStores: () => {
      const stores = createTestStores();
      stores.session.start = vi.fn().mockResolvedValue(undefined);
      stores.logs.start = vi.fn();
      stores.quota.start = vi.fn();
      captured.stores = stores;
      return stores;
    },
  };
});

import App from "./App.vue";

describe("App", () => {
  it("dismisses errors and notices through their domain stores", async () => {
    const wrapper = shallowMount(App);
    const stores = captured.stores as AppStores;
    stores.ui.error = "加载失败";
    stores.ui.notice = "已保存";
    await nextTick();
    const dismissError = vi
      .spyOn(stores.session, "dismissError")
      .mockResolvedValue(undefined);
    const clearNotice = vi.spyOn(stores.ui, "clearNotice");

    await wrapper.get('[aria-label="关闭错误"]').trigger("click");
    expect(dismissError).toHaveBeenCalledOnce();

    await wrapper.get('[aria-label="关闭提示"]').trigger("click");
    expect(clearNotice).toHaveBeenCalledOnce();
    wrapper.unmount();
  });

  it("focuses the removal dialog and closes it with Escape", async () => {
    const wrapper = mount(App, { attachTo: document.body });
    const stores = captured.stores as AppStores;
    stores.account.pendingRemoval = { userName: "alice", displayName: "alice" };
    await nextTick();
    await flushPromises();

    const dialog = document.body.querySelector(".confirm-dialog");
    expect(dialog).not.toBeNull();
    expect(document.activeElement?.textContent).toContain("取消");

    dialog!.dispatchEvent(
      new KeyboardEvent("keydown", { key: "Escape", bubbles: true }),
    );
    await nextTick();
    expect(stores.account.pendingRemoval).toBeNull();

    wrapper.unmount();
  });
});
