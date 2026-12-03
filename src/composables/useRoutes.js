import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * Names pointed at something StackVo did not start.
 *
 * Lifted out of `RoutesPane` so the pane owns markup and nothing else. Per
 * call: one pane reads it. `routes_save` replaces the list, so this holds a
 * draft and sends it whole — editing in place against the server would mean a
 * half-typed hostname reaching the validator on every keystroke.
 */
export function useRoutes() {
  const rows = ref([]);
  const saving = ref(false);
  const error = ref(null);
  const dirty = ref(false);

  /** What came back from the last save or load, keyed by domain. */
  const checked = ref([]);
  const noteFor = (domain) =>
    checked.value.find((route) => route.domain === domain?.trim().toLowerCase());
  /** The backend's notes on a row — always a list, whatever came back. */
  const notesFor = (domain) => asList(noteFor(domain)?.notes);

  const canSave = computed(() => rows.value.every((row) => row.domain && row.target));

  async function load() {
    error.value = null;
    try {
      checked.value = asList(await api.routesList());
      rows.value = checked.value.map((route) => ({
        // What the user typed, not what the proxy got: an editor that showed the
        // rewritten target would make the next save rewrite the rewrite.
        domain: route.domain,
        target: route.rewrittenFrom ?? route.target,
        enabled: route.enabled !== false,
      }));
      dirty.value = false;
    } catch (e) {
      error.value = e;
    }
  }

  function add() {
    rows.value.push({ domain: '', target: 'http://localhost:3000', enabled: true });
    dirty.value = true;
  }

  function remove(index) {
    rows.value.splice(index, 1);
    dirty.value = true;
  }

  async function save() {
    saving.value = true;
    error.value = null;
    try {
      checked.value = asList(await api.routesSave(rows.value));
      dirty.value = false;
    } catch (e) {
      error.value = e;
    } finally {
      saving.value = false;
    }
  }

  return {
    rows,
    saving,
    error,
    dirty,
    checked,
    noteFor,
    notesFor,
    canSave,
    load,
    add,
    remove,
    save,
  };
}
