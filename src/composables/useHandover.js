import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * The `.env` → `instances.json` handover, for the gate that insists on it:
 * the plan, read before anything is written, and applying it.
 *
 * The Market page carries the same pair inside `useMarket`, beside the
 * catalogue it needs; the gate needs neither the catalogue nor the instances,
 * only this.
 */
export function useHandover() {
  const preview = ref(null);
  const busy = ref(false);
  const error = ref(null);

  async function load() {
    error.value = null;
    try {
      preview.value = await api.handoverPreview();
    } catch (e) {
      error.value = e;
    }
  }

  /** @returns {Promise<boolean>} whether it was applied. */
  async function apply() {
    busy.value = true;
    error.value = null;
    try {
      await api.handoverApply();
      return true;
    } catch (e) {
      error.value = e;
      return false;
    } finally {
      busy.value = false;
    }
  }

  return { preview, busy, error, load, apply };
}
