import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';
import { useDbTargets } from '@/composables/useDbTargets';

/**
 * One php-spx recording joined to the queries, dumps and mail that happened
 * inside it, and what that join says about where the time went.
 *
 * Lifted out of `WhySlowPane.vue`.
 */
export function useWhySlow(name) {
  const status = ref(null);
  const service = ref(null);
  const key = ref(null);
  const explanation = ref(null);
  const { run, busy: loading, error } = useAsyncAction();

  /**
   * The databases whose log can be read, asked for here rather than passed in.
   *
   * The same list and the same reasoning as the query log: `db_targets` is a
   * workspace-level answer, and threading it through the page would make this
   * pane's correctness depend on a parent remembering to fetch it.
   */
  const { targets, usable, load: readTargets } = useDbTargets();

  const reports = computed(() => asList(status.value?.reports));
  const findings = computed(() => asList(explanation.value?.findings));
  const split = computed(() => explanation.value?.split ?? null);
  const hotspots = computed(() => asList(explanation.value?.hotspots));
  const repeats = computed(() => asList(explanation.value?.repeats));
  const queries = computed(() => asList(explanation.value?.queries));
  const moments = computed(() => asList(explanation.value?.moments));

  async function loadStatus() {
    error.value = null;
    try {
      status.value = await api.spxStatus(name.value);
    } catch (e) {
      error.value = e;
    }
  }

  async function load() {
    if (!key.value) {
      explanation.value = null;
      return;
    }
    await run(async () => {
      try {
        explanation.value = await api.requestExplain(name.value, key.value, service.value);
      } catch (e) {
        explanation.value = null;
        throw e;
      }
    });
  }

  /**
   * Re-read the list, and stay pointed at something that still exists.
   *
   * The recordings are made and deleted in the php-spx card on this same tab —
   * one of its buttons deletes all of them. Refreshing without this check
   * leaves the picker holding a key nothing answers to, and `request_explain`
   * is deliberately an error in that case rather than an empty explanation. So
   * the pinned recording is kept when it survived and dropped to the newest
   * when it did not, which is also what somebody who just recorded a second
   * request means by "refresh".
   */
  async function refresh() {
    await loadStatus();
    const list = reports.value;
    if (!list.some((report) => report.key === key.value)) {
      key.value = list.length ? list[0].key : null;
    }
    await load();
  }

  /**
   * Both answers first, then the defaults, then one read.
   *
   * The order is the whole of it. The recordings and the databases arrive from
   * two commands that settle at different moments, and the first version of
   * this picked a default the instant either one landed — which meant the
   * recording was chosen while the database list was still empty, and the
   * first explanation on screen was fetched with no database at all. It
   * corrected itself a moment later when the second answer arrived, so the
   * defect was one frame of a pane reporting the database half as absent, and
   * a wasted read of a gzip trace behind it.
   *
   * Nothing watches `key` or `service` for that reason: the pickers call
   * `load` themselves. A watcher would have to be told which changes are the
   * user's and which are this function's own, and that is a flag nobody can
   * keep true.
   */
  async function open() {
    await loadStatus();
    try {
      await readTargets();
    } catch {
      // A workspace whose databases cannot be listed still has recordings worth
      // reading, and the pane reports the database half as absent on its own.
      targets.value = [];
    }

    // Open on the newest recording rather than on an empty picker somebody has
    // to discover, and on the first readable database for the same reason.
    if (!service.value && usable.value.length) service.value = usable.value[0].service;
    if (!key.value && reports.value.length) key.value = reports.value[0].key;

    await load();
  }

  return {
    status,
    service,
    key,
    explanation,
    loading,
    error,
    usable,
    reports,
    findings,
    split,
    hotspots,
    repeats,
    queries,
    moments,
    load,
    refresh,
    open,
  };
}
