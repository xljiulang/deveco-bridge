import { expect, test, type Page } from "@playwright/test";

interface MockOptions {
  signedOut?: boolean;
  error?: string | null;
  activateDelayMs?: number;
}

async function installMock(page: Page, options: MockOptions = {}) {
  await page.addInitScript((options: MockOptions) => {
    const win = window as typeof window & {
      __mock?: {
        snapshot: any;
        logs: any[];
        traces: any[];
        activateDelayMs: number;
      };
    };
    const account = options.signedOut
      ? {
          state: "signedOut",
          userName: null,
          displayName: null,
          error: options.error ?? null,
        }
      : {
          state: "connected",
          userName: "alice",
          displayName: "老****",
          error: options.error ?? null,
        };
    const snapshot = {
      account,
      accounts: options.signedOut
        ? []
        : [
            {
              userName: "alice",
              displayName: "老****",
              lastLoginAt: 1,
              active: true,
              expiresAt: 9999999999999,
            },
            {
              userName: "bob",
              displayName: "bob",
              lastLoginAt: 2,
              active: false,
              expiresAt: 9999999999999,
            },
          ],
      gateway: {
        listening: true,
        port: 11234,
        baseUrl: "http://127.0.0.1:11234/v1",
        error: null,
      },
      settings: {
        localPort: 11234,
        httpLogFilter: "abnormal",
        launchAtLogin: false,
      },
      version: "0.1.0",
      logsPath: "logs",
      httpLogsPath: "logs/http-trace",
      models: [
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
      ],
      quota: options.signedOut
        ? null
        : {
            hourly: {
              enabled: true,
              periodHours: 24,
              total: 500000000,
              used: 136800,
              remaining: 499863200,
            },
            fetchedAt: 1,
          },
      loginInProgress: false,
    };
    const logs = [
      {
        time: "2026-12-19T19:16:44.713130600+08:00",
        level: "warn",
        message: "刷新访问令牌失败，保留当前账号：invalid type: null",
      },
      {
        time: "2026-12-19T19:15:02.120000000+08:00",
        level: "info",
        message: "模型目录已刷新",
      },
    ];
    const traces = [
      {
        id: "trace-1",
        startedAt: "2026-12-19T19:16:44+08:00",
        method: "POST",
        path: "/v1/chat/completions",
        status: 502,
        elapsedMs: 123,
        protocol: "chat",
        stream: true,
        requestBytes: 100,
        responseBytes: 2048,
        requestTruncated: false,
        responseTruncated: true,
        result: "failed",
      },
    ];
    win.__mock = {
      snapshot,
      logs,
      traces,
      activateDelayMs: options.activateDelayMs ?? 0,
    };
    win.__TAURI_INTERNALS__ = {
      metadata: {
        currentWindow: { label: "main" },
        currentWebview: { label: "main", windowLabel: "main" },
      },
      transformCallback: (callback: (payload: unknown) => void) => {
        const id = Math.floor(Math.random() * 1e9);
        (win as any)[`_${id}`] = callback;
        return id;
      },
      invoke: async (command: string, args?: Record<string, any>) => {
        const mock = win.__mock!;
        if (command === "get_logs") return mock.logs;
        if (command === "list_http_traces") return mock.traces;
        if (command === "plugin:event|listen") return 1;
        if (command === "plugin:event|unlisten") return null;
        if (command === "activate_account") {
          await new Promise((resolve) =>
            setTimeout(resolve, mock.activateDelayMs),
          );
          const target = args?.userName;
          mock.snapshot.accounts = mock.snapshot.accounts.map((account: any) => ({
            ...account,
            active: account.userName === target,
          }));
          mock.snapshot.account = {
            ...mock.snapshot.account,
            state: "connected",
            userName: target,
            displayName: target,
            error: null,
          };
          return mock.snapshot.account;
        }
        if (command === "start_login") {
          mock.snapshot.loginInProgress = true;
          mock.snapshot.account = { ...mock.snapshot.account, error: null };
          return { state: "signingIn" };
        }
        if (command === "cancel_login") {
          mock.snapshot.loginInProgress = false;
          return mock.snapshot.account;
        }
        if (command === "dismiss_error") {
          mock.snapshot.account.error = null;
          mock.snapshot.gateway.error = null;
          return mock.snapshot;
        }
        if (command === "remove_account") {
          mock.snapshot.accounts = mock.snapshot.accounts.filter(
            (account: any) => account.userName !== args?.userName,
          );
          return null;
        }
        return mock.snapshot;
      },
    };
  }, options);
}

