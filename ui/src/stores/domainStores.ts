import { inject, provide } from "vue";
import type { DesktopApp } from "../composables/useDesktopApp";

export type SessionStore = Pick<
  DesktopApp,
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
  DesktopApp,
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
  DesktopApp,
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
  DesktopApp,
  "quotaBucket" | "quotaLoading" | "quotaState" | "refreshQuotaNow"
>;
export type UiStore = Pick<
  DesktopApp,
  | "tab"
  | "openConnect"
  | "openSettings"
  | "openLogs"
  | "openAbout"
  | "reportError"
>;

export const DOMAIN_KEYS = {
  session: "devecoBridgeSessionStore",
  account: "devecoBridgeAccountStore",
  logs: "devecoBridgeLogsStore",
  quota: "devecoBridgeQuotaStore",
  ui: "devecoBridgeUiStore",
} as const;

export function provideDomainStores(app: DesktopApp) {
  provide(DOMAIN_KEYS.session, app as SessionStore);
  provide(DOMAIN_KEYS.account, app as AccountStore);
  provide(DOMAIN_KEYS.logs, app as LogsStore);
  provide(DOMAIN_KEYS.quota, app as QuotaStore);
  provide(DOMAIN_KEYS.ui, app as UiStore);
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
