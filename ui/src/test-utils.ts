import { mount } from "@vue/test-utils";
import { DOMAIN_KEYS } from "./stores/domainStores";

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
        [DOMAIN_KEYS.session]: app,
        [DOMAIN_KEYS.account]: app,
        [DOMAIN_KEYS.logs]: app,
        [DOMAIN_KEYS.quota]: app,
        [DOMAIN_KEYS.ui]: app,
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
        [DOMAIN_KEYS.session]: providedApp,
        [DOMAIN_KEYS.account]: providedApp,
        [DOMAIN_KEYS.logs]: providedApp,
        [DOMAIN_KEYS.quota]: providedApp,
        [DOMAIN_KEYS.ui]: providedApp,
      },
    },
  } as any);
}
