import { ref, watch } from 'vue';
import { api } from '@/lib/ipc';

/**
 * The QR symbol for a piece of text, encoded by `qr.rs` — the implementation
 * checked against a real decoder — and re-encoded whenever the text changes.
 *
 * Lifted out of `QrCode`, which draws it.
 *
 * @param {() => string} text
 */
export function useQrCode(text) {
  const symbol = ref(null);
  const failed = ref(false);

  watch(
    text,
    async (value) => {
      symbol.value = null;
      failed.value = false;
      if (!value) return;
      try {
        symbol.value = await api.qrEncode(value);
      } catch {
        // A URL too long for the encoder is the only way this fails, and the
        // address is on the screen beside it either way — so this says so
        // quietly rather than raising an alert over a picture.
        failed.value = true;
      }
    },
    { immediate: true }
  );

  return { symbol, failed };
}
