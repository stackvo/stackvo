import { api } from '@/lib/ipc';

/**
 * What closing the window does: hide to the tray, quit, or stop the stack and
 * quit — and whether to remember the answer, which is the same preference the
 * Settings page edits. Rust applies it; `tray` hides the window and the other
 * two exit the process.
 */
export function useWindowClose() {
  /**
   * @param {'tray' | 'quit' | 'stopAndQuit'} action
   * @param {boolean} remember
   */
  const choose = (action, remember) => api.windowCloseAction(action, remember);
  return { choose };
}
