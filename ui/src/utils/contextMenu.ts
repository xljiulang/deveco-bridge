export type MenuAction = "undo" | "redo" | "cut" | "copy" | "paste" | "selectAll";

export function isTextInput(element: HTMLElement | null): element is HTMLInputElement {
  if (!(element instanceof HTMLInputElement)) return false;
  return ![
    "button",
    "checkbox",
    "color",
    "file",
    "hidden",
    "image",
    "radio",
    "range",
    "reset",
    "submit",
  ].includes(element.type);
}

export function isEditableElement(element: HTMLElement | null): boolean {
  return (
    isTextInput(element) ||
    element instanceof HTMLTextAreaElement ||
    Boolean(element?.isContentEditable)
  );
}

export function controlSelection(
  element: HTMLInputElement | HTMLTextAreaElement,
) {
  const start = element.selectionStart ?? element.value.length;
  const end = element.selectionEnd ?? start;
  return { start, end, text: element.value.slice(start, end) };
}

export function selectedText(target: HTMLElement | null): string {
  if (isTextInput(target) || target instanceof HTMLTextAreaElement) {
    return target.type === "password" ? "" : controlSelection(target).text;
  }
  return window.getSelection()?.toString() ?? "";
}

export function queryCommandEnabled(command: string): boolean {
  try {
    return document.queryCommandEnabled(command);
  } catch {
    return false;
  }
}

export function dispatchInput(
  element: HTMLInputElement | HTMLTextAreaElement,
  inputType: string,
  data: string | null,
) {
  element.dispatchEvent(
    new InputEvent("input", {
      bubbles: true,
      inputType,
      data,
    }),
  );
}

export function actionErrorMessage(action: MenuAction): string {
  switch (action) {
    case "copy":
      return "复制失败，请检查剪贴板权限";
    case "cut":
      return "剪切失败，请检查剪贴板权限";
    case "paste":
      return "粘贴失败，请检查剪贴板权限";
    case "undo":
      return "撤销失败，请重试";
    case "redo":
      return "重做失败，请重试";
    case "selectAll":
      return "全选失败，请重试";
  }
}

export function isBlockedShortcut(event: KeyboardEvent): boolean {
  if (["F5", "F11", "F12"].includes(event.key)) return true;
  if (event.altKey && ["ArrowLeft", "ArrowRight"].includes(event.key)) {
    return true;
  }
  if (!event.ctrlKey) return false;
  const key = event.key.toLowerCase();
  if (["r", "p", "s", "o", "u"].includes(key)) return true;
  if (event.shiftKey && ["r", "i", "j", "c"].includes(key)) return true;
  return ["+", "=", "-", "_", "0"].includes(key);
}
