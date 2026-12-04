import { getCurrentScope, onScopeDispose, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { createListeners } from '@/composables/useTauriEvent';

/**
 * One live log stream: opening it, reading its lines, and closing it — the
 * lifecycle `LogView` used to carry beside its markup.
 *
 * Three sources, one stream. The container stream is stdout and stderr; the
 * files under `app_logs` are what the application recorded; and the fanout is
 * the same files across every project at once. All three arrive as
 * `logs:line`, so changing source changes which stream is open and nothing
 * else.
 *
 * Closed with the calling component.
 */
export function useLogStream() {
  const streamId = ref(null);
  const error = ref(null);
  /** Fanout only: which projects are covered, and how much of them. */
  const coverage = ref(null);

  /**
   * The subscriptions of the stream being opened or read, or null.
   *
   * One group per `open`, so a `close()` that lands while an open is still
   * awaiting drops the listeners that arrive later, and the open can tell it
   * has been superseded — by a close, or by a newer open — and close the
   * stream the backend hands it rather than leaving it running with nobody
   * reading.
   */
  let session = null;

  /**
   * Open a stream, closing whichever was open.
   *
   * @param {{ fanout?: boolean, projects?: string[], project?: string, file?: string, container?: string }} target
   *   the fanout (narrowed to `projects` when any are given), one of a
   *   project's files, or a container's own output.
   * @param {(row: object) => void} onLine each line, already shaped for display.
   */
  async function open(target, onLine) {
    close();
    error.value = null;
    coverage.value = null;
    const mine = createListeners();
    session = mine;

    try {
      // Listen before opening, or the first lines race the subscription.
      await mine.on('logs:line', (_name, payload) => {
        if (payload.streamId !== streamId.value) return;
        const { line, stream, container, source: from, historic } = payload;
        onLine({
          text: line,
          stream,
          // The fanout's seed: what each file already held when the tail
          // started. Drawn behind a boundary rather than passed off as output
          // that just arrived — the ordering across files is by file, not time.
          historic: !!historic,
          // Present on the fanout only, where one buffer carries many files.
          project: from ? container : '',
          // What level inheritance is keyed on: a stack frame must take the
          // level of the entry above it *in its own file*, not of whichever
          // project happened to write in between. Doubles as the badge's
          // tooltip, so the separator is one a human reads — safe as a key
          // either way, since `is_safe_name` keeps it out of a project name.
          origin: from ? `${container} · ${from}` : '',
        });
      });

      await mine.on('logs:closed', (_name, payload) => {
        if (payload.streamId === streamId.value) streamId.value = null;
      });

      // Coverage *updates*. The first one comes back from the open call itself,
      // because an event would race this assignment and leave the line blank
      // until the next rediscovery thirty seconds later.
      await mine.on('logs:sources', (_name, payload) => {
        if (payload.streamId !== streamId.value) return;
        coverage.value = payload;
      });
      if (session !== mine) return;

      let opened = null;
      let id;
      if (target.fanout) {
        opened = await api.appLogsAllOpen(target.projects?.length ? [...target.projects] : null);
        id = opened.streamId;
      } else if (target.file) {
        id = await api.appLogOpen(target.project, target.file);
      } else {
        id = await api.containerLogsOpen(target.container, 300, true);
      }

      // Closed or replaced while the open was in flight: this stream is nobody's.
      if (session !== mine) {
        if (id) api.containerLogsClose(id).catch(() => {});
        return;
      }
      streamId.value = id;
      if (opened) coverage.value = opened;
    } catch (e) {
      if (session === mine) error.value = e;
    }
  }

  function close() {
    if (streamId.value) {
      api.containerLogsClose(streamId.value).catch(() => {});
      streamId.value = null;
    }
    session?.dispose();
    session = null;
  }

  /**
   * The log files a stream can follow: every project's for the fanout, one
   * project's otherwise. Never rejects — a project with no log directories is
   * the common case, not a failure.
   *
   * @param {{ fanout?: boolean, project?: string }} scope
   */
  async function listFiles({ fanout, project }) {
    try {
      if (fanout) return asList(await api.appLogsAll());
      if (!project) return [];
      return asList(await api.appLogs(project));
    } catch {
      return [];
    }
  }

  /**
   * Open a file a line names in the user's editor. `open_in_editor` still
   * confines the path to the workspace on the Rust side. A refusal lands in
   * `error`.
   *
   * @param {string} path
   */
  async function openInEditor(path) {
    try {
      await api.openInEditor(path);
    } catch (e) {
      error.value = e;
    }
  }

  if (getCurrentScope()) onScopeDispose(close);

  return { streamId, error, coverage, open, close, listFiles, openInEditor };
}
