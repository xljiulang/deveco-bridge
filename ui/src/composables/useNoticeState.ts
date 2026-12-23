import { ref } from "vue";

export function useNoticeState() {
  const notice = ref<string | null>(null);
  const copiedKey = ref<string | null>(null);
  let noticeTimer: number | undefined;
  let copiedTimer: number | undefined;

  function clearNotice() {
    if (noticeTimer) window.clearTimeout(noticeTimer);
    noticeTimer = undefined;
    notice.value = null;
  }

  function showNotice(message: string) {
    clearNotice();
    notice.value = message;
    noticeTimer = window.setTimeout(() => {
      clearNotice();
    }, 3000);
  }

  function clearCopied() {
    if (copiedTimer) window.clearTimeout(copiedTimer);
    copiedTimer = undefined;
    copiedKey.value = null;
  }

  function markCopied(key: string) {
    copiedKey.value = key;
    if (copiedTimer) window.clearTimeout(copiedTimer);
    copiedTimer = window.setTimeout(() => {
      clearCopied();
    }, 2200);
  }

  function clearTransientFeedback() {
    clearNotice();
    clearCopied();
  }

  function dispose() {
    clearNotice();
    clearCopied();
  }

  return {
    notice,
    copiedKey,
    clearNotice,
    showNotice,
    markCopied,
    clearTransientFeedback,
    dispose,
  };
}
