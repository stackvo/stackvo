import { computed, ref } from 'vue';
import { useAppStore } from '@/stores/app';
import { usePrefsStore } from '@/stores/prefs';

/**
 * Which full-window screen, if any, stands in front of the app.
 *
 * Five of them, in a fixed order, and the order is the design: requirements,
 * catalogue, migration, bootstrap, and the introduction last. Each is asked
 * only once every screen before it has nothing to say.
 *
 * - **requirements** — the shell is down to the gate and nothing else. Every
 *   control in the bar and the rails acts on a workspace or a daemon that is
 *   the very thing missing, so one screen with one instruction on it is the
 *   honest shape for "this cannot run yet".
 * - **catalogue** — between the requirements and the bootstrap on purpose.
 *   Bootstrap writes the compose files; on a machine with no catalogue there
 *   are no services to write, and the first thing the user would see is a
 *   dashboard that works and is empty with no sentence saying why.
 * - **migration** — the handover from `.env` to the instance table. It needs
 *   the catalogue, because a migration resolves each service to a *package*,
 *   and it comes before the bootstrap, because this decides what the stack is
 *   made of. The `.env` branch of the renderer no longer exists, so this is the
 *   one screen a workspace cannot get a working stack past.
 * - **bootstrap** — whether the stack still has to be assembled.
 * - **tour** — the only one that is not a gate: it arrives once the stack is up
 *   and can be left at any point. Being introduced to a feature you cannot
 *   reach yet is worse than not being introduced.
 *
 * The `done` flags are session flags rather than a second read of the
 * workspace: every one of these screens can be left by skipping past it, and
 * without them that would bounce straight back to the same screen. `tourSeen`
 * lives in preferences, because "once" has to survive a restart; `tourDone` is
 * its session half, since the preference is written asynchronously and the
 * screen should leave the moment somebody dismisses it.
 */
export function useShellGates() {
  const app = useAppStore();
  const prefsStore = usePrefsStore();

  const done = {
    catalogue: ref(false),
    migration: ref(false),
    bootstrap: ref(false),
    tour: ref(false),
  };

  const gated = computed(() => !app.booting && !!app.preflight && !app.preflight.ready);

  const ready = () => !app.booting && !!app.workspace;

  const needsCatalogue = computed(
    () =>
      !gated.value && ready() && app.workspace.catalogueFetched === false && !done.catalogue.value
  );

  const needsMigration = computed(
    () =>
      !gated.value &&
      !needsCatalogue.value &&
      ready() &&
      app.workspace.migrationPending === true &&
      !done.migration.value
  );

  const needsBootstrap = computed(
    () =>
      !gated.value &&
      !needsCatalogue.value &&
      !needsMigration.value &&
      ready() &&
      !app.workspace.bootstrapped &&
      !done.bootstrap.value
  );

  const needsTour = computed(
    () =>
      !gated.value &&
      !needsCatalogue.value &&
      !needsMigration.value &&
      !needsBootstrap.value &&
      ready() &&
      // The file and not `prefs?.tourSeen`: the preferences are read after the
      // boot, so before they land the optional chain answers `undefined !==
      // true` — true — and the tour would flash on every launch for somebody
      // who had already dismissed it.
      !!prefsStore.prefs &&
      prefsStore.prefs.tourSeen !== true &&
      !done.tour.value
  );

  /**
   * Neither full-window screen wants the shell around it: the bar acts on a
   * stack that is not running yet and the rails list projects nobody can open.
   */
  const chromeHidden = computed(
    () =>
      gated.value ||
      needsCatalogue.value ||
      needsMigration.value ||
      needsBootstrap.value ||
      needsTour.value
  );

  /** @param {'catalogue' | 'migration' | 'bootstrap' | 'tour'} which */
  function finish(which) {
    done[which].value = true;
  }

  return {
    gated,
    needsCatalogue,
    needsMigration,
    needsBootstrap,
    needsTour,
    chromeHidden,
    finish,
  };
}
