import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';
import { useDbTargets } from '@/composables/useDbTargets';

/**
 * One request's dumps, queries, mail and jobs on a single axis.
 *
 * Lifted out of `TimelinePane.vue`.
 */
export function useTimeline(name) {
  const timeline = ref(null);
  const service = ref(null);
  /** Only the databases whose log this can read — the same ones `querylog` names. */
  const { usable, load: readTargets } = useDbTargets();
  const { run, busy: loading, error } = useAsyncAction();

  const moments = computed(() => asList(timeline.value?.moments));
  const requests = computed(() => asList(timeline.value?.requests));

  const load = () =>
    run(async () => {
      timeline.value = await api.requestTimeline(name.value, service.value);
    });

  /** The databases, and the first readable one chosen. */
  async function loadTargets() {
    try {
      await readTargets();
      if (usable.value.length) service.value = usable.value[0].service;
    } catch {
      // A workspace with no database is a timeline of dumps, which is still one.
    }
  }

  return { timeline, service, error, loading, moments, requests, usable, load, loadTargets };
}
