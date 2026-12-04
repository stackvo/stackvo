import { ref, unref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * One project as its detail page reads it: the project, its container, and
 * the manifest text the configuration tab edits — plus the few acts on it that
 * are not lifecycle verbs.
 *
 * The page orchestrates *when* these run (its `load` also feeds the stats and
 * the quick commands); this owns the boundary. Every failure lands on the
 * page's own error line, passed in.
 *
 * @param {import('vue').MaybeRef<string>} name
 * @param {import('vue').Ref<any>} [error]
 */
export function useProjectDetail(name, error = ref(null)) {
  const project = ref(null);
  const details = ref(null);

  const manifestText = ref('');
  const manifestDirty = ref(false);
  const manifestSaving = ref(false);

  /** Read the project. Rejects when it cannot be read. */
  async function read() {
    project.value = await api.projectGet(unref(name));
    return project.value;
  }

  /**
   * Read the manifest fresh rather than trusting the list payload: the file may
   * have changed on disk since the inventory was loaded — and the Xdebug pane
   * rewrites it, which is what it reports as `changed`.
   */
  async function reloadManifest() {
    try {
      manifestText.value = await api.projectManifestText(unref(name));
      manifestDirty.value = false;
    } catch {
      manifestText.value = '';
    }
  }

  /**
   * The container's inspect data. A container that was never built has none;
   * that is a state to render, not an error to shout about.
   *
   * @param {string} container
   */
  async function inspect(container) {
    try {
      details.value = await api.containerInspect(container);
    } catch (e) {
      details.value = null;
      if (e.code && e.code !== 'NOT_FOUND') error.value = e;
    }
  }

  /** @param {() => any} after what re-reads the page once the file is written. */
  async function saveManifest(after) {
    error.value = null;
    manifestSaving.value = true;
    try {
      await api.projectManifestWrite(unref(name), JSON.parse(manifestText.value));
      manifestDirty.value = false;
      await after();
    } catch (e) {
      error.value = e;
    } finally {
      manifestSaving.value = false;
    }
  }

  /** Open the project folder in the user's editor. */
  async function openInEditor() {
    error.value = null;
    try {
      await api.openInEditor(project.value.path);
    } catch (e) {
      error.value = e;
    }
  }

  /** The project directory in the system's own file manager. */
  async function openFolder() {
    error.value = null;
    try {
      await api.openFolder(project.value.path);
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * Bring up the services this project declares, after they were switched on —
   * as an `fn` for `act`.
   *
   * `custom` with the declared ids rather than the `services` profile, which
   * would start everything the workspace has enabled. A project asked for its
   * own list and starting somebody else's Kafka alongside it is not what the
   * button said.
   *
   * Regenerate first for the reason `applyManifest` gives: the compose files
   * were rendered from a `.env` that did not have these services in it, so
   * bringing them up without regenerating starts nothing and reports success.
   *
   * @param {string[]} services
   */
  const startRequired = (services) => async () => {
    await api.generateRun('all');
    await api.composeUp('custom', services);
  };

  /**
   * Make the running project match the manifest: regenerate, then rebuild — as
   * an `fn` for `act`.
   *
   * Both, in that order. `compose up --build` on its own rebuilds from the
   * Dockerfile already on disk, and that file was rendered from the manifest as
   * it read before the edit — so skipping the generate step produces a build
   * that succeeds and changes nothing, which is worse than one that fails.
   */
  async function applyManifest() {
    await api.generateRun('projects');
    await api.composeUpProject(unref(name));
  }

  return {
    project,
    details,
    manifestText,
    manifestDirty,
    manifestSaving,
    read,
    reloadManifest,
    inspect,
    saveManifest,
    openInEditor,
    openFolder,
    startRequired,
    applyManifest,
  };
}
