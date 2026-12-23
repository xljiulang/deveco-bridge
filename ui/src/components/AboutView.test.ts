import { mountWithAppProps as mount } from "../test-utils";
import { describe, expect, it, vi } from "vitest";
import { PROJECT_HOME_URL } from "../composables/useDesktopApp";
import AboutView from "./AboutView.vue";

describe("AboutView", () => {
  it("uses the detail layout with the DevEco project address", async () => {
    const openProjectHome = vi.fn();
    const wrapper = mount(AboutView, {
      props: {
        app: {
          snapshot: {
            version: "0.1.0",
          },
          baseUrl: "http://127.0.0.1:11234/v1",
          openProjectHome,
        } as never,
      },
    });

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
