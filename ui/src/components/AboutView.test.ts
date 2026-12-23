import { describe, expect, it, vi } from "vitest";
import {
  createTestSnapshot,
  createTestStores,
  mountWithStores,
} from "../test-utils";
import { PROJECT_HOME_URL } from "../stores/uiStore";
import AboutView from "./AboutView.vue";

describe("AboutView", () => {
  it("uses the detail layout with the DevEco project address", async () => {
    const stores = createTestStores();
    stores.session.snapshot = createTestSnapshot({
      version: "0.1.0",
      gateway: {
        listening: false,
        port: 11234,
        baseUrl: "http://127.0.0.1:11234/v1",
      },
    });
    const openProjectHome = vi
      .spyOn(stores.ui, "openProjectHome")
      .mockResolvedValue(undefined);
    const wrapper = mountWithStores(AboutView, stores);

    expect(wrapper.find("h1").text()).toBe("DevEco Bridge");
    expect(wrapper.text()).toContain("运行方式");
    expect(wrapper.text()).toContain("Tauri 桌面客户端");
    expect(wrapper.text()).toContain("本机端点");
    expect(wrapper.text()).toContain("http://127.0.0.1:11234/v1");
    expect(wrapper.text()).toContain("项目主页");
    expect(wrapper.text()).toContain("作者");
    expect(wrapper.text()).toContain("老九");
    expect(wrapper.text()).not.toContain("运行日志");

    await wrapper.get(".project-home-action").trigger("click");
    expect(openProjectHome).toHaveBeenCalledOnce();
    expect(PROJECT_HOME_URL).toBe("https://github.com/xljiulang/deveco-bridge");
  });
});
