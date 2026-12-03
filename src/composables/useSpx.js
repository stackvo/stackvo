import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';

/**
 * php-spx for one project: the extension switch and its build, recording a
 * request or a command, replaying one, the capture permission that makes a
 * POST replayable, and the analysis of a recording.
 *
 * Lifted out of `SpxPane.vue`. What only decides how the pane looks — the
 * sampling periods, the labels, the operation-store watch — stays there.
 *
 * @param {import('vue').Ref<string>} name
 * @param {import('vue').Ref<string>} runtime
 */
export function useSpx(name, runtime) {
  const status = ref(null);
  const error = ref(null);
  /** The action running: `build`, `toggle`, a report key, `open:<key>`… */
  const busy = ref('');

  const path = ref('/');
  const commands = ref([]);
  const command = ref(null);

  /** The recording whose hotspots are open, and what they were. */
  const opened = ref('');
  const analysis = ref(null);

  const reports = computed(() => asList(status.value?.reports));

  /**
   * A recording needs the extension in the container that will serve the
   * request. Asking otherwise sends a request that succeeds and records
   * nothing, which reads as a broken button rather than as a container that
   * predates the switch.
   */
  const recordable = computed(
    () => !!status.value?.enabled && status.value?.active === true && !!status.value?.domain
  );

  async function load() {
    if (runtime.value !== 'php') {
      status.value = null;
      return;
    }
    try {
      status.value = await api.spxStatus(name.value);
      error.value = null;
    } catch (e) {
      // A failed refresh keeps what is on screen: the whole pane hangs off
      // `v-if="status"`, and these refreshes happen while the engine is busiest.
      if (!status.value) return;
      error.value = e;
    }
  }

  /**
   * The commands this project can run, for the second way to record.
   *
   * The same catalogue the quick-command buttons use — the id is the only
   * thing that ever crosses, and the argv is built on the Rust side.
   * Interactive ones are dropped rather than offered and refused: a recording
   * has to finish, and `artisan tinker` ends when somebody types exit.
   */
  async function loadCommands() {
    if (runtime.value !== 'php') {
      commands.value = [];
      return;
    }
    try {
      commands.value = asList(await api.quickCommands(name.value)).filter((c) => !c.interactive);
    } catch {
      // Not an error worth a banner: it costs one of three ways to record, and
      // the pane's own subject is the profiler.
      commands.value = [];
    }
    if (!commands.value.some((c) => c.id === command.value)) {
      command.value = commands.value[0]?.id ?? null;
    }
  }

  /**
   * Not `useAsyncAction`: every action ends in a re-read of the status, and
   * the buttons stay busy until that re-read has landed.
   */
  async function run(what, fn) {
    busy.value = what;
    error.value = null;
    try {
      await fn();
    } catch (e) {
      error.value = e;
    } finally {
      await load();
      busy.value = '';
    }
  }

  function close() {
    opened.value = '';
    analysis.value = null;
  }

  const build = () => run('build', () => api.spxBuild(name.value));
  const toggle = (on) => run('toggle', () => api.spxSet(name.value, on));
  const clear = () =>
    run('clear', async () => {
      await api.spxClear(name.value);
      close();
    });
  const remove = (report) =>
    run(report.key, async () => {
      await api.spxDelete(name.value, report.key);
      if (opened.value === report.key) close();
    });

  const setPeriod = (us) => run('detail', () => api.spxOptions(name.value, us, null));
  const setBuiltins = (on) => run('detail', () => api.spxOptions(name.value, null, on));

  /** The report the last recording produced, so the pane can say what it got. */
  const justRecorded = ref(null);

  const record = () =>
    run('record', async () => {
      justRecorded.value = await api.spxRecordRequest(name.value, path.value);
    });

  /**
   * The same request again, and both recordings side by side.
   *
   * The loop this closes is the commonest one there is — change the code, does
   * the page get faster — and it took four steps: open the site, find the
   * page, come back, hunt for the new recording among twenty.
   *
   * Only a GET can be replayed. The refusal comes back from the backend with
   * its reason in it and is shown as an error rather than as a disabled
   * button, because the reason is the useful part: a recording names the
   * request line and nothing else, so a POST re-sent without its body and its
   * session would be a different request.
   */
  const replayed = ref(null);

  /**
   * K-5 — the snapshot the second run starts from.
   *
   * A captured session made a POST replayable, and what took the old refusal's
   * place is a request that **does the thing again**: a second order, a second
   * charge, a second row. Not a reason to refuse it — somebody replaying a
   * POST is doing it deliberately — but a reason to offer the one thing that
   * makes pressing it twice safe, which this app already has.
   *
   * Never chosen for them. This app cannot know which snapshot holds the state
   * the original ran under, so picking one would be answering a question
   * nobody asked with data it does not have.
   */
  const snapshots = ref([]);
  const startFrom = ref(null);

  /** `{ service, name }` for the backend, or nothing at all. */
  const chosenSnapshot = computed(() => {
    const found = snapshots.value.find((s) => `${s.service}/${s.name}` === startFrom.value);
    return found ? { service: found.service, name: found.name } : undefined;
  });

  async function loadSnapshots() {
    snapshots.value = asList(await api.dbSnapshots().catch(() => []));
  }

  const replay = (report) =>
    run(`replay:${report.key}`, async () => {
      replayed.value = await api.requestReplay(name.value, report.key, chosenSnapshot.value);
    });

  /**
   * The other half: replaying a POST needs the request's cookies and its body,
   * which means writing somebody's session token to disk.
   *
   * So this is a permission and it is drawn as one. Off until pressed, armed
   * in minutes with the length chosen here, and the button that turns it off
   * says how many captures it deleted — because a permission that ends leaving
   * its harvest behind is a permission the person believes ended.
   *
   * Nothing on screen ever shows a captured value. The status call answers
   * with a count of cookie names and a size of body: enough to say *there is
   * something here to replay*, and not a second place the credential exists.
   */
  const capture = ref(null);
  const minutes = ref(15);

  async function loadCapture() {
    capture.value = await api.captureStatus(name.value).catch(() => null);
  }

  const arm = () =>
    run('capture', async () => {
      await api.captureArm(name.value, Number(minutes.value));
      await loadCapture();
    });

  const disarm = () =>
    run('capture', async () => {
      await api.captureDisarm(name.value);
      await loadCapture();
    });

  /**
   * A command recording goes through the operation console, like a build: it
   * can be a test suite. The list is re-read when the operation finishes
   * rather than when this call returns.
   */
  const recordCommand = () => run('command', () => api.spxRecordCommand(name.value, command.value));

  async function open(report) {
    if (opened.value === report.key) {
      close();
      return;
    }
    opened.value = report.key;
    analysis.value = null;
    busy.value = `open:${report.key}`;
    try {
      analysis.value = await api.spxReport(name.value, report.key);
      error.value = null;
    } catch (e) {
      error.value = e;
      close();
    } finally {
      busy.value = '';
    }
  }

  const openedReport = computed(() => reports.value.find((r) => r.key === opened.value) ?? null);

  /** Everything about the previous project dropped, and this one's read. */
  function reload() {
    close();
    justRecorded.value = null;
    capture.value = null;
    replayed.value = null;
    startFrom.value = null;
    load();
    loadCommands();
    loadCapture();
    loadSnapshots();
  }

  /** The extension's control panel or one report, in the system browser. */
  const openInBrowser = (url) => api.openInBrowser(url);

  return {
    status,
    error,
    busy,
    path,
    commands,
    command,
    opened,
    analysis,
    reports,
    recordable,
    justRecorded,
    replayed,
    snapshots,
    startFrom,
    capture,
    minutes,
    openedReport,
    load,
    reload,
    build,
    toggle,
    clear,
    remove,
    setPeriod,
    setBuiltins,
    record,
    replay,
    arm,
    disarm,
    recordCommand,
    open,
    close,
    openInBrowser,
  };
}
