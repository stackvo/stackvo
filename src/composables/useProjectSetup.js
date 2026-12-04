import { api } from '@/lib/ipc';

/**
 * Creating a project and editing its manifest: the catalogue the form offers,
 * validation against the same schema a write is checked with, and the ways a
 * project comes to exist — a blank form, a framework installer, a clone.
 *
 * The boundary half of `NewProjectDrawer` and `ProjectSettingsSheet`; both
 * keep their own form and error line. Every call throws.
 */
export function useProjectSetup() {
  const catalog = () => api.catalogGet();
  const gitAvailable = () => api.gitAvailable();

  /** @param {string} name @param {any} spec */
  const validate = (name, spec) => api.projectValidate(name, spec);
  /** @param {string} name */
  const readManifest = (name) => api.projectManifestRead(name);
  /** @param {string} name @param {any} spec */
  const writeManifest = (name, spec) => api.projectManifestWrite(name, spec);

  /** @param {any} spec */
  const create = (spec) => api.projectCreate(spec);
  /** @param {string} url @param {string | null} name */
  const clone = (url, name) => api.projectClone(url, name);
  /** @param {string} name */
  const register = (name) => api.projectRegister(name);
  /**
   * @param {string} name
   * @param {Parameters<typeof api.projectScaffold>[1]} template one of the
   *   framework ids the drawer's template cards offer.
   */
  const scaffold = (name, template) => api.projectScaffold(name, template);
  /** @param {string} name @param {any} overrides */
  const adopt = (name, overrides) => api.projectAdopt(name, null, overrides);

  return {
    catalog,
    gitAvailable,
    validate,
    readManifest,
    writeManifest,
    create,
    clone,
    register,
    scaffold,
    adopt,
  };
}
