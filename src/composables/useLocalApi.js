import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * The local HTTP surface over the MCP tools: whether it is up, where, and the
 * token it was started with.
 *
 * Lifted out of `LocalApiPane` so the pane owns markup and nothing else. Per
 * call: one pane reads it. The token exists only in this session's memory —
 * Rust hands it over once, on start.
 */
export function useLocalApi() {
  /** @type {import('vue').Ref<any>} — `websurface_status` is untyped on the boundary. */
  const status = ref({ running: false, address: null, tools: [] });
  const token = ref(null);
  const error = ref(null);
  const busy = ref(false);

  const running = computed(() => status.value.running);

  async function refresh() {
    try {
      status.value = await api.websurfaceStatus();
      error.value = null;
    } catch (e) {
      error.value = e;
    }
  }

  async function start() {
    busy.value = true;
    try {
      const bound = await api.websurfaceStart();
      token.value = bound.token;
      error.value = null;
      await refresh();
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = false;
    }
  }

  async function stop() {
    busy.value = true;
    try {
      await api.websurfaceStop();
      // Forgotten here as well as there. A token left on screen after the
      // surface it opened is gone is a value somebody copies and then cannot
      // work out why it is refused.
      token.value = null;
      error.value = null;
      await refresh();
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = false;
    }
  }

  return { status, token, error, busy, running, refresh, start, stop };
}
