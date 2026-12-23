<script setup lang="ts">
import { nextTick, ref, watch } from "vue";

const props = withDefaults(
  defineProps<{
    open: boolean;
    title: string;
    description: string;
    confirmLabel: string;
    busy?: boolean;
  }>(),
  { busy: false },
);

const emit = defineEmits<{
  cancel: [];
  confirm: [];
}>();

const dialog = ref<HTMLElement | null>(null);
let previousFocus: HTMLElement | null = null;

function focusableElements(): HTMLElement[] {
  if (!dialog.value) return [];
  return Array.from(
    dialog.value.querySelectorAll<HTMLElement>(
      'button:not(:disabled), [href], input:not(:disabled), select:not(:disabled), textarea:not(:disabled), [tabindex]:not([tabindex="-1"])',
    ),
  );
}

function onKeydown(event: KeyboardEvent) {
  if (event.key === "Escape") {
    event.preventDefault();
    emit("cancel");
    return;
  }
  if (event.key !== "Tab") return;
  const items = focusableElements();
  if (items.length === 0) {
    event.preventDefault();
    dialog.value?.focus();
    return;
  }
  const first = items[0];
  const last = items[items.length - 1];
  if (
    event.shiftKey &&
    (document.activeElement === first || document.activeElement === dialog.value)
  ) {
    event.preventDefault();
    last.focus();
  } else if (!event.shiftKey && document.activeElement === last) {
    event.preventDefault();
    first.focus();
  }
}

watch(
  () => props.open,
  async (open, previous) => {
    if (open && !previous) {
      const active = document.activeElement;
      previousFocus =
        active instanceof HTMLElement && active !== document.body ? active : null;
      await nextTick();
      const preferred =
        dialog.value?.querySelector<HTMLElement>("[data-autofocus]") ??
        focusableElements()[0] ??
        dialog.value;
      preferred?.focus();
    } else if (!open && previous) {
      await nextTick();
      const target =
        previousFocus && document.contains(previousFocus)
          ? previousFocus
          : document.querySelector<HTMLElement>(".account-trigger");
      target?.focus();
      previousFocus = null;
    }
  },
  { immediate: true },
);
</script>

<template>
  <Teleport to="body">
    <div v-if="open" class="confirm-backdrop" @click.self="emit('cancel')">
      <section
        ref="dialog"
        class="confirm-dialog"
        role="alertdialog"
        aria-modal="true"
        aria-labelledby="remove-account-title"
        aria-describedby="remove-account-description"
        tabindex="-1"
        @keydown="onKeydown"
      >
        <span class="card-label">移除账号</span>
        <h2 id="remove-account-title">{{ title }}</h2>
        <p id="remove-account-description">{{ description }}</p>
        <div class="confirm-actions">
          <button
            data-autofocus
            type="button"
            class="secondary"
            :disabled="busy"
            @click="emit('cancel')"
          >
            取消
          </button>
          <button
            type="button"
            class="danger"
            :disabled="busy"
            @click="emit('confirm')"
          >
            {{ confirmLabel }}
          </button>
        </div>
      </section>
    </div>
  </Teleport>
</template>
