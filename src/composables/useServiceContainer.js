import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * One service's container, as the service sheet reads it: inspection (networks,
 * gateway, address, mounts, runtime state), a sampled CPU and memory figure, and
 * the external terminal.
 *
 * Lifted out of `ServiceDetailSheet`. The error ref is the sheet's.
 *
 * @param {import('vue').Ref<any>} [error]
 */
export function useServiceContainer(error = ref(null)) {
  const details = ref(null);
  const loading = ref(false);

  /** Inspected when a row is opened, not with the list. */
  async function inspect(service) {
    details.value = null;
    error.value = null;
    if (!service?.built) return;

    loading.value = true;
    try {
      details.value = await api.containerInspect(service.id);
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  /**
   * Live CPU and memory for this container.
   *
   * `container_stats` has been on the boundary the whole time and no service
   * screen has ever called it. Sampled rather than streamed: the endpoint reads
   * cumulative counters and needs two readings for a percentage, so one call is
   * already two round trips, and a panel that did this every second would cost
   * more than the number is worth. Refreshed on the same clock as uptime.
   */
  const stats = ref(null);

  async function loadStats(service) {
    if (!service?.running) {
      stats.value = null;
      return;
    }
    try {
      stats.value = await api.containerStats(service.id);
    } catch {
      // A container that stopped between the list and this call is the ordinary
      // case, and it is not worth a red panel over a detail sheet.
      stats.value = null;
    }
  }

  /**
   * Open the container in the terminal chosen in Settings.
   *
   * `terminal_open_external` reads `terminalApp` from preferences and falls back
   * to the platform default, so the choice made once in Settings is the one used
   * here — no second picker, no in-app terminal panel stacked on the sheet.
   */
  async function openTerminal(service) {
    error.value = null;
    // `PtyTarget` is a oneOf, which the type generator renders as an opaque record.
    const target = /** @type {any} */ ({ kind: 'container', name: service.containerName });
    try {
      await api.terminalOpenExternal(target);
    } catch (e) {
      error.value = e;
    }
  }

  return { error, details, loading, stats, inspect, loadStats, openTerminal };
}
