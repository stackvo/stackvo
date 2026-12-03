import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * The Laravel dashboards a project has installed, and the scheduled jobs some
 * of them need to show anything.
 *
 * Lifted out of `DashboardsPane.vue`.
 */
export function useDashboards(name) {
  const report = ref(null);
  const error = ref(null);
  const loading = ref(false);
  /** The `needs.id` currently being written into the schedule. */
  const adding = ref(null);

  /** Only the ones the project actually has. The rest are not this card's news. */
  const boards = computed(() => (report.value?.boards ?? []).filter((b) => b.installed));

  const missing = computed(() =>
    (report.value?.boards ?? []).filter((b) => !b.installed).map((b) => b.board)
  );

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      report.value = await api.dashboardsReport(name.value);
    } catch (e) {
      report.value = null;
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  /**
   * Add one offered job to this project's schedule.
   *
   * Through `schedulerSave` with the whole list, because that is the schedule's
   * only writer — a second verb here would be a second chance for
   * `stackvo.json` and the generated directory to disagree about what is
   * scheduled.
   */
  async function add(need) {
    adding.value = need.id;
    error.value = null;
    try {
      const view = await api.schedulerJobs(name.value);
      // The four fields the backend stores, and nothing the status view added
      // on top of them — sending an `id` or a `lastRun` back would be this card
      // inventing schedule fields.
      const kept = (view?.jobs ?? []).map((job) => ({
        label: job.label,
        cron: job.cron,
        exec: job.exec,
        enabled: job.enabled !== false,
      }));
      await api.schedulerSave(name.value, [...kept, need.job]);
      report.value = await api.dashboardsReport(name.value);
    } catch (e) {
      error.value = e;
    } finally {
      adding.value = null;
    }
  }

  return { report, error, loading, adding, boards, missing, load, add };
}
