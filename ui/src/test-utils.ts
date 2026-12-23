import { mount } from "@vue/test-utils";
import { defineComponent, h, type Component } from "vue";
import { createAccountStore } from "./stores/accountStore";
import { provideDomainStores, type AppStores } from "./stores/domainStores";
import { createLogsStore } from "./stores/logsStore";
import { createQuotaStore } from "./stores/quotaStore";
import { createSessionStore } from "./stores/sessionStore";
import { createUiStore } from "./stores/uiStore";
import type { AppSnapshot } from "./types";

export function createTestStores(): AppStores {
  const ui = createUiStore();
  const session = createSessionStore(ui);
  const account = createAccountStore(ui, session);
  const logs = createLogsStore(ui, session);
  const quota = createQuotaStore(ui, session);
  return { ui, session, account, logs, quota };
}

export function createTestSnapshot(
  overrides: Partial<AppSnapshot> = {},
): AppSnapshot {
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
      error: null,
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

export function mountWithStores(
  component: Component,
  stores: AppStores,
  options: { attachTo?: HTMLElement } = {},
) {
  const Host = defineComponent({
    setup() {
      provideDomainStores(stores);
      return () => h(component);
    },
  });
  return mount(Host, options);
}
