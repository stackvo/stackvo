import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * A snippet run once in the project's container, through whichever runner the
 * project has (`tinker`, `rails runner`, `node -e`…), and the snippets kept.
 *
 * Lifted out of `ReplPane.vue`.
 */
export function useRepl(name) {
  const runners = ref([]);
  const runner = ref(null);
  const code = ref('');
  const result = ref(null);
  const history = ref([]);
  const { run: start, busy, error } = useAsyncAction();

  const current = computed(() => runners.value.find((r) => r.id === runner.value) ?? null);

  /**
   * Laravel's `--execute` does not echo the value of the last expression the
   * way the interactive REPL does — measured, and it is the one thing about
   * this that surprises somebody who knows `tinker`. Said for every booted
   * runner rather than only Laravel, because the same is true of
   * `bin/rails runner` and `manage.py shell -c`.
   */
  const needsPrinting = computed(() => current.value?.booted === true);

  const exitOk = computed(() => result.value?.exitCode === 0);

  async function load() {
    error.value = null;
    try {
      runners.value = asList(await api.replRunners(name.value));
      if (!runners.value.some((r) => r.id === runner.value)) {
        runner.value = runners.value[0]?.id ?? null;
      }
      history.value = asList(await api.replHistory(name.value));
    } catch (e) {
      error.value = e;
      runners.value = [];
    }
  }

  async function run() {
    if (!runner.value || !code.value.trim() || busy.value) return;
    await start(async () => {
      try {
        result.value = await api.replRun(name.value, runner.value, code.value);
        history.value = asList(await api.replHistory(name.value));
      } catch (e) {
        // The previous run's output is cleared with it: leaving it under a new
        // error would read as the result of the thing that just failed.
        result.value = null;
        throw e;
      }
    });
  }

  /** Put a remembered snippet back in the editor, with the runner it ran under. */
  function recall(snippet) {
    code.value = snippet.code;
    if (runners.value.some((r) => r.id === snippet.runner)) runner.value = snippet.runner;
  }

  async function forget() {
    try {
      history.value = asList(await api.replHistoryClear(name.value));
    } catch (e) {
      error.value = e;
    }
  }

  return {
    runners,
    runner,
    code,
    result,
    history,
    busy,
    error,
    current,
    needsPrinting,
    exitOk,
    load,
    run,
    recall,
    forget,
  };
}
