import { invoke } from "@tauri-apps/api/core";
import type {
  AccountStatus,
  AppSnapshot,
  HttpTraceSummary,
  LogEntry,
  Settings,
} from "./types";

export const getSnapshot = () => invoke<AppSnapshot>("get_snapshot");
export const dismissError = () => invoke<AppSnapshot>("dismiss_error");
export const saveSettings = (settings: Settings) =>
  invoke<AppSnapshot>("save_settings", { settings });
export const startLogin = () => invoke<AccountStatus>("start_login");
export const cancelLogin = () => invoke<AccountStatus>("cancel_login");
export const logout = () => invoke<AccountStatus>("logout");
export const activateAccount = (userName: string) =>
  invoke<AccountStatus>("activate_account", { userName });
export const removeAccount = (userName: string) =>
  invoke<void>("remove_account", { userName });
export const startGateway = () => invoke<AppSnapshot>("start_gateway");
export const stopGateway = () => invoke<AppSnapshot>("stop_gateway");
export const refreshModels = () => invoke<AppSnapshot>("refresh_models");
export const refreshQuota = () => invoke<AppSnapshot>("refresh_quota");
export const openExternal = (url: string) =>
  invoke<void>("open_external", { url });
export const openLogsFolder = () => invoke<void>("open_logs_folder");
export const openHttpTrace = (id: string) =>
  invoke<void>("open_http_trace", { id });
export const getLogs = (limit = 200) =>
  invoke<LogEntry[]>("get_logs", { limit });
export const listHttpTraces = (limit = 100) =>
  invoke<HttpTraceSummary[]>("list_http_traces", { limit });
