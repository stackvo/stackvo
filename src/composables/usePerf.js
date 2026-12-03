import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The heavy directories (vendor, node_modules…) a project can keep in a named
 * volume instead of the bind mount, and copying one back to the host.
 *
 * Lifted out of `PerfPane.vue`.
 */
export function usePerf(name, runtime) {
  const layers = ref([]);
  /** `set:`, `export:` or `forget:` and the layer's path, while that runs. */
  const { run: start, busyKey: busy, error } = useAsyncAction();
  /** The last export's `{ path, bytes }`, cleared when the next action starts. */
  const exported = ref(null);

  /** Only the runtimes whose projects have a directory worth moving. */
  const applies = computed(() => ['php', 'node'].includes(runtime.value));
  const anyEnabled = computed(() => layers.value.some((l) => l.enabled));

  async function load() {
    if (!applies.value) return;
    error.value = null;
    try {
      layers.value = asList(await api.perfStatus(name.value));
    } catch (e) {
      error.value = e;
    }
  }

  function run(key, fn) {
    exported.value = null;
    return start(fn, key);
  }

  /**
   * @returns {Promise<boolean>} whether it was written. The container is still
   *   reading the old arrangement until it is recreated — the same "applied to
   *   disk, not to the container" state the Xdebug pane names.
   */
  async function toggle(layer) {
    const done = await run(`set:${layer.path}`, async () => {
      layers.value = asList(await api.perfSet(name.value, layer.path, !layer.enabled));
      return true;
    });
    return done === true;
  }

  const exportToHost = (layer) =>
    run(`export:${layer.path}`, async () => {
      const result = await api.perfExport(name.value, layer.path);
      exported.value = { path: layer.path, bytes: result?.bytes ?? 0 };
      await load();
    });

  const forget = (layer) =>
    run(`forget:${layer.path}`, async () => {
      layers.value = asList(await api.perfForget(name.value, layer.path));
    });

  return {
    layers,
    error,
    busy,
    exported,
    applies,
    anyEnabled,
    load,
    toggle,
    exportToHost,
    forget,
  };
}
