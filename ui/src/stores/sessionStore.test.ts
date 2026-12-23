import { beforeEach, describe, expect, it, vi } from "vitest";
import { createTestSnapshot, createTestStores } from "../test-utils";
import type { AppSnapshot } from "../types";

const mocks = vi.hoisted(() => ({
  dismissError: vi.fn(),
  getSnapshot: vi.fn(),
  listen: vi.fn(),
  refreshModels: vi.fn(),
  saveSettings: vi.fn(),
  startGateway: vi.fn(),
  stopGateway: vi.fn(),
}));

vi.mock("../api", () => ({
  activateAccount: vi.fn(),
  cancelLogin: vi.fn(),
  dismissError: mocks.dismissError,
  getLogs: vi.fn(),
  getSnapshot: mocks.getSnapshot,
  listHttpTraces: vi.fn(),
  logout: vi.fn(),
  openExternal: vi.fn(),
  openHttpTrace: vi.fn(),
  openLogsFolder: vi.fn(),
  refreshModels: mocks.refreshModels,
  refreshQuota: vi.fn(),
  removeAccount: vi.fn(),
  saveSettings: mocks.saveSettings,
  startGateway: mocks.startGateway,
  startLogin: vi.fn(),
  stopGateway: mocks.stopGateway,
}));

vi.mock("@tauri-apps/api/event", () => ({
  listen: mocks.listen,
}));

describe("sessionStore", () => {
  beforeEach(() => {
    vi.clearAllMocks();
    mocks.getSnapshot.mockResolvedValue(createTestSnapshot());
    mocks.dismissError.mockResolvedValue(createTestSnapshot());
    mocks.listen.mockResolvedValue(() => undefined);
  });

  it("hydrates saved settings before deciding whether the form is dirty", async () => {
    const stores = createTestStores();
    mocks.getSnapshot.mockResolvedValue(
      createTestSnapshot({
        settings: {
          localPort: 12000,
          httpLogFilter: "all",
          launchAtLogin: true,
        },
      }),
    );

    await stores.session.start();

    expect(stores.session.settingsDraft.localPort).toBe(12000);
    expect(stores.session.settingsDraft.launchAtLogin).toBe(true);
    expect(stores.session.settingsDirty).toBe(false);
  });

  it("applies complete app state events without re-fetching", async () => {
    let handler: ((event: { payload: AppSnapshot }) => void) | undefined;
    mocks.listen.mockImplementationOnce(
      (_event: string, callback: (event: { payload: AppSnapshot }) => void) => {
        handler = callback;
        return Promise.resolve(() => undefined);
      },
    );
    const stores = createTestStores();

    await stores.session.start();
    handler?.({
      payload: createTestSnapshot({ version: "pushed" }),
    });

    expect(stores.session.snapshot?.version).toBe("pushed");
    expect(mocks.getSnapshot).toHaveBeenCalledTimes(1);
  });

  it("ignores stale snapshot responses", async () => {
    let resolveFirst!: (value: AppSnapshot) => void;
    let resolveSecond!: (value: AppSnapshot) => void;
    mocks.getSnapshot
      .mockImplementationOnce(
        () => new Promise<AppSnapshot>((resolve) => (resolveFirst = resolve)),
      )
      .mockImplementationOnce(
        () => new Promise<AppSnapshot>((resolve) => (resolveSecond = resolve)),
      );
    const stores = createTestStores();

    const first = stores.session.refresh();
    const second = stores.session.refresh();
    resolveSecond(createTestSnapshot({ version: "new" }));
    await second;
    resolveFirst(createTestSnapshot({ version: "old" }));
    await first;

    expect(stores.session.snapshot?.version).toBe("new");
  });

  it("clears a snapshot request error after a later successful refresh", async () => {
    mocks.getSnapshot
      .mockRejectedValueOnce(new Error("IPC 失败"))
      .mockResolvedValueOnce(createTestSnapshot());
    const stores = createTestStores();

    await stores.session.refresh();
    expect(stores.ui.error).toBe("IPC 失败");
    await stores.session.refresh();
    expect(stores.ui.error).toBeNull();
  });

  it("keeps a local error when a later snapshot has no backend error", async () => {
    const stores = createTestStores();
    stores.ui.reportError("监听端口必须在 1 到 65535 之间");
    mocks.getSnapshot.mockResolvedValueOnce(createTestSnapshot());

    await stores.session.refresh();

    expect(stores.ui.error).toBe("监听端口必须在 1 到 65535 之间");
  });

  it("dismisses backend errors through the command", async () => {
    const stores = createTestStores();
    stores.ui.reportError("persistent error");
    mocks.dismissError.mockResolvedValueOnce(createTestSnapshot());

    await stores.session.dismissError();

    expect(mocks.dismissError).toHaveBeenCalledOnce();
    expect(stores.ui.error).toBeNull();
  });
});