async function openTab(page: Page, name: string) {
  await page.getByRole("button", { name }).click();
  await page.waitForTimeout(50);
}

async function contentOverflow(page: Page) {
  return page.evaluate(() => {
    const content = document.querySelector<HTMLElement>(".content");
    return content ? content.scrollHeight - content.clientHeight : -1;
  });
}

async function minimumLineFillRatio(page: Page, selector: string) {
  return page.locator(selector).evaluate((element) => {
    const range = document.createRange();
    range.selectNodeContents(element);
    const lines = new Map<number, { left: number; right: number }>();
    for (const rect of range.getClientRects()) {
      if (rect.width === 0) continue;
      const top = Math.round(rect.top);
      const current = lines.get(top);
      lines.set(top, {
        left: Math.min(current?.left ?? rect.left, rect.left),
        right: Math.max(current?.right ?? rect.right, rect.right),
      });
    }
    const widths = [...lines.values()].map((line) => line.right - line.left);
    return widths.length === 0 ? 1 : Math.min(...widths) / Math.max(...widths);
  });
}

test("pages do not gain unnecessary scrollbars when a banner is visible", async ({
  page,
}) => {
  await installMock(page, {
    signedOut: true,
    error: "华为登录已失效，请重新登录",
  });
  await page.setViewportSize({ width: 1040, height: 688 });
  await page.goto("/");

  for (const tab of ["连接", "设置", "日志", "关于"]) {
    await openTab(page, tab);
    expect(await contentOverflow(page)).toBeLessThanOrEqual(1);
  }

  await page.setViewportSize({ width: 980, height: 600 });
  for (const tab of ["连接", "日志", "关于"]) {
    await openTab(page, tab);
    expect(await contentOverflow(page)).toBeLessThanOrEqual(1);
  }
});

test("settings select has a visible field shape and readable helper text", async ({
  page,
}) => {
  await installMock(page);
  await page.setViewportSize({ width: 1040, height: 688 });
  await page.goto("/");
  await openTab(page, "设置");

  const selectStyle = await page
    .locator(".settings-field .select-trigger")
    .evaluate((element) => {
      const style = getComputedStyle(element);
      return {
        borderWidth: style.borderTopWidth,
        borderStyle: style.borderTopStyle,
        backgroundColor: style.backgroundColor,
        minHeight: style.minHeight,
      };
    });
  expect(selectStyle).toEqual({
    borderWidth: "1px",
    borderStyle: "solid",
    backgroundColor: "rgb(10, 17, 24)",
    minHeight: "40px",
  });

  const fontSizes = await page.evaluate(() => {
    const size = (selector: string) =>
      Number.parseFloat(
        getComputedStyle(document.querySelector(selector)!).fontSize,
      );
    return {
      settingsHelp: size(".settings-field small"),
      accountStatus: size(".account-trigger-copy small"),
    };
  });
  expect(fontSizes.settingsHelp).toBeGreaterThanOrEqual(12);
  expect(fontSizes.accountStatus).toBeGreaterThanOrEqual(12);

  await openTab(page, "日志");
  await expect(page.locator(".log-row").first()).toBeVisible();
  const logFontSizes = await page.evaluate(() => {
    const size = (selector: string) =>
      Number.parseFloat(
        getComputedStyle(document.querySelector(selector)!).fontSize,
      );
    return {
      path: size(".code-path"),
      row: size(".log-row"),
    };
  });
  expect(logFontSizes.path).toBeGreaterThanOrEqual(12);
  expect(logFontSizes.row).toBeGreaterThanOrEqual(12);
  await expect(page.locator(".log-header")).toHaveCount(0);
});

