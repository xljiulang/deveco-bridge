export type AccountState =
  | "signedOut"
  | "signingIn"
  | "connected"
  | "expired"
  | "failed";

export interface AccountStatus {
  state: AccountState;
  userName?: string | null;
  displayName?: string | null;
  error?: string | null;
  expiresAt?: number | null;
}

export interface SavedAccount {
  userName: string;
  displayName: string;
  lastLoginAt: number;
  active: boolean;
  expiresAt: number;
}

export interface GatewaySnapshot {
  listening: boolean;
  port: number;
  baseUrl?: string | null;
  error?: string | null;
}

export type HttpLogFilter = "abnormal" | "all";

export interface Settings {
  localPort: number;
  httpLogFilter: HttpLogFilter;
  launchAtLogin: boolean;
}

export interface ModelSummary {
  id: string;
  displayName: string;
  description?: string | null;
  contextWindow: number;
  maxOutputTokens: number;
  inputModalities: string[];
  supportsTools: boolean;
  supportsStreaming: boolean;
  supportsReasoning: boolean;
}

export interface QuotaBucket {
  enabled: boolean;
  periodHours: number;
  nextResetTime?: string | null;
  total: number;
  used: number;
  remaining: number;
}

export interface QuotaSnapshot {
  hourly?: QuotaBucket | null;
  weekly?: QuotaBucket | null;
  monthly?: QuotaBucket | null;
  fetchedAt: number;
}

export interface AppSnapshot {
  account: AccountStatus;
  accounts: SavedAccount[];
  gateway: GatewaySnapshot;
  settings: Settings;
  version: string;
  logsPath: string;
  httpLogsPath: string;
  models: ModelSummary[];
  quota?: QuotaSnapshot | null;
  loginInProgress: boolean;
}

export interface LogEntry {
  time: string;
  level: string;
  message: string;
}

export type LogLevelFilter = "all" | "info" | "warn" | "error";

export interface HttpTraceSummary {
  id: string;
  startedAt: string;
  method: string;
  path: string;
  status: number;
  elapsedMs: number;
  protocol: string;
  stream: boolean;
  requestBytes: number;
  responseBytes: number;
  requestTruncated: boolean;
  responseTruncated: boolean;
  result: string;
}

export type AsyncStatus = "idle" | "loading" | "success" | "error";

export interface AsyncState<T> {
  status: AsyncStatus;
  data: T;
  error: string | null;
}
