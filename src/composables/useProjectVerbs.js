import { api } from '@/lib/ipc';

/**
 * The lifecycle commands a project row, the tray and the detail header send,
 * as `fn(name)`s for `useProjectActions().act`.
 *
 * They were `api.projectStop` and friends straight from templates, in three
 * places, which put boundary calls in markup where nothing type-checks them.
 */
export function useProjectVerbs() {
  /** @param {string} name */
  const start = (name) => api.projectStart(name);
  /** @param {string} name */
  const stop = (name) => api.projectStop(name);
  /** @param {string} name */
  const restart = (name) => api.projectRestart(name);
  /** @param {string} name */
  const build = (name) => api.projectBuild(name);
  /**
   * Remove the project, keeping its files.
   * @param {string} name
   */
  const remove = (name) => api.projectDelete(name, false);
  /**
   * Rebuild and recreate through compose — the act after a manifest or overlay
   * change, which a restart cannot be.
   * @param {string} name
   */
  const composeUp = (name) => api.composeUpProject(name);

  return { start, stop, restart, build, remove, composeUp };
}
