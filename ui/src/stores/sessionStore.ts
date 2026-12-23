import { reactive, ref } from "vue";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import {
  refreshModels,
  saveSettings,
  startGateway,
  stopGateway,
} from "../api";
import { useSessionState } from "../composables/useSessionState";
import { formatError, validatePort } from "../format";
import type { AppSnapshot } from "../types";
import type { createUiStore } from "./uiStore";

type UiStore = ReturnType<typeof createUiStore>;

export function createSessionStore(ui: UiStore) {
  const state = useSessionState(ui.errors);
  const busy = ref(false);
  const httpLogOptions: Array<{ value: "abnormal" | "all"; label: string }> = [
    { value: "abnormal", label: "仅异常" },
    { value: "all", label: "所有请求" },
  ];
  let unlisten: UnlistenFn | undefined;

  async function run(action: () => Promise<AppSnapshot>, success?: string) {
    if (busy.value) return;
    busy.value = true;
    ui.errors.clearAll();
    try {
      state.applySnapshotState(await action());
      if (success) ui.showNotice(success);
    } catch (cause) {
      ui.reportError(formatError(cause));
      await state.refresh();
    } finally {
      busy.value = false;
    }
  }

  async function save() {
    const port = Number(state.settingsDraft.localPort);
    if (validatePort(port)) return;
    await run(async () => {
      const next = await saveSettings({
        ...state.settingsDraft,
        localPort: port,
      });
      state.applySettingsDraft(next.settings);
      return next;
    }, "设置已保存");
  }

  async function toggleGateway() {
    await run(
      () => (state.gatewayListening.value ? stopGateway() : startGateway()),
      state.gatewayListening.value ? "本地网关已停止" : "本地网关已启动",
    );
  }

  async function updateModels() {
    await run(() => refreshModels(), "模型目录已刷新");
  }

  async function start(onState?: () => void) {
    unlisten = await listen<AppSnapshot>("app://state", (event) => {
      state.applySnapshotState(event.payload);
      onState?.();
    });
    await state.refresh();
  }

  function stop() {
    unlisten?.();
    unlisten = undefined;
  }

  function dismissError() {
    return state.dismissError();
  }

  return reactive({
    ...state,
    busy,
    httpLogOptions,
    save,
    toggleGateway,
    updateModels,
    start,
    stop,
    dismissError,
  });
}
