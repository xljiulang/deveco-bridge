import { inject, provide } from "vue";
import type { AppComposition } from "./appComposition";

export type SessionStore = Pick<
  AppComposition,
  | "snapshot"
  | "accountConnected"
  | "ready"
  | "gatewayListening"
  | "baseUrl"
  | "statusLabel"
  | "settingsDraft"
  | "settingsDirty"
  | "httpLogOptions"
  | "busy"
  | "models"
  | "quotaBucket"
  | "quotaLoading"
  | "quotaState"
  | "refreshQuotaNow"
  | "save"
  | "toggleGateway"
  | "updateModels"
  | "copiedKey"
  | "copyValue"
  | "login"
  | "cancelLogin"
  | "openProjectHome"
>;
export type AccountStore = Pick<
  AppComposition,
  | "accounts"
  | "accountConnected"
  | "accountBusy"
  | "busy"
  | "snapshot"
  | "statusLabel"
  | "login"
  | "cancelLogin"
  | "switchAccount"
  | "signOut"
  | "requestRemoveAccount"
>;
export type LogsStore = Pick<
  AppComposition,
  | "logMode"
  | "logFilter"
  | "logLevelOptions"
  | "logs"
  | "httpTraces"
  | "filteredLogs"
  | "runtimeLogsState"
  | "httpTracesState"
  | "loadLogs"
  | "loadHttpTraces"
  | "openLogs"
  | "openTrace"
  | "showLogsFolder"
  | "snapshot"
>;
export type QuotaStore = Pick<
  AppComposition,
  "quotaBucket" | "quotaLoading" | "quotaState" | "refreshQuotaNow"
>;
export type UiStore = Pick<
  AppComposition,
  | "tab"
  | "error"
  | "notice"
  | "pendingRemoval"
  | "busy"
  | "openConnect"
  | "openSettings"
  | "openLogs"
  | "openAbout"
  | "reportError"
  | "dismissError"
  | "clearNotice"
  | "cancelRemoveAccount"
  | "confirmRemoveAccount"
>;

export const DOMAIN_KEYS = {
  session: "devecoBridgeSessionStore",
  account: "devecoBridgeAccountStore",
  logs: "devecoBridgeLogsStore",
  quota: "devecoBridgeQuotaStore",
  ui: "devecoBridgeUiStore",
} as const;

function sliceStore<T extends object>(
  app: AppComposition,
  keys: readonly (keyof T)[],
): T {
  const store: Record<PropertyKey, unknown> = {};
  for (const key of keys) {
    Object.defineProperty(store, key, {
      enumerable: true,
      get: () => (app as unknown as Record<PropertyKey, unknown>)[key as PropertyKey],
    });
  }
  return store as T;
}

const SESSION_FIELDS: (keyof SessionStore)[] = [
  "snapshot", "accountConnected", "ready", "gatewayListening", "baseUrl",
  "statusLabel", "settingsDraft", "settingsDirty", "httpLogOptions", "busy",
  "models", "quotaBucket", "quotaLoading", "quotaState", "refreshQuotaNow", "save",
  "toggleGateway", "updateModels", "copiedKey", "copyValue", "login",
  "cancelLogin", "openProjectHome",
];
const ACCOUNT_FIELDS: (keyof AccountStore)[] = [
  "accounts", "accountConnected", "accountBusy", "busy", "snapshot",
  "statusLabel", "login", "cancelLogin", "switchAccount", "signOut",
  "requestRemoveAccount",
];
const LOGS_FIELDS: (keyof LogsStore)[] = [
  "logMode", "logFilter", "logLevelOptions", "logs", "httpTraces",
  "filteredLogs", "runtimeLogsState", "httpTracesState", "loadLogs",
  "loadHttpTraces", "openLogs", "openTrace", "showLogsFolder", "snapshot",
];
const QUOTA_FIELDS: (keyof QuotaStore)[] = [
  "quotaBucket", "quotaLoading", "quotaState", "refreshQuotaNow",
];
const UI_FIELDS: (keyof UiStore)[] = [
  "tab", "error", "notice", "pendingRemoval", "busy", "openConnect",
  "openSettings", "openLogs", "openAbout", "reportError", "dismissError",
  "clearNotice", "cancelRemoveAccount", "confirmRemoveAccount",
];

export interface AppStores {
  session: SessionStore;
  account: AccountStore;
  logs: LogsStore;
  quota: QuotaStore;
  ui: UiStore;
}

export function createDomainStores(app: AppComposition): AppStores {
  return {
    session: sliceStore<SessionStore>(app, SESSION_FIELDS),
    account: sliceStore<AccountStore>(app, ACCOUNT_FIELDS),
    logs: sliceStore<LogsStore>(app, LOGS_FIELDS),
    quota: sliceStore<QuotaStore>(app, QUOTA_FIELDS),
    ui: sliceStore<UiStore>(app, UI_FIELDS),
  };
}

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

