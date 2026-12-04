import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/** The states worth a colour of their own. */
export function stateColor(process) {
  if (process.flapping) return 'warning';
  switch (process.state) {
    case 20:
      return 'success';
    case 200:
      return 'error';
    case 0:
      return undefined;
    default:
      return 'info';
  }
}

/** `1:23:45` from a number of seconds, or the text the transport already had. */
export function uptimeOf(process) {
  if (process.uptime === null || process.uptime === undefined) return process.uptimeText || '';
  const total = Math.max(0, Number(process.uptime));
  const days = Math.floor(total / 86400);
  const hours = String(Math.floor((total % 86400) / 3600)).padStart(2, '0');
  const minutes = String(Math.floor((total % 3600) / 60)).padStart(2, '0');
  const seconds = String(total % 60).padStart(2, '0');
  return days ? `${days}d ${hours}:${minutes}:${seconds}` : `${hours}:${minutes}:${seconds}`;
}

/**
 * The health check on one process, edited in place.
 *
 * Kept out of the pane because the dialog and the rows both need it, and a
 * second copy of "what a check is" is how the two would come to disagree.
 */
export function useChecks(project) {
  const checks = ref([]);
  const editing = ref(null);
  const trying = ref(null);

  async function load() {
    if (!project.value) {
      checks.value = [];
      return checks.value;
    }
    checks.value = asList(await api.supervisorChecks(project.value));
    return checks.value;
  }

  const checkFor = (process) => checks.value.find((c) => c.process === process) ?? null;

  /** Open the form for a process, on the check it already has or a blank one. */
  function open(process) {
    const existing = checkFor(process);
    editing.value = existing
      ? { ...existing }
      : {
          project: project.value,
          process,
          kind: 'http',
          target: '',
          expectStatus: 200,
        };
    trying.value = null;
  }

  function close() {
    editing.value = null;
    trying.value = null;
  }

  const valid = computed(() => Boolean(editing.value?.target?.trim()));

  /** The record the backend stores — a blank status is the default, not a value. */
  function record() {
    const check = { ...editing.value, target: editing.value.target.trim() };
    if (check.kind === 'tcp' || !check.expectStatus) delete check.expectStatus;
    else check.expectStatus = Number(check.expectStatus);
    return check;
  }

  async function save() {
    if (!valid.value) return false;
    checks.value = asList(await api.supervisorCheckSave(record()));
    close();
    return true;
  }

  async function remove(process) {
    checks.value = asList(await api.supervisorCheckRemove(project.value, process));
    close();
    return true;
  }

  /** Try it before it is saved, which is the whole reason the form has a button. */
  async function tryIt() {
    if (!valid.value) return null;
    trying.value = 'running';
    try {
      trying.value = await api.supervisorCheckRun(record());
    } catch (e) {
      trying.value = { ok: false, detail: e?.message ?? String(e), ms: 0 };
    }
    return trying.value;
  }

  return { checks, editing, trying, valid, load, checkFor, open, close, save, remove, tryIt };
}

/**
 * One project's supervisord: its processes, the programs `stackvo.json`
 * declares but the daemon has not picked up, and the daemon-wide verbs.
 *
 * Lifted out of `SupervisorPane.vue`. Polling stays with the pane, which knows
 * whether the container is up.
 */
