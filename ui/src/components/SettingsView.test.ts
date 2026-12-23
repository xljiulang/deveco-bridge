import { mountWithAppProps as mount } from "../test-utils";
import { describe, expect, it } from "vitest";
import SettingsView from "./SettingsView.vue";

describe("SettingsView", () => {
  it("associates visible labels with number/checkbox and renders the custom select", () => {
    const wrapper = mount(SettingsView, {
      props: {
        app: {
          snapshot: { settings: {} },
          settingsDraft: {
            localPort: 11234,
            httpLogFilter: "abnormal",
            launchAtLogin: true,
          },
          settingsDirty: false,
          httpLogOptions: [
            { value: "abnormal", label: "仅异常" },
            { value: "all", label: "所有请求" },
          ],
          busy: false,
          save: () => undefined,
        } as never,
      },
    });

    const number = wrapper.get('input[type="number"]').element as HTMLInputElement;
    const trigger = wrapper.get(".select-trigger");
    expect(trigger.attributes("aria-label")).toBe("HTTP 日志记录策略");
    const checkbox = wrapper.get('input[type="checkbox"]').element as HTMLInputElement;

    expect(number.labels?.length).toBe(1);
    expect(number.labels?.[0].textContent).toContain("监听端口");
    expect(trigger.text()).toContain("仅异常");
    expect(checkbox.labels?.length).toBe(1);
  });

  it("shows an inline error for an out-of-range gateway port", () => {
    const wrapper = mount(SettingsView, {
      props: {
        app: {
          snapshot: { settings: {} },
          settingsDraft: {
            localPort: 70000,
            httpLogFilter: "abnormal",
            launchAtLogin: false,
          },
          settingsDirty: true,
          httpLogOptions: [],
          busy: false,
          save: () => undefined,
        } as never,
      },
    });

    const number = wrapper.get('input[type="number"]');
    const save = wrapper.get(".head-actions button");
    expect(number.attributes("aria-invalid")).toBe("true");
    expect(number.attributes("aria-describedby")).toBe("gateway-port-error");
    expect(save.attributes("disabled")).toBeDefined();
    expect(wrapper.get("#gateway-port-error").text()).toContain("1 到 65535");
  });
});
