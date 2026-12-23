import { mountWithAppProps as mount } from "../test-utils";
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
    const panel = document.body.querySelector(".account-popover");
    expect(panel).not.toBeNull();
    expect(panel?.tagName).not.toBe("BUTTON");
    expect(panel?.querySelector("button")).not.toBeNull();
    expect(wrapper.find("button button").exists()).toBe(false);
    expect(panel?.textContent).toContain("添加华为账号");

    (panel!.querySelector(".account-popover-actions button:last-child") as HTMLElement).click();
    await flushMicrotasks();
    expect(signOut).toHaveBeenCalledOnce();
    expect(document.body.querySelector(".account-popover")).toBeNull();

    await wrapper.get(".account-trigger").trigger("click");
    expect(document.activeElement).toBe(
      document.body.querySelector(".saved-account-main"),
    );
    await wrapper.get(".account-trigger").trigger("keydown", { key: "Escape" });
    expect(document.body.querySelector(".account-popover")).toBeNull();
    expect(document.activeElement).toBe(wrapper.get(".account-trigger").element);
    wrapper.unmount();
  });

  it("positions the teleported panel inside the viewport and closes on outside click", async () => {
    vi.stubGlobal("innerWidth", 360);
    vi.stubGlobal("innerHeight", 220);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      x: 0,
      y: 120,
      width: 200,
      height: 57,
      top: 120,
      right: 200,
      bottom: 177,
      left: 0,
      toJSON: () => ({}),
    });
    vi.spyOn(HTMLElement.prototype, "offsetHeight", "get").mockReturnValue(100);
    const wrapper = mount(SidebarAccountMenu, {
      attachTo: document.body,
      props: {
        app: {
          accounts: [],
          accountConnected: false,
          accountBusy: null,
          busy: false,
          snapshot: null,
          statusLabel: "未登录",
          login: vi.fn(),
          switchAccount: vi.fn(),
          signOut: vi.fn(),
          requestRemoveAccount: vi.fn(),
        } as never,
      },
    });

    await wrapper.get(".account-trigger").trigger("click");
    const panel = document.body.querySelector<HTMLElement>(".account-popover");
    expect(panel).not.toBeNull();
    expect(parseFloat(panel!.style.top)).toBe(12);
    expect(parseFloat(panel!.style.width)).toBeLessThanOrEqual(344);

    window.dispatchEvent(new Event("resize"));
    expect(document.body.querySelector(".account-popover")).not.toBeNull();

    document.body.dispatchEvent(new PointerEvent("pointerdown", { bubbles: true }));
    await flushMicrotasks();
    expect(document.body.querySelector(".account-popover")).toBeNull();
    wrapper.unmount();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("shows a loading spinner for the account being switched", async () => {
    const wrapper = mount(SidebarAccountMenu, {
      attachTo: document.body,
      props: {
        app: {
          accounts: [
            {
              userName: "alice",
              displayName: "alice",
              active: false,
              lastLoginAt: 1,
              expiresAt: 2,
            },
          ],
          accountConnected: true,
          accountBusy: "alice",
          busy: false,
          snapshot: { account: { displayName: "bob" } },
          statusLabel: "在线",
          login: vi.fn(),
          switchAccount: vi.fn(),
          signOut: vi.fn(),
          requestRemoveAccount: vi.fn(),
        } as never,
      },
    });

    await wrapper.get(".account-trigger").trigger("click");
    expect(document.body.querySelector(".saved-account-main .spin")).not.toBeNull();
    wrapper.unmount();
  });

  it("shows the login prompt and expired status after clearing the account record", async () => {
    const wrapper = mount(SidebarAccountMenu, {
      attachTo: document.body,
      props: {
        app: {
          accounts: [],
          accountConnected: false,
          accountBusy: null,
          busy: false,
          snapshot: { account: { state: "expired", displayName: null } },
          statusLabel: "登录已过期",
          login: vi.fn(),
          switchAccount: vi.fn(),
          signOut: vi.fn(),
          requestRemoveAccount: vi.fn(),
        } as never,
      },
    });

    expect(wrapper.get(".account-trigger-copy strong").text()).toBe("登录华为账号");
    expect(wrapper.get(".account-trigger-copy small").text()).toBe("登录已过期");
    await wrapper.get(".account-trigger").trigger("click");
    expect(document.body.querySelector(".account-popover")?.textContent).toContain(
      "还没有已保存账号",
    );

    wrapper.unmount();
  });

  it("shows a cancel action while browser login is pending", async () => {
    const cancelLogin = vi.fn().mockResolvedValue(undefined);
    const wrapper = mount(SidebarAccountMenu, {
      attachTo: document.body,
      props: {
        app: {
          accounts: [],
          accountConnected: false,
          accountBusy: null,
          busy: false,
          snapshot: { loginInProgress: true, account: {} },
          statusLabel: "等待浏览器授权",
          login: vi.fn(),
          cancelLogin,
          switchAccount: vi.fn(),
          signOut: vi.fn(),
          requestRemoveAccount: vi.fn(),
        } as never,
      },
    });

    await wrapper.get(".account-trigger").trigger("click");
    const cancel = [...document.body.querySelectorAll("button")].find((button) =>
      button.textContent?.includes("取消登录"),
    ) as HTMLElement;
    expect(cancel).toBeTruthy();
    cancel.click();
    await flushMicrotasks();

    expect(cancelLogin).toHaveBeenCalledOnce();
    expect(document.body.querySelector(".account-popover")).toBeNull();
    wrapper.unmount();
  });

  it("keeps the popover open until an account switch completes", async () => {
    let resolveSwitch!: () => void;
    const switchAccount = vi.fn(
      () =>
        new Promise<void>((resolve) => {
          resolveSwitch = resolve;
        }),
    );
    const wrapper = mount(SidebarAccountMenu, {
      attachTo: document.body,
      props: {
        app: {
          accounts: [
            {
              userName: "bob",
              displayName: "bob",
              active: false,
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
          cancelLogin: vi.fn(),
          switchAccount,
          signOut: vi.fn(),
          requestRemoveAccount: vi.fn(),
        } as never,
      },
    });

    await wrapper.get(".account-trigger").trigger("click");
    (document.body.querySelector(".saved-account-main") as HTMLElement).click();
    await flushMicrotasks();

    expect(switchAccount).toHaveBeenCalledWith("bob");
    expect(document.body.querySelector(".account-popover")).not.toBeNull();

    resolveSwitch();
    await flushMicrotasks();
    expect(document.body.querySelector(".account-popover")).toBeNull();
    wrapper.unmount();
  });
});

async function flushMicrotasks() {
  await Promise.resolve();
  await Promise.resolve();
}
