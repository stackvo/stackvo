import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * Reviewing and writing hosts entries: the plan (the file as it is and as it
 * would be), and applying it.
 *
 * Lifted out of `HostsDialog`, which keeps the diff and the markup. Nothing is
 * written without the plan having been read first — the dialog shows `plan`
 * before its Apply button does anything.
 */
export function useHostsEdit() {
  const plan = ref(null);
  const error = ref(null);
  const applying = ref(false);

  /** @param {string[]} add */
  async function load(add) {
    error.value = null;
    plan.value = null;
    try {
      plan.value = await api.hostsPlan(add, []);
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * @param {string[]} add
   * @returns {Promise<boolean>} whether it was written.
   */
  async function apply(add) {
    applying.value = true;
    error.value = null;
    try {
      await api.hostsApply(add, []);
      return true;
    } catch (e) {
      error.value = e;
      return false;
    } finally {
      applying.value = false;
    }
  }

  return { plan, error, applying, load, apply };
}
