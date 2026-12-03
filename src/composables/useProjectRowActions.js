import { ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { useRouter } from 'vue-router';
import { api } from '@/lib/ipc';
import { useAppStore } from '@/stores/app';
import { useInventoryStore } from '@/stores/inventory';
import { useOperationsStore } from '@/stores/operations';
import { useProjectActions } from '@/composables/useProjectActions';

/**
 * What a row of the projects table can do: its columns' buttons and the
 * overflow menu at the end of it, from one place.
 *
 * Lifted out of `Projects.vue` so the page owns markup and nothing else. The
 * error ref is the caller's, as with `useProjectActions`; the two acts that
 * open something the page owns — the hosts review and the delete dialog — are
 * handed back through `onFixHosts` and `onDelete`.
 *
 * @param {import('vue').Ref<any>} [error]
 * @param {{ onFixHosts?: (domain: string) => void, onDelete?: (project: any) => void }} [hooks]
 */
export function useProjectRowActions(error = ref(null), { onFixHosts, onDelete } = {}) {
  const { t } = useI18n();
  const router = useRouter();
  const inventory = useInventoryStore();
  const ops = useOperationsStore();
  const app = useAppStore();

  /**
   * The terminal the user chose in Settings, on this container.
   *
   * There used to be a second, in-app terminal in a dialog. Two terminals with
   * different behaviour for the same button is a coin toss for the reader, and
   * the external one is the one with scrollback, tabs and a profile.
   */
  const projectActions = useProjectActions(error);
  const { openTerminal } = projectActions;

  /**
   * Run a row action with the row marked busy.
   *
   * On success the flag is left for the event stream to clear, which is what
   * keeps the row honest when something else acts on the project — another
   * window, the watcher, a container that stopped on its own.
   *
   * That only works if `fn` runs a command whose events carry **the project's
   * own name** as their subject. Start, stop, restart, build and delete all do.
   * A command that reports under something else has to clear the flag itself —
   * see `regenerate`.
   */
  const act = (project, fn) => projectActions.act(project.name, fn);

  /** The columns' own acts, which the menu below offers by name as well. */
  const build = (project) => act(project, (n) => api.projectBuild(n));
  const start = (project) => act(project, (n) => api.projectStart(n));
  const stop = (project) => act(project, (n) => api.projectStop(n));
  const restart = (project) => act(project, (n) => api.projectRestart(n));
  const openSite = (project) => api.openInBrowser(`https://${project.domain}`);

  /** What the delete dialog asked for, once it has been confirmed. */
  const remove = (project, withFiles) => act(project, (n) => api.projectDelete(n, withFiles));

  /**
   * Re-render the generated tree after a manifest changed underneath us.
   *
   * Not a plain `act`, and the reason is the subject. `generate_run` reports under the
   * SCOPE it was handed — every one of its events carries `"projects"` — so the
   * flag `act` sets under the project's name has nothing coming to clear it. The
   * regenerate finished, said so, and the row's button spun for ever.
   *
   * Settled here instead, which is sound because `generate_run`
   * awaits the whole render before it resolves: the promise settling means the
   * files are written, not that the work was accepted.
   *
   * The badge needs no clearing. It is `item.generatedStale`, measured from the
   * files, so reloading the list after a successful render is what turns it off
   * — and a render that failed leaves it on, which is correct and used not to
   * be: `act` swallows the error, so the marker came off either way.
   */
  function regenerate(project) {
    return projectActions.act(project.name, () => api.generateRun('projects'), {
      after: () => inventory.loadProjects(),
      settle: true,
    });
  }

  /**
   * The stale-manifest badge does whichever half is actually outstanding.
   *
   * It used to regenerate, always, and that was the weaker of the two acts: a
   * project with an image already built keeps running the old one, so the files
   * on disk agree with `stackvo.json`, the badge goes out, and the container is
   * still the thing it was. The badge said "changed — regenerate to apply it",
   * and regenerating did not apply it.
   *
   * So: built means rebuild — regenerate, build the image, recreate the container
   * — and unbuilt means regenerate, because there is nothing to rebuild yet and
   * pulling a base image is not what a badge click should start.
   */
  function applyChange(project) {
    if (!project.built) return regenerate(project);
    return build(project);
  }

  /**
   * Hand a project's directory to something outside the app.
   *
   * Reported rather than swallowed: "open in editor" fails on a machine with no
   * editor configured, and a menu item that does nothing at all and says nothing
   * at all is indistinguishable from one that worked silently.
   */
  async function reveal(fn, project) {
    error.value = null;
    try {
      await fn(project.path);
    } catch (e) {
      error.value = e;
    }
  }

  /**
   * Everything a row can do, in words, for the overflow menu at the end of it.
   *
   * The conditions are the columns' own and are read from the same item, because
   * a menu that offers a restart on a stopped container — or hides a rebuild the
   * column beside it is showing — is a menu that has to be kept in step by hand.
   * Written once here, both the row and the menu answer from it.
   *
   * `divider: true` entries are rendered as rules rather than items. The
   * destructive one is below a rule and last, which is the only placement that
   * survives somebody opening this menu quickly.
   *
   * One thing on the detail page's toolbar is deliberately not here: the quick
   * commands — artisan, composer, npm. They are read out of each project's own
   * files, so offering them on a row would mean fetching a command catalogue per
   * project for a table nobody has opened a menu on yet, and they would arrive as
   * a menu inside a menu. They stay where the project is already loaded.
   */
  function rowActions(item) {
    const busy = ops.isBusy(item.name);
    const out = [];

    // The control column's three states, which are one button that means a
    // different thing in each. Named, they stop being one button.
    if (!item.built) {
      out.push({
        key: 'build',
        icon: 'mdi-hammer-wrench',
        title: t('projectsView.menu.build'),
        disabled: busy || !app.engineUp || !item.manifestValid,
        run: () => build(item),
      });
    } else if (item.running) {
      out.push({
        key: 'stop',
        icon: 'mdi-stop',
        title: t('projectsView.menu.stop'),
        disabled: busy,
        run: () => stop(item),
      });
    } else {
      out.push({
        key: 'start',
        icon: 'mdi-play',
        title: t('projectsView.menu.start'),
        disabled: busy || !app.engineUp,
        run: () => start(item),
      });
    }

    if (item.running) {
      out.push({
        key: 'restart',
        icon: 'mdi-restart',
        title: t('projectsView.menu.restart'),
        disabled: busy,
        run: () => restart(item),
      });
    }

    if (item.built) {
      out.push({
        key: 'rebuild',
        icon: 'mdi-hammer-wrench',
        title: t('projectsView.rebuild'),
        disabled: busy || !app.engineUp || !item.manifestValid,
        run: () => build(item),
      });
    }

    // Never had a column. It was a small blue icon beside the domain that you had
    // to know was clickable, which is not a way to offer the act that makes a
    // changed manifest take effect.
    if (item.generatedStale) {
      out.push({
        key: 'apply',
        icon: 'mdi-sync-alert',
        title: t('projectsView.menu.apply'),
        disabled: busy,
        run: () => applyChange(item),
      });
    }

    out.push({ key: 'sep-open', divider: true });

    if (item.domain && item.running && item.domainConfigured) {
      out.push({
        key: 'open',
        icon: 'mdi-open-in-new',
        title: t('projectsView.colOpen'),
        run: () => openSite(item),
      });
    }

    // Same condition as the hosts warning beside the domain, and the same fix.
    if (item.domain && !item.domainConfigured) {
      out.push({
        key: 'hosts',
        icon: 'mdi-alert-circle',
        colour: 'warning',
        title: t('projectsView.menu.fixHosts'),
        run: () => onFixHosts?.(item.domain),
      });
    }

    // The two the detail page's toolbar had and this row did not. Both act on
    // `path`, which the row has been carrying since `projects_list` first
    // answered — there was nothing to fetch, only nothing offering them.
    out.push({
      key: 'editor',
      icon: 'mdi-code-tags',
      title: t('detail.openInEditor'),
      run: () => reveal((path) => api.openInEditor(path), item),
    });

    out.push({
      key: 'folder',
      icon: 'mdi-folder-open',
      title: t('detail.openFolder'),
      run: () => reveal((path) => api.openFolder(path), item),
    });

    if (item.running) {
      out.push({
        key: 'terminal',
        icon: 'mdi-console',
        title: t('detail.externalTerminal'),
        run: () => openTerminal(item),
      });
    }

    out.push({
      key: 'detail',
      icon: 'mdi-open-in-app',
      title: t('projectsView.colDetail'),
      run: () => router.push(`/projects/${item.name}`),
    });

    out.push({ key: 'sep-delete', divider: true });
    out.push({
      key: 'delete',
      icon: 'mdi-delete',
      colour: 'error',
      title: t('projectsView.colDelete'),
      disabled: busy,
      run: () => onDelete?.(item),
    });

    return out;
  }

  return {
    act,
    build,
    start,
    stop,
    restart,
    openSite,
    openTerminal,
    remove,
    applyChange,
    rowActions,
    error,
  };
}
