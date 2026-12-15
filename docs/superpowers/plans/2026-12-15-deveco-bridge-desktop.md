# DevEco Bridge Desktop Implementation Plan

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** Build a personal Windows desktop application that exposes Huawei DevEco MaaS as an OpenAI-compatible loopback gateway.

**Architecture:** A UI-independent Rust crate owns login, encrypted accounts, model/quota APIs, gateway routing, response translation, settings, logging, and lifecycle state. A Tauri 2 shell exposes explicit commands to a Vue 3/Vite interface, while Axum serves the local OpenAI-compatible API.

**Tech Stack:** Rust 1.97, Axum 0.8, Tokio, Reqwest with rustls, `openai-compat`, Windows DPAPI, Tauri 2, Vue 3, Vite, TypeScript, Vitest, Inno Setup.

**Spec:** User-approved DevEco Bridge plan supplied 2026-12-15.

## Global Constraints

- Product name is `DevEco Bridge`; project root is `C:\Users\laojiu\Desktop\ai-work\DevEco`.
- Windows personal use only; all HTTP listeners bind `127.0.0.1`.
- Default gateway port is `11234`; clients may send any API key or no key.
- Requests carrying a non-loopback browser `Origin` are rejected.
- Login is owned by this application; never read or modify DevEco Code credential files.
- Credentials are encrypted with Windows DPAPI; Authorization, Cookie, and Token values are never written to logs.
- The upstream always receives Chat Completions with `stream:true`; public Responses API is translated locally.
- The upstream accepts `system`, not `developer`; normalize only that compatibility rule.
- Do not add CNB repository, workspace, SSH, or `russh` functionality.

## Files

- `Cargo.toml`, `src/lib.rs`: Rust library and dependency boundaries.
- `src/paths.rs`, `src/settings.rs`, `src/logging.rs`: data paths and atomic settings/log stores.
- `src/account/*`: DPAPI account store, account manager, single-flight token refresh.
- `src/deveco_api/*`: browser login, auth endpoints, model catalog, quota, provider metadata.
- `src/gateway/*`: Axum router, upstream adapter, SSE aggregation, Responses translation, trace.
- `src/http_trace/*`: redacted request/response trace storage.
- `src-tauri/*`: Tauri commands, tray, single instance, autostart, lifecycle.
- `ui/*`: Vue shell and components matching the visual language of `cyarp-cnb`.
- `resources/models.json`: fallback model catalog.
- `tests/*`: protocol and lifecycle integration tests.

## Task 1: Project Foundation

**Files:** `Cargo.toml`, `src/lib.rs`, `src/paths.rs`, `src/settings.rs`, `src/logging.rs`, tests in those modules.

- [ ] Write failing tests for default port `11234`, settings round-trip/validation, and atomic writes.
- [ ] Run `cargo test settings` and confirm missing-module/API failures.
- [ ] Add dependency manifest and minimal modules to satisfy tests.
- [ ] Run `cargo test`; all unit tests pass.

**Interfaces Produced:** `Settings`, `SettingsStore`, `HttpLogFilter`, `paths::{app_data_dir, logs_dir, account_path}`, `Logger`.

## Task 2: Credentials and Account Lifecycle

**Files:** `src/dpapi.rs`, `src/account/{mod,model,store,manager}.rs`.

- [ ] Write failing tests for DPAPI round-trip, multi-account persistence, activation, removal, logout, expiry calculation, and one refresh across concurrent callers.
- [ ] Run the focused tests and confirm failures.
- [ ] Implement encrypted storage, account state types, generation guards, and a single-flight refresh coordinator.
- [ ] Run `cargo test account dpapi`; tests pass without exposing plaintext credentials to disk.

**Interfaces Produced:** `Credentials`, `SavedAccount`, `AccountStatus`, `AccountManager::{complete_login, activate, logout, access_token, refresh}`.

## Task 3: Huawei Login, Models, and Quota

**Files:** `src/deveco_api/{mod,auth,login,models,quota,error}.rs`, `resources/models.json`.

