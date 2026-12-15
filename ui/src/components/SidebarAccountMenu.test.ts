import { mount } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
import SidebarAccountMenu from "./SidebarAccountMenu.vue";

describe("SidebarAccountMenu", () => {
  it("uses a non-interactive popup container and closes after account actions", async () => {
    const signOut = vi.fn().mockResolvedValue(undefined);
    const wrapper = mount(SidebarAccountMenu, {
      attachTo: document.body,
      props: {
        app: {
          accounts: [
            {
              userName: "alice",
              displayName: "alice",
              active: true,
              lastLoginAt: 1,
              expiresAt: 2,
            },
          ],
          accountConnected: true,
          accountBusy: null,
          busy: false,
          snapshot: { account: { displayName: "alice" } },
          statusLabel: "在线",
          login: vi.fn(),
          switchAccount: vi.fn(),
          signOut,
          requestRemoveAccount: vi.fn(),
        } as never,
      },
    });

    await wrapper.get(".account-trigger").trigger("click");
    expect(wrapper.find(".account-popover").element.tagName).not.toBe("BUTTON");
    expect(wrapper.find(".account-popover button").exists()).toBe(true);
    expect(wrapper.find("button button").exists()).toBe(false);
    expect(wrapper.text()).toContain("添加华为账号");

    await wrapper.get(".account-popover-actions button:last-child").trigger("click");
    await flushMicrotasks();
    expect(signOut).toHaveBeenCalledOnce();
    expect(wrapper.find(".account-popover").exists()).toBe(false);

    await wrapper.get(".account-trigger").trigger("click");
    await wrapper.get(".account-trigger").trigger("keydown", { key: "Escape" });
    expect(wrapper.find(".account-popover").exists()).toBe(false);
    wrapper.unmount();
  });
});

async function flushMicrotasks() {
  await Promise.resolve();
  await Promise.resolve();
}