test("log toolbar and path row keep stable geometry", async ({ page }) => {
  await installMock(page);
  await page.goto("/");
  await openTab(page, "日志");

  for (const viewport of [
    { width: 1040, height: 688 },
    { width: 980, height: 600 },
  ]) {
    await page.setViewportSize(viewport);
    await page.waitForTimeout(50);
    const geometry = await page.evaluate(() => {
      const rect = (selector: string) => {
        const box = document.querySelector(selector)?.getBoundingClientRect();
        return box
          ? {
              left: box.left,
              right: box.right,
              top: box.top,
              bottom: box.bottom,
              centerY: box.top + box.height / 2,
            }
          : null;
      };
      const controls = [
        ...document.querySelectorAll<HTMLElement>(".log-toolbar > *"),
      ].map((element) => {
        const box = element.getBoundingClientRect();
        return {
          text: element.textContent?.trim() ?? "",
          top: box.top,
          bottom: box.bottom,
          centerY: box.top + box.height / 2,
        };
      });
      return {
        toolbar: rect(".log-toolbar"),
        pathRow: rect(".log-path-row"),
        path: rect(".log-path-row .code-path"),
        folder: rect(".log-folder-action"),
        controls,
      };
    });

    expect(geometry.toolbar).not.toBeNull();
    expect(geometry.pathRow).not.toBeNull();
    expect(geometry.path).not.toBeNull();
    expect(geometry.folder).not.toBeNull();
    expect(geometry.controls).toHaveLength(3);
    const controlCenters = geometry.controls.map((control) => control.centerY);
    expect(Math.max(...controlCenters) - Math.min(...controlCenters)).toBeLessThan(
      8,
    );
    expect(
      Math.abs(geometry.path!.centerY - geometry.folder!.centerY),
    ).toBeLessThan(8);
    expect(geometry.path!.right).toBeLessThanOrEqual(geometry.folder!.left);
    expect(geometry.toolbar!.bottom).toBeLessThan(geometry.pathRow!.top + 1);
  }
});

test("runtime log rows wrap long messages without horizontal overflow", async ({
  page,
}) => {
  await installMock(page);
  await page.addInitScript(() => {
    const win = window as typeof window & {
      __mock: { logs: Array<{ time: string; level: string; message: string }> };
    };
    win.__mock.logs = [
      {
        time: "2026-12-23T22:40:00+08:00",
        level: "info",
        message: `gateway request completed; protocol=chat model=GLM-5.3 stream=true status=200 result=completed elapsed=1840ms payload=${"x".repeat(600)}`,
      },
      ...win.__mock.logs,
    ];
  });
  await page.goto("/");
  await openTab(page, "日志");
  await expect(
    page.locator(".log-message", { hasText: "gateway request completed" }),
  ).toBeVisible();
  await expect(page.locator(".log-header")).toHaveCount(0);

  for (const viewport of [
    { width: 1040, height: 688 },
    { width: 980, height: 600 },
  ]) {
    await page.setViewportSize(viewport);
    await page.waitForTimeout(50);
    const overflow = await page.evaluate(() => {
      const list = document.querySelector<HTMLElement>(".log-list");
      const rows = [
        ...document.querySelectorAll<HTMLElement>(".log-row"),
      ];
      const message = [...document.querySelectorAll<HTMLElement>(".log-message")]
        .find((element) =>
          element.textContent?.includes("gateway request completed"),
        );
      return {
        list: list ? list.scrollWidth - list.clientWidth : -1,
        row: Math.max(
          ...rows.map((row) => row.scrollWidth - row.clientWidth),
        ),
        messageHeight: message?.getBoundingClientRect().height ?? 0,
      };
    });
    expect(overflow.list).toBeLessThanOrEqual(1);
    expect(overflow.row).toBeLessThanOrEqual(1);
    expect(overflow.messageHeight).toBeGreaterThan(40);
  }
});