export function useSupervisor(name) {
  const view = ref(null);
  const error = ref(null);
  /** `${verb}:${target}` for a row, or `'apply'`. */
  const busy = ref(null);
  const daemonResult = ref(null);
  const daemonBusy = ref(null);

  const snapshot = computed(() => view.value?.snapshot ?? null);
  const reach = computed(() => view.value?.reach ?? null);
  const pending = computed(() => view.value?.pending ?? []);
  const stale = computed(() => view.value?.stale ?? []);

  async function load() {
    try {
      view.value = await api.supervisorProject(name.value);
      error.value = null;
    } catch (e) {
      view.value = null;
      error.value = e;
    }
    return view.value;
  }

  async function control(verb, target) {
    busy.value = `${verb}:${target}`;
    error.value = null;
    try {
      await api.supervisorControl(name.value, 'process', verb, target, undefined);
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = null;
      await load();
    }
  }

  /**
   * Push what stackvo.json declares into the running daemon. The answer is the
   * same view `load` fetches, so the banner clears on the daemon's say-so
   * rather than on the pane's.
   */
  async function apply() {
    busy.value = 'apply';
    error.value = null;
    try {
      view.value = await api.supervisorApply(name.value);
    } catch (e) {
      error.value = e;
      await load();
    } finally {
      busy.value = null;
    }
  }

  /**
   * The daemon as a whole: what somebody types at `supervisorctl` when the
   * question is not about one row, and the daemon's own answer, because
   * `queue: added process group` and `ERROR: CANT_REREAD` are the point of
   * asking.
   */
  async function runDaemon(verb) {
    daemonBusy.value = verb;
    error.value = null;
    try {
      daemonResult.value = await api.supervisorDaemon(name.value, verb);
    } catch (e) {
      error.value = e;
    } finally {
      daemonBusy.value = null;
      await load();
    }
  }

  return {
    view,
    error,
    busy,
    daemonResult,
    daemonBusy,
    snapshot,
    reach,
    pending,
    stale,
    load,
    control,
    apply,
    runDaemon,
  };
}

/**
 * One supervised process, opened in the detail sheet: what the daemon says
 * about it, what `stackvo.json` declared, its resources, and its log.
 *
 * `onChanged()` is called after a control verb lands, so the list behind the
 * sheet can re-read. Lifted out of `SupervisorProcessSheet.vue`.
 *
 * @param {import('vue').Ref<string>} project
 * @param {{ onChanged?: () => void }} [options]
 */
export function useSupervisorProcess(project, { onChanged = () => {} } = {}) {
  /** The row the sheet was opened on. */
  const row = ref(null);
  const detail = ref(null);
  const error = ref(null);
  const loading = ref(false);
  const busy = ref(null);

  const lines = ref(500);
  const logText = ref('');
  const logError = ref(null);
  const logLoading = ref(false);

  /**
   * Where the process writes, read out of the block the daemon runs with.
   *
   * The image's own two programs write to the container's stdout, and
   * supervisord cannot read a device back — `supervisorctl tail` on it answers
   * an error, not a log. Knowing that from the config means asking the right
   * thing: the container's own output, which is where those lines are.
   */
  const logFile = computed(
    () => detail.value?.config.find((entry) => entry.key === 'stdout_logfile')?.value ?? null
  );
  const logOnStdout = computed(() => !!logFile.value && logFile.value.startsWith('/dev/'));

  async function load() {
    if (!row.value) return;
    loading.value = true;
    try {
      detail.value = await api.supervisorProcess(project.value, row.value.fullName);
      error.value = null;
    } catch (e) {
      detail.value = null;
      error.value = e;
    } finally {
      loading.value = false;
    }
  }

  async function control(verb, sig) {
    if (!row.value) return;
    busy.value = verb;
    error.value = null;
    try {
      await api.supervisorControl(project.value, 'process', verb, row.value.fullName, sig);
      onChanged();
    } catch (e) {
      error.value = e;
    } finally {
      busy.value = null;
      await load();
    }
  }

  async function readLog() {
    if (!row.value) return;
    logLoading.value = true;
    try {
      logText.value = logOnStdout.value
        ? await api.supervisorStdout(project.value, lines.value)
        : await api.supervisorLog(project.value, row.value.fullName, 'stdout', lines.value);
      logError.value = null;
    } catch (e) {
      logError.value = e;
    } finally {
      logLoading.value = false;
    }
  }

  return {
    row,
    detail,
    error,
    loading,
    busy,
    lines,
    logText,
    logError,
    logLoading,
    logFile,
    logOnStdout,
    load,
    control,
    readLog,
  };
}
