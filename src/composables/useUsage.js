import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { usePrefsStore } from '@/stores/prefs';

/**
 * What Docker cost on this machine today, and the budgets set against it.
 *
 * Lifted out of `UsageToday` so the card owns markup and nothing else. Per
 * call: one card reads it. The budgets live in `preferences.json` under
 * `usageBudgets` and go through the prefs store, which owns that file.
 */
export function useUsage() {
  const prefs = usePrefsStore();
  const report = ref(null);
  const error = ref(null);
  const budgets = ref({});
  const rows = computed(() => asList(report.value?.rows));

  async function load() {
    try {
      report.value = await api.usageReport();
      error.value = null;
    } catch (e) {
      // Kept on screen rather than blanking the card: "I could not read the
      // record" and "nothing has run today" are different answers.
      error.value = e;
    }
  }

  async function loadBudgets() {
    // A preferences file that cannot be read answers as an empty one: a card
    // with no budgets on it, which is what a machine with none set looks like.
    budgets.value = (await prefs.load())?.usageBudgets ?? {};
  }

  /**
   * Store the whole map. `prefs_set` merges shallowly, so sending one
   * project's entry would clear everybody else's.
   */
  async function saveBudgets(next) {
    await prefs.set({ usageBudgets: next });
    budgets.value = next;
  }

  return { report, rows, error, budgets, load, loadBudgets, saveBudgets };
}
