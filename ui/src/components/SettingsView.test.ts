import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import SettingsView from "./SettingsView.vue";

describe("SettingsView", () => {
  it("associates visible labels with number and select controls", () => {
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
          busy: false,
          save: () => undefined,
        } as never,
      },
    });

    const number = wrapper.get('input[type="number"]').element as HTMLInputElement;
    const select = wrapper.get("select").element as HTMLSelectElement;
    const checkbox = wrapper.get('input[type="checkbox"]').element as HTMLInputElement;

    expect(number.labels?.length).toBe(1);
    expect(number.labels?.[0].textContent).toContain("监听端口");
    expect(select.labels?.length).toBe(1);
    expect(select.labels?.[0].textContent).toContain("记录策略");
    expect(checkbox.labels?.length).toBe(1);
  });
});
