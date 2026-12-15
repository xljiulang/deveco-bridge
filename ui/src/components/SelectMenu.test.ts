import { mount } from "@vue/test-utils";
import { describe, expect, it } from "vitest";
import SelectMenu from "./SelectMenu.vue";

const options = [
  { value: "all", label: "全部" },
  { value: "info", label: "Info" },
];

describe("SelectMenu", () => {
  it("selects an option with the pointer", async () => {
    const wrapper = mount(SelectMenu, {
      attachTo: document.body,
      props: { modelValue: "all", options, ariaLabel: "日志级别" },
    });

    await wrapper.get(".select-trigger").trigger("click");
    const option = [...document.body.querySelectorAll(".select-option")].find(
      (item) => item.textContent?.includes("Info"),
    ) as HTMLElement;
    expect(option).toBeTruthy();

    option.click();
    await wrapper.vm.$nextTick();

    expect(wrapper.emitted("update:modelValue")?.[0]).toEqual(["info"]);
    expect(document.body.querySelector(".select-panel")).toBeNull();
    wrapper.unmount();
  });

  it("closes on Escape", async () => {
    const wrapper = mount(SelectMenu, {
      attachTo: document.body,
      props: { modelValue: "all", options, ariaLabel: "日志级别" },
    });

    const trigger = wrapper.get(".select-trigger");
    await trigger.trigger("click");
    expect(document.body.querySelector(".select-panel")).not.toBeNull();

    await trigger.trigger("keydown", { key: "Escape" });
    expect(document.body.querySelector(".select-panel")).toBeNull();
    wrapper.unmount();
  });
});
