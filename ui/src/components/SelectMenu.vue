<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, ref } from "vue";
import { Check, ChevronDown } from "@lucide/vue";

const props = withDefaults(
  defineProps<{
    modelValue: string;
    options: { value: string; label: string; disabled?: boolean }[];
    ariaLabel?: string;
    disabled?: boolean;
  }>(),
  { ariaLabel: "选择", disabled: false },
);

const emit = defineEmits<{
  "update:modelValue": [value: string];
}>();

const trigger = ref<HTMLButtonElement | null>(null);
const panel = ref<HTMLElement | null>(null);
const open = ref(false);
const highlighted = ref(-1);
const panelStyle = ref<Record<string, string>>({});

const selectedIndex = computed(() =>
  props.options.findIndex((option) => option.value === props.modelValue),
);
const selectedLabel = computed(
  () => props.options[selectedIndex.value]?.label ?? "请选择",
);

function firstEnabled(from: number, direction: 1 | -1): number {
  if (props.options.length === 0) return -1;
  let index = from;
  for (let count = 0; count < props.options.length; count += 1) {
    if (index < 0) index = props.options.length - 1;
    if (index >= props.options.length) index = 0;
    if (!props.options[index].disabled) return index;
    index += direction;
  }
  return -1;
}

function positionPanel() {
  const rect = trigger.value?.getBoundingClientRect();
  if (!rect) return;
  panelStyle.value = {
    left: `${Math.max(8, Math.min(rect.left, window.innerWidth - 160))}px`,
    top: `${Math.min(rect.bottom + 6, Math.max(8, window.innerHeight - 160))}px`,
    minWidth: `${rect.width}px`,
  };
}

async function show() {
  if (props.disabled) return;
  open.value = true;
  highlighted.value =
    selectedIndex.value >= 0 ? selectedIndex.value : firstEnabled(0, 1);
  positionPanel();
  await nextTick();
}

function close() {
  open.value = false;
  highlighted.value = -1;
}

function choose(index: number) {
  const option = props.options[index];
  if (!option || option.disabled) return;
  emit("update:modelValue", option.value);
  close();
  trigger.value?.focus();
}

function onKeydown(event: KeyboardEvent) {
  switch (event.key) {
    case "ArrowDown":
      event.preventDefault();
      if (!open.value) void show();
      else highlighted.value = firstEnabled(highlighted.value + 1, 1);
      break;
    case "ArrowUp":
      event.preventDefault();
      if (!open.value) void show();
      else highlighted.value = firstEnabled(highlighted.value - 1, -1);
      break;
    case "Enter":
    case " ":
      event.preventDefault();
      if (open.value) choose(highlighted.value);
      else void show();
      break;
    case "Escape":
      if (!open.value) return;
      event.preventDefault();
      close();
      break;
    case "Tab":
      close();
      break;
  }
}

function onDocumentPointer(event: PointerEvent) {
  const target = event.target as Node;
  if (!trigger.value?.contains(target) && !panel.value?.contains(target)) {
    close();
  }
}

document.addEventListener("pointerdown", onDocumentPointer);

onBeforeUnmount(() => {
  document.removeEventListener("pointerdown", onDocumentPointer);
});
</script>

<template>
  <div class="select-menu">
    <button
      ref="trigger"
      type="button"
      class="select-trigger"
      :class="{ open, placeholder: selectedIndex < 0 }"
      role="combobox"
      :aria-label="ariaLabel"
      :aria-expanded="open"
      aria-haspopup="listbox"
      :disabled="disabled"
      @click="open ? close() : show()"
      @keydown="onKeydown"
    >
      <span>{{ selectedLabel }}</span>
      <ChevronDown :size="15" />
    </button>
    <Teleport to="body">
      <div
        v-if="open"
        ref="panel"
        class="select-panel"
        role="listbox"
        :aria-label="ariaLabel"
        :style="panelStyle"
        @keydown="onKeydown"
      >
        <button
          v-for="(option, index) in options"
          :key="option.value"
          type="button"
          role="option"
          class="select-option"
          :class="{ highlighted: highlighted === index }"
          :aria-selected="option.value === modelValue"
          :disabled="option.disabled"
          @mouseenter="!option.disabled && (highlighted = index)"
          @click="choose(index)"
        >
          <span>{{ option.label }}</span>
          <Check v-if="option.value === modelValue" :size="15" />
        </button>
      </div>
    </Teleport>
  </div>
</template>
