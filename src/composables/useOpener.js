import { api } from '@/lib/ipc';

/**
 * Handing a folder or an address to the desktop.
 *
 * Three settings panes had a button that did this straight from the template —
 * the log folder, the workspace folders, the proxy dashboard — which put a
 * boundary call in markup where nothing type-checks it.
 */
export function useOpener() {
  /** @param {string} path */
  const openFolder = (path) => api.openFolder(path);
  /** @param {string} url */
  const openInBrowser = (url) => api.openInBrowser(url);
  return { openFolder, openInBrowser };
}