test("log filter dropdown stays inside the viewport and updates active option", async ({
  page,
}) => {
  await installMock(page);
  await page.setViewportSize({ width: 1040, height: 688 });
  await page.goto("/");
  await openTab(page, "日志");

  const trigger = page.locator(".filter-control .select-trigger");
  await trigger.click();
  const panel = page.locator(".select-panel");
  await expect(panel).toBeVisible();
  const box = await panel.boundingBox();
  expect(box).not.toBeNull();
  expect(box!.x).toBeGreaterThanOrEqual(0);
  expect(box!.x + box!.width).toBeLessThanOrEqual(1040);
  const listboxId = await trigger.getAttribute("aria-controls");
  expect(listboxId).toBeTruthy();
  await expect(page.locator(`#${listboxId}`)).toHaveCount(1);

  await page.keyboard.press("ArrowDown");
  const activeId = await trigger.getAttribute("aria-activedescendant");
  expect(activeId).toBeTruthy();
  await expect(page.locator(`#${activeId}`)).toContainText("Info");
});

test("account removal dialog traps focus and closes with Escape", async ({
  page,
}) => {
  await installMock(page);
  await page.setViewportSize({ width: 1040, height: 688 });
  await page.goto("/");

  await page.locator(".account-trigger").click();
  await page.locator(".saved-account-row .icon-button").first().click();
  const dialog = page.locator(".confirm-dialog");
  await expect(dialog).toBeVisible();
  await expect(page.locator(".confirm-dialog [data-autofocus]")).toBeFocused();
  const dialogWidth = await dialog.evaluate(
    (element) => element.getBoundingClientRect().width,
  );
  expect(dialogWidth).toBe(480);
  expect(
    await page
      .locator(".confirm-dialog p")
      .evaluate((element) => getComputedStyle(element).textWrap),
  ).toBe("balance");
  expect(
    await minimumLineFillRatio(page, ".confirm-dialog p"),
  ).toBeGreaterThanOrEqual(0.35);

  await page.keyboard.press("Escape");
  await expect(dialog).toBeHidden();
  await expect(page.locator(".account-trigger")).toBeFocused();
});

test("expired login guidance uses balanced line wrapping", async ({ page }) => {
  await installMock(page, {
    signedOut: true,
    error: "华为登录已失效，请重新登录",
  });
  await page.setViewportSize({ width: 1040, height: 688 });
  await page.goto("/");

  expect(
    await page
      .locator(".signed-out-copy")
      .evaluate((element) => getComputedStyle(element).textWrap),
  ).toBe("balance");
  expect(
    await minimumLineFillRatio(page, ".signed-out-copy"),
  ).toBeGreaterThanOrEqual(0.35);
});

test("account switch keeps the menu open with a visible loading state", async ({
  page,
}) => {
  await installMock(page, { activateDelayMs: 400 });
  await page.setViewportSize({ width: 1040, height: 688 });
  await page.goto("/");

  await page.locator(".account-trigger").click();
  await page.locator(".saved-account-main", { hasText: "bob" }).click();

  await expect(page.locator(".saved-account-main .spin")).toBeVisible();
  await expect(page.locator(".account-popover")).toBeVisible();
  await expect(page.locator(".account-popover")).toBeHidden();
  await expect(page.locator(".account-trigger-copy strong")).toHaveText("bob");
});

test("browser login can be cancelled from the connect page", async ({ page }) => {
  await installMock(page, { signedOut: true });
  await page.setViewportSize({ width: 1040, height: 688 });
  await page.goto("/");

  await page.locator(".signed-out .primary").click();
  await expect(page.locator(".signed-out")).toContainText("正在等待浏览器授权");
  await expect(page.locator(".signed-out")).toContainText("超过 2 分钟将自动结束等待");

  await page.getByRole("button", { name: "取消登录" }).click();
  await expect(page.locator(".signed-out")).toContainText("登录后开始本机代理");
});
