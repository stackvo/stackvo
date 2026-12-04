import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * The acts that operate on the whole stack, and the one busy flag around them.
 *
 * Two screens had the same try/finally: the app bar's start / stop / restart /
 * rebuild everything, and the Settings page's compose-level up / restart /
 * down and regenerate. Both kept a flag that disables every button while one
 * runs and wrote the failure into an error line the page already shows — the
 * caller's, passed in, so a refusal lands where it always did.
 *
 * `busyKey` says which act is in flight, so only the pressed button spins
 * while all of them stay disabled.
 *
 * @param {import('vue').Ref<any>} [error]
 */
export function useStackActions(error = ref(null)) {
  const busy = ref(false);
  /** @type {import('vue').Ref<string | null>} */
  const busyKey = ref(null);

  /**
   * @param {() => any} fn
   * @param {string | null} [key]
   */
  async function run(fn, key = null) {
    error.value = null;
    busy.value = true;
    busyKey.value = key;
    try {
      await fn();
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = false;
      busyKey.value = null;
    }
  }

  /**
   * Rebuild every project's image.
   *
   * A project that failed to build is named on screen afterwards. The console
   * has the output either way, but "which of my twenty" is the question that
   * output does not answer without scrolling.
   */
  const rebuiltFailures = ref([]);

  async function rebuildAll() {
    rebuiltFailures.value = [];
    // `Record<string, unknown>` in the contract; `failed` is a list of names.
    const result = /** @type {{ failed?: any }} */ (await api.projectsBuildAll());
    rebuiltFailures.value = asList(result?.failed);
  }

  /**
   * The four app-bar acts, each confirmed before it runs.
   *
   * All four, not the slowest one. The instinct was to guard only the rebuild
   * because it takes minutes — but stopping every container takes every site
   * on the machine down *now*, and starting them again is a different act
   * rather than an undo. Guarding the slow one and not the abrupt one would
   * have put the dialog in front of the wrong button.
   *
   * `verb` is which of the toolbar's own labels the dialog's button carries:
   * it says the verb it is confirming rather than "OK", which is what makes
   * the second press read as the same act as the first.
   */
  const CONFIRMED = {
    start: {
      message: 'quickActions.confirmStart',
      color: 'success',
      verb: 'quickActions.startAll',
      run: () => api.containersStartAll(),
    },
    stop: {
      message: 'quickActions.confirmStop',
      color: 'error',
      verb: 'quickActions.stopAll',
      run: () => api.containersStopAll(),
    },
    restart: {
      message: 'quickActions.confirmRestart',
      color: 'warning',
      verb: 'quickActions.restart',
      run: () => api.containersRestartAll(),
    },
    rebuild: {
      message: 'quickActions.confirmRebuild',
      color: 'info',
      verb: 'quickActions.rebuildAll',
      run: rebuildAll,
    },
  };

  /**
   * What is waiting on the confirmation dialog, or null.
   *
   * One `pending` rather than a flag per button: what is being confirmed is a
   * function and a sentence, and four booleans would be four ways for two of
   * them to be true at once. Holds translation keys; the dialog translates.
   */
  const pending = ref(null);
  const pendingAct = computed(() => (pending.value ? CONFIRMED[pending.value] : null));

  /** @param {'start' | 'stop' | 'restart' | 'rebuild'} key */
  function ask(key) {
    pending.value = key;
  }

  function cancel() {
    pending.value = null;
  }

  function confirm() {
    const key = pending.value;
    pending.value = null;
    if (key) run(CONFIRMED[key].run, key);
  }

  /** Settings' compose-level verbs: these regenerate and recreate. */
  const composeUp = () => api.composeUp('minimal', []);
  const composeRestart = () => api.composeRestart();
  const composeDown = () => api.composeDown();
  const regenerate = () => api.generateRun('all');

  /**
   * The native folder picker, validated and persisted on the Rust side in one
   * command, so a wrong folder is rejected with a reason rather than silently
   * accepted. Resolves to the new workspace, or null when nothing was picked.
   */
  const pickWorkspace = () => api.workspacePick();

  return {
    run,
    busy,
    busyKey,
    error,
    pending,
    pendingAct,
    ask,
    cancel,
    confirm,
    rebuiltFailures,
    composeUp,
    composeRestart,
    composeDown,
    regenerate,
    pickWorkspace,
  };
}
