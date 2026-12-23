import { mount } from "@vue/test-utils";
import { APP_CONTEXT_KEY } from "./stores/appContext";

export function mountWithApp(
  component: any,
  app: unknown,
  options: any = {},
) {
  return mount(component, {
    ...options,
    global: {
      ...options.global,
      provide: {
        ...(options.global?.provide ?? {}),
        [APP_CONTEXT_KEY]: app,
      },
    },
  } as any);
}

export function mountWithAppProps(
  component: any,
  options: any = {},
) {
  const providedApp = (options.props as Record<string, unknown> | undefined)?.app;
  const props = { ...(options.props as Record<string, unknown> | undefined) };
  delete props.app;
  return mount(component, {
    ...options,
    props,
    global: {
      ...options.global,
      provide: {
        ...(options.global?.provide ?? {}),
        [APP_CONTEXT_KEY]: providedApp,
      },
    },
  } as any);
}
