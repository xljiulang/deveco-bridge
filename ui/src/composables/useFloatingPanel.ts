import { ref, type Ref } from "vue";

export interface FloatingPanelOptions {
  trigger: Ref<HTMLElement | null>;
  panel: Ref<HTMLElement | null>;
  preferredWidth: (triggerWidth: number) => number;
  estimateHeight: () => number;
  gap?: number;
  margin?: number;
  preferAbove?: boolean;
}

export function useFloatingPanel(options: FloatingPanelOptions) {
  const style = ref<Record<string, string>>({});
  const gap = options.gap ?? 6;
  const margin = options.margin ?? 8;

  function position() {
    const rect = options.trigger.value?.getBoundingClientRect();
    if (!rect) return;
    const panelHeight = options.panel.value?.offsetHeight || options.estimateHeight();
    const maxWidth = Math.max(0, window.innerWidth - margin * 2);
    const width = Math.min(
      Math.max(0, options.preferredWidth(rect.width)),
      maxWidth,
    );
    const left = Math.max(
      margin,
      Math.min(rect.left, window.innerWidth - width - margin),
    );
    const below = rect.bottom + gap;
    const above = rect.top - panelHeight - gap;
    const openAbove = options.preferAbove
      ? above >= margin
      : below + panelHeight > window.innerHeight - margin && above >= margin;
    const top = openAbove ? above : below;
    style.value = {
      left: `${left}px`,
      top: `${Math.max(
        margin,
        Math.min(top, window.innerHeight - panelHeight - margin),
      )}px`,
      width: `${width}px`,
    };
  }

  return { style, position };
}
