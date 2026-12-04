import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';
import { useTauriEvent } from '@/composables/useTauriEvent';

/**
 * Laravel Octane's worker reloads: whether the file watcher reloads them on
 * its own, a manual reload, and the last reload either of those did.
 *
 * Call it synchronously in `setup`: it subscribes to `octane:reloaded` for the
 * life of the calling component.
 *
 * Lifted out of `OctanePane.vue`.
 */
export function useOctane(name) {
  const status = ref(null);
  // One error line for the read and both buttons; `busy` says which is running.
  const { run, busyKey: busy, error } = useAsyncAction();
  const loading = computed(() => busy.value === 'load');
  /** The last reload the watcher did, so an automatic one is visible. */
  const last = ref(null);

  const load = () =>
    run(async () => {
      try {
        status.value = await api.octaneStatus(name.value);
      } catch (e) {
        status.value = null;
        throw e;
      }
    }, 'load');

  const setAuto = (enabled) =>
    run(async () => {
      status.value = await api.octaneAutoReload(name.value, enabled);
    }, 'auto');

  const reloadNow = () =>
    run(async () => {
      await api.octaneReload(name.value);
      last.value = { ok: true, at: new Date() };
    }, 'reload');

  // The watcher's reloads happen whether or not this pane is open; while it is,
  // they show up here. A failed one is shown too — a reload that silently did
  // not happen is the same experience as the bug this removes.
  useTauriEvent().on('octane:reloaded', (_name, payload) => {
    if (payload?.project !== name.value) return;
    last.value = { ok: payload.ok, at: new Date(), auto: true };
  });

  return { status, busy, error, loading, last, load, setAuto, reloadNow };
}
