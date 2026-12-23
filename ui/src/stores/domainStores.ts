import { inject, provide } from "vue";
import type { createAccountStore } from "./accountStore";
import type { createLogsStore } from "./logsStore";
import type { createQuotaStore } from "./quotaStore";
import type { createSessionStore } from "./sessionStore";
import type { createUiStore } from "./uiStore";

export type SessionStore = ReturnType<typeof createSessionStore>;
export type AccountStore = ReturnType<typeof createAccountStore>;
export type LogsStore = ReturnType<typeof createLogsStore>;
export type QuotaStore = ReturnType<typeof createQuotaStore>;
export type UiStore = ReturnType<typeof createUiStore>;

export interface AppStores {
  session: SessionStore;
  account: AccountStore;
  logs: LogsStore;
  quota: QuotaStore;
  ui: UiStore;
}

export const DOMAIN_KEYS = {
  session: "devecoBridgeSessionStore",
  account: "devecoBridgeAccountStore",
  logs: "devecoBridgeLogsStore",
  quota: "devecoBridgeQuotaStore",
  ui: "devecoBridgeUiStore",
} as const;

export function provideDomainStores(stores: AppStores) {
  provide(DOMAIN_KEYS.session, stores.session);
  provide(DOMAIN_KEYS.account, stores.account);
  provide(DOMAIN_KEYS.logs, stores.logs);
  provide(DOMAIN_KEYS.quota, stores.quota);
  provide(DOMAIN_KEYS.ui, stores.ui);
}

function injectStore<T>(key: string): T {
  const store = inject<T | null>(key, null);
  if (!store) {
    throw new Error(`DevEco Bridge domain store is unavailable: ${key}`);
  }
  return store;
}

export const useSessionStore = () => injectStore<SessionStore>(DOMAIN_KEYS.session);
export const useAccountStore = () => injectStore<AccountStore>(DOMAIN_KEYS.account);
export const useLogsStore = () => injectStore<LogsStore>(DOMAIN_KEYS.logs);
export const useQuotaStore = () => injectStore<QuotaStore>(DOMAIN_KEYS.quota);
export const useUiStore = () => injectStore<UiStore>(DOMAIN_KEYS.ui);
