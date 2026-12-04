import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * The landing page that lists every site: whether it is served, and the three
 * acts on it.
 *
 * Lifted out of `LandingCard`. Refresh is its own act rather than part of
 * start: the container serves a file, and rewriting it is a different thing
 * from serving it.
 */
export function useLanding() {
  const status = ref(null);
  const busy = ref(false);
  const error = ref(null);

  async function load() {
    try {
      status.value = await api.landingStatus();
    } catch {
      // No workspace is the common case on first run, not a fault worth an
      // alert on the dashboard.
      status.value = null;
      error.value = null;
    }
  }

  async function act(fn) {
    busy.value = true;
    error.value = null;
    try {
      await fn();
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = false;
    }
  }

  const start = () =>
    act(async () => {
      await api.landingStart();
      await load();
    });

  const stop = () =>
    act(async () => {
      await api.landingStop();
      await load();
    });

  const refresh = () =>
    act(async () => {
      status.value = await api.landingRefresh();
    });

  /** @param {string} url */
  const openInBrowser = (url) => api.openInBrowser(url);

  return { status, busy, error, load, start, stop, refresh, openInBrowser };
}
