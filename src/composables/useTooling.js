import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * The command-line tools: StackVo's own on PATH, and the third-party ones it
 * can install.
 *
 * Lifted out of `ToolingPane` so the pane owns markup and nothing else. Per
 * call: one pane reads it. `busy` is the row being changed — `shell:<id>` or
 * `tool:<id>` — so only that row's button spins.
 */
export function useTooling() {
  /** @type {import('vue').Ref<any>} — `tooling_status` is untyped on the boundary. */
  const status = ref({
    binDir: null,
    onPath: false,
    currentShell: null,
    own: [],
    shells: [],
    tools: [],
  });
  const loading = ref(false);
  const { run, busyKey: busy, error } = useAsyncAction();

  /** Both commands, or neither: a checkout with nothing built is a real state. */
  const built = computed(() => status.value.own.some((row) => row.built));
  const linked = computed(() => status.value.own.some((row) => row.linked));

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      const next = /** @type {any} */ (await api.toolingStatus());
      status.value = {
        ...next,
        // `asList`, not the value: a command that answers with nothing must not
        // leave the computeds above iterating `undefined`.
        own: asList(next?.own),
        shells: asList(next?.shells),
        tools: asList(next?.tools),
      };
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  /**
   * Re-read first, then report.
   *
   * The order every pane in settings settled on: a failed write may still have
   * changed something, and a row showing the old state would be a claim nobody
   * checked. `load()` clears the error on the way in, so `run` sets it after.
   */
  const act = (key, fn) =>
    run(async () => {
      try {
        await fn();
      } finally {
        await load();
      }
    }, key);

  const addPath = (row) => act(`shell:${row.id}`, () => api.toolingPathApply(row.id));
  const removePath = (row) => act(`shell:${row.id}`, () => api.toolingPathRemove(row.id));
  const installTool = (tool) => act(`tool:${tool.id}`, () => api.toolingInstall(tool.id));
  const removeTool = (tool) => act(`tool:${tool.id}`, () => api.toolingRemove(tool.id));

  return {
    status,
    error,
    loading,
    busy,
    built,
    linked,
    load,
    addPath,
    removePath,
    installTool,
    removeTool,
  };
}
