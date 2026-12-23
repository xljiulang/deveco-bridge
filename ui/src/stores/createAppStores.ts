import { onBeforeUnmount, onMounted } from "vue";
import { createAccountStore } from "./accountStore";
import type { AppStores } from "./domainStores";
import { createLogsStore } from "./logsStore";
import { createQuotaStore } from "./quotaStore";
import { createSessionStore } from "./sessionStore";
import { createUiStore } from "./uiStore";

export function createAppStores(): AppStores {
  const ui = createUiStore();
  const session = createSessionStore(ui);
  const account = createAccountStore(ui, session);
  const logs = createLogsStore(ui, session);
  const quota = createQuotaStore(ui, session);

  onMounted(async () => {
    await session.start(() => {
      void logs.reloadForState();
    });
    if (session.accountConnected && !session.quotaBucket) {
      void quota.refreshQuotaQuietly();
    }
    logs.start();
    quota.start();
  });

  onBeforeUnmount(() => {
    session.stop();
    logs.stop();
    quota.stop();
    ui.dispose();
  });

  return { ui, session, account, logs, quota };
}
