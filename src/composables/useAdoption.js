import { computed, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { api, asList } from '@/lib/ipc';
import { useInventoryStore } from '@/stores/inventory';

/**
 * The tools a person can point at (L).
 *
 * All seven, and two of them are only reachable this way: Valet is a composer
 * package on PATH and Sail is one inside each project, so neither has an
 * installation directory for the scan to find. The list used to be the two that
 * were written first — which meant somebody whose MAMP is not in
 * /Applications had no way to say so.
 *
 * Held against the Rust list by `foreign_import.rs`, because that failure is
 * silent in both directions: an id here the backend refuses is a button that
 * errors, and a source the backend reads with no id here is a tool nobody can
 * point at.
 */
export const IMPORT_SOURCES = ['xampp', 'laragon', 'mamp', 'valet', 'sail', 'herd', 'ddev'];

/**
 * Code on this machine StackVo is not running: folders under the projects
 * directory with no `stackvo.json`, sites belonging to XAMPP, Laragon and the
 * rest, and a folder's own `docker-compose.yml` read before adopting it.
 *
 * Lifted out of `Projects.vue`, whose overflow menu and `UnmanagedDialog` both
 * read it. The error ref is the caller's — pass the one the page already shows
 * — so a refusal lands where it did before, including behind the dialog.
 *
 * @param {import('vue').Ref<any>} [error]
 */
export function useAdoption(error = ref(null)) {
  const { t } = useI18n();
  const inventory = useInventoryStore();

  /**
   * Folders under `projects/` with no `stackvo.json`.
   *
   * Behind the overflow menu now, with a count on the button. They used to sit
   * as a strip above the table, and the reason for that was real — they are
   * invisible everywhere else in the app, which is exactly why they accumulate;
   * on the checkout this was first written against there were eleven of them,
   * three of which were Laravel applications.
   *
   * What paid for the move is that the strip cost every reader vertical space on
   * every visit for a job most people do once. The count is the half worth
   * keeping: a badge still says "there are eleven", so the thing that must not
   * become invisible does not, and the panels themselves are one click away
   * rather than permanently above the table.
   */
  const adoptable = ref([]);
  const adopting = ref(null);

  async function loadAdoptable() {
    try {
      adoptable.value = asList(await api.projectAdoptable());
    } catch {
      // A missing workspace is already reported by the requirements gate.
      adoptable.value = [];
    }
  }

  /**
   * Sites belonging to XAMPP or Laragon.
   *
   * Beside the adoptable folders rather than in a wizard of its own: both
   * questions are "there is code on this machine StackVo is not running", so
   * they share one panel and one entry point.
   */
  const installs = ref([]);
  const importing = ref(null);
  const importMove = ref(false);

  /**
   * The panel both of them live in.
   *
   * A dialog rather than a menu full of expansion panels: adopting is a decision
   * per folder, made against evidence — the detected runtime, the files it was
   * read from, the size of what would be copied — and a menu that has to stay
   * open while you read three lines per row and then flip a destructive switch
   * is a menu being used as a window.
   */
  const unmanagedOpen = ref(false);

  /**
   * What the button's badge counts.
   *
   * Sites already taken are left out: they are listed so you can see the import
   * worked, not because there is anything left to do about them, and counting
   * them would leave the badge showing a number that no amount of work clears.
   */
  const unmanagedCount = computed(
    () =>
      adoptable.value.length +
      installs.value.reduce((n, i) => n + i.sites.filter((s) => !s.taken).length, 0)
  );

  /**
   * Only the installations that turned something up.
   *
   * A scan records the tool it found even when there is nothing under it, and a
   * heading reading "0 sites from laragon" answers a question nobody asked. Used
   * for the dialog's emptiness too: an install with no sites is not content.
   */
  const importedInstalls = computed(() => installs.value.filter((i) => i.sites.length));

  /**
   * An installation somewhere the well-known paths do not look.
   *
   * The defaults are installer defaults and people move things — and without
   * this the answer for somebody with XAMPP on a second drive is "StackVo says I
   * do not have XAMPP", which is worse than no scan at all.
   *
   * @param {Parameters<typeof api.importsScanAt>[0]} source one of `IMPORT_SOURCES`
   */
  async function pickInstall(source) {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const path = await open({ directory: true, multiple: false });
    if (!path) return;

    error.value = null;
    try {
      const found = await api.importsScanAt(source, path);
      if (!found) {
        error.value = { code: 'NOT_FOUND', message: t('imports.notThere', { source }) };
        return;
      }
      // Replaces a previous answer for the same path rather than stacking, so
      // pointing at the same folder twice does not list its sites twice.
      installs.value = [...installs.value.filter((i) => i.path !== found.path), found];
      // The scan can be started from the menu, where the panel that holds the
      // result is not on screen. Finding sites and showing nothing reads as the
      // folder having been rejected.
      unmanagedOpen.value = true;
    } catch (e) {
      error.value = e;
    }
  }

  async function loadImports() {
    try {
      installs.value = asList(await api.importsScan());
    } catch {
      // Nothing installed is the ordinary case, not a failure to report.
      installs.value = [];
    }
  }

  /**
   * Copy the site in, then adopt it exactly as any other folder is adopted.
   *
   * Two calls rather than one command that does both, and deliberately: adoption
   * already validates the manifest, applies the name rules and asks the schema
   * whether the result is legal. An importer with its own manifest writer would
   * be a second set of those rules to keep in step.
   */
  async function importSite(install, site) {
    importing.value = site.path;
    error.value = null;
    try {
      await api.importsTake(site.path, site.name, importMove.value);
      // The domain only when the other tool actually said one. Laragon writes a
      // vhost per site; XAMPP serves by path, so there is nothing to carry and
      // adoption falls back to the suffix like every other project.
      await api.projectAdopt(site.name, null, site.domain ? { domain: site.domain } : undefined);
      await Promise.all([inventory.loadProjects(), loadAdoptable(), loadImports()]);
    } catch (e) {
      error.value = e;
    } finally {
      importing.value = null;
    }
  }

  async function adopt(folder) {
    adopting.value = folder.name;
    error.value = null;
    try {
      // No spec: the Rust side re-detects and validates against the same schema
      // project_create uses. Passing the detection back would let a stale reading
      // from before an edit be the thing that gets written.
      await api.projectAdopt(folder.name);
      await Promise.all([inventory.loadProjects(), loadAdoptable()]);
    } catch (e) {
      error.value = e;
    } finally {
      adopting.value = null;
    }
  }

  /**
   * Every folder in the list, in one press.
   *
   * The park half. The list is already the park — the project directory
   * is what Herd and Valet mean by one, and every child of it is here with its
   * detected runtime beside it. What was missing is that adopting them was one
   * click per row, and the machine this was written against had eleven.
   *
   * One call rather than a loop over `adopt`, and the difference is not
   * ergonomic: each adoption regenerates the whole projects scope under a global
   * lock and can raise the system password prompt for its hosts entry, so eleven
   * calls are eleven full generates and up to eleven prompts. The batch writes
   * every manifest first, generates once, and writes the hosts file once.
   *
   * The ones with nothing in them are left out here as well as skipped there.
   * The backend has to defend itself — the CLI and the MCP server reach the same
   * command — but sending a folder we already know will be passed over would
   * report a skip the user could not have avoided.
   */
  const adoptingAll = ref(false);
  const adoptReport = ref(null);

  const adoptableWithFiles = computed(() => adoptable.value.filter((f) => f.hasFiles));

  async function adoptAll() {
    const names = adoptableWithFiles.value.map((f) => f.name);
    if (!names.length) return;

    adoptingAll.value = true;
    error.value = null;
    adoptReport.value = null;
    try {
      const batch = await api.projectAdoptMany(names);
      // Kept only when there is something to say. All of them adopted is what
      // the emptied list already shows, and a summary repeating it is a line
      // people learn to dismiss without reading.
      const passed = asList(batch.results).filter((r) => r.outcome !== 'adopted');
      adoptReport.value = passed.length ? { adopted: batch.adopted, passed } : null;
      await Promise.all([inventory.loadProjects(), loadAdoptable()]);
    } catch (e) {
      error.value = e;
    } finally {
      adoptingAll.value = false;
    }
  }

  /**
   * Reading a folder's own `docker-compose.yml` before adopting it.
   *
   * Detection reads the code and gets runtime, framework and document root. The
   * compose file records what its author decided — the PHP version, the domain,
   * the extensions, and the backing services, which no marker file states at all.
   * Adopting without it produces a project that builds and then cannot reach its
   * database.
   *
   * Reviewed before applied: the diff covers a manifest *and* somebody's `.env`,
   * which is more than an adoption has ever written in one go.
   */
  const migration = ref(null);
  const migrationFor = ref('');
  const migrationBusy = ref(false);

  async function scanCompose(folder) {
    migrationBusy.value = true;
    error.value = null;
    migrationFor.value = folder.name;
    try {
      migration.value = await api.migrateScan(folder.name);
    } catch (e) {
      migration.value = null;
      migrationFor.value = '';
      error.value = e;
    } finally {
      migrationBusy.value = false;
    }
  }

  async function applyMigration() {
    migrationBusy.value = true;
    error.value = null;
    try {
      await api.migrateApply(migrationFor.value);
      migration.value = null;
      migrationFor.value = '';
      await Promise.all([inventory.loadProjects(), loadAdoptable()]);
    } catch (e) {
      error.value = e;
    } finally {
      migrationBusy.value = false;
    }
  }

  function closeMigration() {
    migration.value = null;
    migrationFor.value = '';
  }

  /** The conclusions worth a row. Anything the file did not state is left out
   *  rather than shown as a blank — an empty cell reads as "it said nothing"
   *  only if you already know the row was optional. */
  const migrationFields = computed(() => {
    const m = migration.value?.migration;
    if (!m) return {};
    const rows = {
      runtime: m.runtime,
      server: m.server,
      phpVersion: m.phpVersion,
      nodeVersion: m.nodeVersion,
      documentRoot: m.documentRoot,
      domain: m.domain,
      extensions: m.extensions.length ? m.extensions.join(', ') : null,
    };
    return Object.fromEntries(Object.entries(rows).filter(([, v]) => v));
  });

  return {
    error,
    adoptable,
    adopting,
    adoptableWithFiles,
    adoptingAll,
    adoptReport,
    installs,
    importedInstalls,
    importing,
    importMove,
    unmanagedOpen,
    unmanagedCount,
    migration,
    migrationFor,
    migrationBusy,
    migrationFields,
    loadAdoptable,
    loadImports,
    pickInstall,
    importSite,
    adopt,
    adoptAll,
    scanCompose,
    applyMigration,
    closeMigration,
  };
}
