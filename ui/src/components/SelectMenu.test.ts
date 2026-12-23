import { mount } from "@vue/test-utils";
import { describe, expect, it, vi } from "vitest";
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

  it("supports Home, End and skips disabled options", async () => {
    const wrapper = mount(SelectMenu, {
      attachTo: document.body,
      props: {
        modelValue: "all",
        options: [
          options[0],
          { value: "disabled", label: "不可用", disabled: true },
          options[1],
        ],
        ariaLabel: "日志级别",
      },
    });
    const trigger = wrapper.get(".select-trigger");
    await trigger.trigger("click");
    const highlighted = () =>
      document.body.querySelector(".select-option.highlighted")?.textContent;

    await trigger.trigger("keydown", { key: "End" });
    expect(highlighted()).toContain("Info");
    await trigger.trigger("keydown", { key: "Home" });
    expect(highlighted()).toContain("全部");
    await trigger.trigger("keydown", { key: "ArrowDown" });
    expect(highlighted()).toContain("Info");
    await trigger.trigger("keydown", { key: "Enter" });
    expect(wrapper.emitted("update:modelValue")?.[0]).toEqual(["info"]);
    wrapper.unmount();
  });

  it("flips above the trigger and repositions on viewport changes", async () => {
    vi.stubGlobal("innerHeight", 200);
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      x: 40,
      y: 150,
      width: 120,
      height: 34,
      top: 150,
      right: 160,
      bottom: 184,
      left: 40,
      toJSON: () => ({}),
    });
    const wrapper = mount(SelectMenu, {
      attachTo: document.body,
      props: { modelValue: "all", options, ariaLabel: "日志级别" },
    });
    await wrapper.get(".select-trigger").trigger("click");
    const panel = document.body.querySelector<HTMLElement>(".select-panel");
    expect(panel).not.toBeNull();
    expect(parseFloat(panel!.style.top)).toBeLessThan(150);
    expect(panel!.style.width).toBe("148px");

    window.dispatchEvent(new Event("resize"));
    expect(document.body.querySelector(".select-panel")).not.toBeNull();
    wrapper.unmount();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
  });

  it("keeps narrow dropdowns readable and inside the viewport", async () => {
    vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockReturnValue({
      x: window.innerWidth - 70,
      y: 20,
      width: 60,
      height: 34,
      top: 20,
      right: window.innerWidth - 10,
      bottom: 54,
      left: window.innerWidth - 70,
      toJSON: () => ({}),
    });
    const wrapper = mount(SelectMenu, {
      attachTo: document.body,
      props: { modelValue: "all", options, ariaLabel: "日志级别" },
    });
    await wrapper.get(".select-trigger").trigger("click");

    const panel = document.body.querySelector<HTMLElement>(".select-panel");
    expect(panel).not.toBeNull();
    expect(parseFloat(panel!.style.width)).toBeGreaterThanOrEqual(148);
    expect(
      parseFloat(panel!.style.left) + parseFloat(panel!.style.width),
    ).toBeLessThanOrEqual(window.innerWidth - 8);

    wrapper.unmount();
    vi.restoreAllMocks();
  });

  it("connects the combobox to the listbox and active option ids", async () => {
    const wrapper = mount(SelectMenu, {
      attachTo: document.body,
      props: { modelValue: "all", options, ariaLabel: "日志级别" },
    });
    const trigger = wrapper.get(".select-trigger");
    await trigger.trigger("click");

    const listbox = document.body.querySelector<HTMLElement>(".select-panel");
    expect(listbox).not.toBeNull();
    expect(trigger.attributes("aria-controls")).toBe(listbox!.id);

    await trigger.trigger("keydown", { key: "ArrowDown" });
    const activeId = trigger.attributes("aria-activedescendant");
    expect(activeId).toBeTruthy();
    expect(document.getElementById(activeId!)?.textContent).toContain("Info");

    wrapper.unmount();
  });
});
