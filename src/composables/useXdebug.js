import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * Xdebug, across its three layers: configured in the manifest, compiled into
 * the image, and present in the running container.
 *
 * Loaded with the project rather than when the section opens, because the state
 * worth badging in the rail — enabled but never rebuilt, so nothing happens
 * when you set a breakpoint — is precisely the one a user will not go looking
 * for.
 *
 * Lifted out of `ProjectDetail.vue` with the Xdebug pane in the pane split.
 */
export function useXdebug(name) {
  const status = ref(null);
  const busy = ref(false);
  const error = ref(null);

  /** Enabled, but not yet doing anything — the state that needs saying out loud. */
  const pending = computed(
    () => status.value?.enabled && (status.value.needsRebuild || status.value.active === false)
  );

  async function load(runtime) {
    // Node projects have no PHP extension to report on, and the pane is not in
    // the rail for them either.
    if (runtime !== 'php') {
      status.value = null;
      return null;
    }
    try {
      status.value = await api.xdebugStatus(name.value);
      error.value = null;
    } catch (e) {
      // A failed *refresh* keeps what is on screen. The whole pane hangs off
      // `v-if="status"`, so blanking it empties the switch, the warnings and
      // the IDE list — and the refreshes happen exactly when the engine is
      // busiest, because this now re-reads as a container is recreated. Only
      // the first read has nothing to fall back to.
      if (!status.value) return null;
      error.value = e;
    }
    return status.value;
  }

  async function toggle(enabled) {
    busy.value = true;
    error.value = null;
    try {
      status.value = await api.xdebugSet(name.value, enabled);
      return status.value;
    } catch (e) {
      error.value = e;
      return null;
    } finally {
      busy.value = false;
    }
  }

  return { status, busy, error, pending, load, toggle };
}

/**
 * The IDE half.
 *
 * The values an IDE needs were already on the Xdebug pane — as strings to copy
 * into a dialog by hand, which is exactly what every competitor's
 * documentation asks for and what all five of them then name as the usual
 * reason a breakpoint never hits. This writes them where it safely can, and
 * shows them where it cannot.
 *
 * Lifted out of `XdebugPane.vue`.
 */
export function useIdeDebug(name) {
  const ide = ref(null);
  /** The id of the target being written or removed. */
  const ideBusy = ref(null);
  const ideError = ref(null);

  /** The fact that is in no file: is the IDE actually listening? */
  const listening = computed(() =>
    Boolean(ide.value?.listener?.process || ide.value?.listener?.pid)
  );

  /** Rows first for the editor this project is actually opened in. */
  const ideTargets = computed(() =>
    [...asList(ide.value?.targets)].sort((a, b) => Number(b.detected) - Number(a.detected))
  );

  async function loadIde() {
    ideError.value = null;
    try {
      ide.value = await api.ideDebugStatus(name.value);
    } catch (e) {
      // Not fatal to the pane: the switch above works without any of this, and
      // a project whose directory has gone is a case the row cannot fix anyway.
      ide.value = null;
      ideError.value = e;
    }
  }

  /**
   * One write, then a re-read either way: a failed write may still have
   * changed the file, and a row describing the old state would be a claim
   * nobody checked. The row stays busy through the re-read.
   */
  async function change(target, fn) {
    ideBusy.value = target.id;
    ideError.value = null;
    try {
      await fn();
    } catch (e) {
      ideError.value = e;
    } finally {
      await loadIde();
      ideBusy.value = null;
    }
  }

  const writeIde = (target) => change(target, () => api.ideDebugApply(name.value, target.id));
  const removeIde = (target) => change(target, () => api.ideDebugRemove(name.value, target.id));

  return { ide, ideBusy, ideError, listening, ideTargets, loadIde, writeIde, removeIde };
}
