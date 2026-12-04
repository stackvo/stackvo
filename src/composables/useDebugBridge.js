import { api, asList } from '@/lib/ipc';

/**
 * The debug bridge's commands, for the dump view: what each project is
 * capturing, the events past a cursor, the capture switch, and clearing.
 *
 * Verbs only. The reader — cursors, the bounded list, the pause — is the
 * view's, because it is how the list is drawn rather than what the bridge is.
 */
export function useDebugBridge() {
  /** Every project and whether it captures; an empty list when unreadable. */
  const overview = () =>
    api
      .debugBridgeOverview()
      .then(asList)
      .catch(() => []);

  /**
   * @param {string} project
   * @param {number} since the cursor: how many events were already read.
   */
  const events = (project, since) => api.debugBridgeEvents(project, since);

  /**
   * @param {string} project
   * @param {boolean} on
   */
  const setCapture = (project, on) => api.debugBridgeSet(project, !!on);

  /** @param {string} project */
  const clear = (project) => api.debugBridgeClear(project);

  /**
   * Open a file in the user's editor; best effort, the row stays either way.
   * @param {string} path
   */
  const openInEditor = (path) => api.openInEditor(path).catch(() => {});

  return { overview, events, setCapture, clear, openInEditor };
}
