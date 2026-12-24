import { describe, expect, it } from "vitest";
import {
  createTestSnapshot,
  createTestStores,
  mountWithStores,
} from "../test-utils";
import SettingsView from "./SettingsView.vue";

describe("SettingsView", () => {
  it("associates visible labels and renders custom select and switch controls", async () => {
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot({
      settings: {
        localPort: 11234,
        httpLogFilter: "abnormal",
        launchAtLogin: true,
      },
    });
    stores.session.settingsDraft.launchAtLogin = true;
    const wrapper = mountWithStores(SettingsView, stores);

    const number = wrapper.get('input[type="number"]').element as HTMLInputElement;
    const trigger = wrapper.get(".select-trigger");
    expect(trigger.attributes("aria-label")).toBe("HTTP 日志记录策略");
    const launchSwitch = wrapper.get('[role="switch"]');

    expect(number.labels?.length).toBe(1);
    expect(number.labels?.[0].textContent).toContain("监听端口");
    expect(trigger.text()).toContain("仅异常");
    expect(launchSwitch.attributes("aria-checked")).toBe("true");
    expect(launchSwitch.attributes("aria-labelledby")).toBe(
      "launch-at-login-label",
    );

    await launchSwitch.trigger("click");
    expect(stores.session.settingsDraft.launchAtLogin).toBe(false);
    expect(launchSwitch.attributes("aria-checked")).toBe("false");
  });

  it("shows an inline error for an out-of-range gateway port", () => {
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot();
    stores.session.settingsDraft.localPort = 70000;
    const wrapper = mountWithStores(SettingsView, stores);

    const number = wrapper.get('input[type="number"]');
    const save = wrapper.get(".head-actions button");
    expect(number.attributes("aria-invalid")).toBe("true");
    expect(number.attributes("aria-describedby")).toBe("gateway-port-error");
    expect(save.attributes("disabled")).toBeDefined();
    expect(wrapper.get("#gateway-port-error").text()).toContain("1 到 65535");
  });
});
