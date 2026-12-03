import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/** The engines whose statements StackVo can read back out of the server. */
const READABLE = ['mysql', 'mariadb', 'postgres', 'mongo'];

/**
 * The database instances on this machine, and the ones whose queries can be
 * read — the picker the query log, the timeline and "why slow" share.
 *
 * `load` throws: whether a workspace with no listable databases is an error
 * is each caller's decision, and they decide differently.
 */
export function useDbTargets() {
  const targets = ref([]);

  /**
   * Only the ones that can answer, which is now all four this app runs.
   *
   * The list is a filter rather than a greyed row: anything else in the
   * workspace — Redis, RabbitMQ, Memcached — keeps no statement log to switch
   * on, and a disabled row invites "why not" for an answer that is a paragraph.
   */
  const usable = computed(() =>
    asList(targets.value).filter((target) => READABLE.includes(target.service))
  );

  async function load() {
    targets.value = asList(await api.dbTargets());
    return targets.value;
  }

  return { targets, usable, load };
}
