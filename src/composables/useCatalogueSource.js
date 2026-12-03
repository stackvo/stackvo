import { ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * Where service packages come from: the source in force, the policy that may
 * decide it, a test of another address, and writing an offline bundle.
 *
 * Lifted out of `CataloguePane` so the pane owns markup and nothing else. Per
 * call: one pane reads it. Not `useMarket`: that one is the catalogue's
 * *contents* and what is installed from it; this is the address it is fetched
 * from. `busy` is which of the three acts is running — `probe`, `refresh` or
 * `bundle` — and they share one error line.
 *
 * Test stays separate from use: `market_probe` fetches into a scratch
 * directory and throws it away, so somebody can find out about an address
 * without committing to it.
 */
export function useCatalogueSource() {
  const status = ref(null);
  const policy = ref(null);
  const probe = ref(null);
  const bundled = ref(null);
  const { run, busyKey: busy, error } = useAsyncAction();

  /** @returns {Promise<boolean>} whether both reads landed. */
  async function load() {
    error.value = null;
    try {
      status.value = await api.marketStatus();
      policy.value = await api.policyStatus();
      return true;
    } catch (e) {
      error.value = e;
      return false;
    }
  }

  /** @param {string} address */
  function test(address) {
    probe.value = null;
    return run(async () => {
      probe.value = await api.marketProbe(address);
    }, 'probe');
  }

  /** @param {string} address */
  const use = (address) =>
    run(async () => {
      status.value = await api.marketRefresh(address);
      probe.value = null;
    }, 'refresh');

  /** @param {string} path an empty folder the person picked. */
  function writeBundle(path) {
    bundled.value = null;
    return run(async () => {
      bundled.value = await api.marketBundle(path);
    }, 'bundle');
  }

  return { status, policy, probe, bundled, busy, error, load, test, use, writeBundle };
}
