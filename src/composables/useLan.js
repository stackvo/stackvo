import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * Whether one project answers on the local network, and on which name.
 *
 * Lifted out of `LanPane.vue`.
 */
export function useLan(name) {
  const status = ref(null);
  const { run, busy, error } = useAsyncAction();

  /**
   * The switch reads the stored intent out of the status rather than out of a
   * manifest fetched beside it. One source: a manifest says the project asked
   * and the status says what it currently answers on, and two fetches that can
   * disagree is a switch that shows off beside a live address.
   */
  const row = computed(() => status.value?.projects?.find((p) => p.name === name.value) ?? null);
  const shared = computed(() => row.value !== null);
  /** Null when the project asked and this machine has no address to build one. */
  const host = computed(() => row.value?.host ?? null);

  async function load() {
    try {
      status.value = await api.lanStatus();
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * Share or stop sharing, then re-read.
   *
   * @returns {Promise<boolean>} whether it went through. The name only reaches
   *   the router and the certificate on a regenerate, and that decision is the
   *   caller's — see the note the command carries.
   */
  async function toggle(enabled) {
    const done = await run(async () => {
      await api.projectLanShare(name.value, enabled);
      await load();
      return true;
    });
    return done === true;
  }

  /** A URL — the project's LAN address — in the system browser. */
  const openInBrowser = (url) => api.openInBrowser(url);

  return { status, busy, error, row, shared, host, load, toggle, openInBrowser };
}
