import { inject, provide } from "vue";
import type { DesktopApp } from "../composables/useDesktopApp";
import { injectAppContext } from "./appContext";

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

const SESSION_KEY = "devecoBridgeSessionStore";
const ACCOUNT_KEY = "devecoBridgeAccountStore";
const LOGS_KEY = "devecoBridgeLogsStore";
const QUOTA_KEY = "devecoBridgeQuotaStore";
const UI_KEY = "devecoBridgeUiStore";

export function provideDomainStores(app: DesktopApp) {
  provide(SESSION_KEY, app as SessionStore);
  provide(ACCOUNT_KEY, app as AccountStore);
  provide(LOGS_KEY, app as LogsStore);
  provide(QUOTA_KEY, app as QuotaStore);
  provide(UI_KEY, app as UiStore);
}

function injectStore<T>(key: string): T {
  return inject<T | null>(key, null) ?? (injectAppContext() as unknown as T);
}

export const useSessionStore = () => injectStore<SessionStore>(SESSION_KEY);
export const useAccountStore = () => injectStore<AccountStore>(ACCOUNT_KEY);
export const useLogsStore = () => injectStore<LogsStore>(LOGS_KEY);
export const useQuotaStore = () => injectStore<QuotaStore>(QUOTA_KEY);
export const useUiStore = () => injectStore<UiStore>(UI_KEY);