- [ ] Write failing tests for login state validation, `siteId=1`, token exchange sequencing, blacklist filtering, cached/fallback models, quota deduplication, and upstream error decoding.
- [ ] Run focused tests and confirm expected failures.
- [ ] Implement ephemeral loopback callback login, auth endpoint clients, catalog parser/cache, and quota summarizer.
- [ ] Run `cargo test deveco_api`; tests pass.

**Interfaces Produced:** `HuaweiLogin`, `DevEcoClient::{fetch_models, fetch_quota}`, `ModelCatalog`, `QuotaSnapshot`.

## Task 4: OpenAI-Compatible Gateway

**Files:** `src/gateway/{mod,router,state,error,models,chat,responses,upstream,translate,trace}.rs`.

- [ ] Write failing router/unit tests for `/v1/models`, model validation, loopback Origin guard, arbitrary API key acceptance, developer-role rewrite, upstream headers, streaming passthrough, non-stream aggregation, tool calls, Responses round-trip, and upstream-error normalization.
- [ ] Run focused tests and confirm failures.
- [ ] Implement Axum routes and upstream client using `openai-compat`; force upstream streaming and retry authentication only before response bytes are emitted.
- [ ] Run `cargo test gateway`; all tests pass.

**Interfaces Produced:** default endpoint `http://127.0.0.1:11234/v1`, `GatewayHandle::{start, stop, port}`, `GatewayConfig`.

## Task 5: HTTP Trace and Logging Safety

**Files:** `src/http_trace/{mod,store,summary,format}.rs`, `src/logging.rs`.

- [ ] Write failing tests proving Authorization, Cookie, and API key values are redacted and abnormal/all policies retain the right records.
- [ ] Run tests and confirm failure.
- [ ] Implement bounded trace capture, redaction, retention, and summaries.
- [ ] Run `cargo test http_trace logging`; tests pass.

**Interfaces Produced:** redacted `HttpTraceSummary` and trace list/open commands.

## Task 6: Tauri Desktop Shell

**Files:** `src-tauri/{Cargo.toml,tauri.conf.json,src/{main,lib,commands,state,tray,lifecycle,auth_browser}.rs}`, icons.

- [ ] Add compile-time tests or command-level tests for settings rebind, logout sequencing, and gateway stop on exit.
- [ ] Implement application initialization, single instance, tray, hidden autostart, system-browser login events, and commands for snapshot, login/logout, account switch/removal, gateway start/stop, model/quota refresh, settings, logs, and traces.
- [ ] Run `cargo test --workspace`; all tests pass.

**Interfaces Produced:** Tauri commands consumed by the Vue client and `AppSnapshot`.

## Task 7: Vue Desktop UI

**Files:** `ui/{package.json,vite.config.ts,tsconfig.json,index.html,src/*}`.

- [ ] Write Vitest tests for signed-out/connected/error rendering, quota formatting, model cards, account menu switching, settings dirty/save behavior, logs, and About attribution.
- [ ] Run `npm --prefix ui test` and confirm failures.
- [ ] Implement sidebar, connect, settings, logs, and about views using the `cyarp-cnb` layout/style conventions, with DevEco-specific copy and icons.
- [ ] Run `npm --prefix ui test`, `npm --prefix ui run typecheck`, and `npm --prefix ui run build`; all pass.

## Task 8: Packaging and End-to-End Verification

**Files:** `README.md`, `LICENSE`, `installer/deveco-bridge.iss`, `scripts/build-debug.ps1`.

- [ ] Document build, login, local endpoint, data paths, redaction, limitations, and MIT attribution.
- [ ] Run `cargo test --workspace`, `npm --prefix ui test`, `npm --prefix ui run typecheck`, `npm --prefix ui run build`, and `node --test` where applicable.
- [ ] Run manual loopback smoke tests against a mock upstream for streaming, non-streaming, tools, Responses, settings rebind, and shutdown.
- [ ] Verify no real credentials or Authorization values appear in logs or trace fixtures.
