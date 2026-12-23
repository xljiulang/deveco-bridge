import { beforeEach, describe, expect, it, vi } from "vitest";
import { createTestSnapshot, createTestStores } from "../test-utils";

const mocks = vi.hoisted(() => ({
  cancelLogin: vi.fn(),
  removeAccount: vi.fn(),
  startLogin: vi.fn(),
}));

vi.mock("../api", () => ({
  activateAccount: vi.fn(),
  cancelLogin: mocks.cancelLogin,
  dismissError: vi.fn(),
  getLogs: vi.fn(),
  getSnapshot: vi.fn(),
  listHttpTraces: vi.fn(),
  logout: vi.fn(),
  openExternal: vi.fn(),
  openHttpTrace: vi.fn(),
  openLogsFolder: vi.fn(),
  refreshModels: vi.fn(),
  refreshQuota: vi.fn(),
  removeAccount: mocks.removeAccount,
  saveSettings: vi.fn(),
  startGateway: vi.fn(),
  startLogin: mocks.startLogin,
  stopGateway: vi.fn(),
}));

describe("accountStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.cancelLogin.mockResolvedValue({ state: "signedOut" });
    mocks.removeAccount.mockResolvedValue(undefined);
    mocks.startLogin.mockResolvedValue({ state: "signingIn" });
  });

  it("cancels browser login and reports the outcome", async () => {
    const stores = createTestStores();

    await stores.account.cancelLogin();

    expect(mocks.cancelLogin).toHaveBeenCalledOnce();
    expect(stores.ui.notice).toBe("已取消登录");
  });

  it("tracks the account being switched while the command is pending", async () => {
    let resolveSwitch!: () => void;
    const { activateAccount } = await import("../api");
    vi.mocked(activateAccount).mockImplementationOnce(
      () =>
        new Promise((resolve) => {
          resolveSwitch = () => resolve({ state: "connected" });
        }),
    );
    const stores = createTestStores();

    const switching = stores.account.switchAccount("bob");
    expect(stores.account.accountBusy).toBe("bob");
    resolveSwitch();
    await switching;

    expect(stores.account.accountBusy).toBeNull();
    expect(stores.ui.notice).toBe("账号已切换");
  });

  it("removes the selected saved account after confirmation", async () => {
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot({
      accounts: [
        {
          userName: "alice",
          displayName: "Alice",
          active: true,
          lastLoginAt: 1,
          expiresAt: 2,
        },
      ],
    });

    stores.account.requestRemoveAccount("alice");
    expect(stores.account.pendingRemoval).toEqual({
      userName: "alice",
      displayName: "Alice",
    });
    await stores.account.confirmRemoveAccount();

    expect(mocks.removeAccount).toHaveBeenCalledWith("alice");
    expect(stores.account.pendingRemoval).toBeNull();
    expect(stores.ui.notice).toBe("账号已从本机移除");
  });

  it("surfaces a login startup error as a local banner error", async () => {
    mocks.startLogin.mockRejectedValueOnce(
      new Error("无法打开系统浏览器，请检查默认浏览器设置"),
    );
    const stores = createTestStores();

    await stores.account.login();

    expect(stores.ui.error).toBe("无法打开系统浏览器，请检查默认浏览器设置");
    expect(stores.ui.notice).toBeNull();
  });
});
