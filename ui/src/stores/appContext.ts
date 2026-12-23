import { inject, provide } from "vue";
import type { DesktopApp } from "../composables/useDesktopApp";

export const APP_CONTEXT_KEY = "devecoBridgeAppContext";

export function provideAppContext(app: DesktopApp) {
  provide(APP_CONTEXT_KEY, app);
}

export function injectAppContext(fallback?: DesktopApp | null): DesktopApp {
  const provided = inject<DesktopApp | null>(APP_CONTEXT_KEY, null);
  const app = provided ?? fallback ?? null;
  if (!app) {
    throw new Error("DevEco Bridge app context is unavailable");
  }
  return app;
}
