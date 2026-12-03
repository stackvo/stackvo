import { computed, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { api, asList } from '@/lib/ipc';
import { confirm } from '@/lib/confirm';
import { useDbTargets } from '@/composables/useDbTargets';
import { useTauriEvent } from '@/composables/useTauriEvent';

/**
 * A filename that sorts chronologically and is legal on every platform.
 *
 * Colons are not allowed in Windows filenames, so the obvious RFC 3339 spelling
 * would produce a backup that cannot be saved on one of the three platforms
 * this ships to.
 */
function stamp() {
  return new Date().toISOString().slice(0, 19).replace(/:/g, '-');
}

/**
 * Backup, restore, named snapshots and moving data into another instance, for
 * the service a sheet is showing.
 *
 * Lifted out of `ServiceDetailSheet` with `ServiceBackupSection`, which owns the
 * markup. The error ref is the sheet's, so a refusal lands on the line it
 * already shows.
 *
 * @param {() => any} service the row being read, or null.
 * @param {import('vue').Ref<any>} [error]
 */
export function useDbBackup(service, error = ref(null)) {
  const { t } = useI18n();

  /**
   * Backup, for the four services that have a dump tool inside their image.
   *
   * Read from `db_targets` rather than matched on the service name here: which
   * engines are supported is the Rust side's answer, and a second list in the UI
   * is a second thing to update when a fifth engine arrives.
   */
  const { targets: dbTargets, load: readTargets } = useDbTargets();
  const dbBusy = ref(null);
  const dbLine = ref('');
  const dbResult = ref('');

  const dbTarget = computed(() =>
    dbTargets.value.find((target) => target.service === service()?.id)
  );

  async function runDb(action, call, path) {
    dbBusy.value = action;
    dbLine.value = '';
    dbResult.value = '';
    error.value = null;
    try {
      await call();
      dbResult.value = t(action === 'dump' ? 'db.dumped' : 'db.restored', { path });
    } catch (e) {
      error.value = e;
    } finally {
      dbBusy.value = null;
    }
  }

  async function dumpDatabase() {
    const { save } = await import('@tauri-apps/plugin-dialog');
    const path = await save({
      defaultPath: `${dbTarget.value.service}-${stamp()}.${dbTarget.value.extension}`,
    });
    if (!path) return;

    const id = service().id;
    await runDb('dump', () => api.dbDump(id, path), path);
  }

  /**
   * Restore, with a copy of what is about to be replaced taken first.
   *
   * The net is on by default because a restore is the one operation here with
   * nothing behind it. It is not unconditional, because a database too broken to
   * dump is exactly the one somebody is restoring over — and a net that cannot be
   * lifted would trap them. So the second question is asked **only** when the
   * copy actually fails, which is where it belongs: nobody should have to answer
   * it on the way past a working one.
   */
  async function restoreWithNet(run) {
    try {
      return await run(true);
    } catch (e) {
      if (!e?.message) throw e;
      const anyway = await confirm(t('db.netFailed', { reason: e.message }), t('db.restore'));
      if (!anyway) throw e;
      return run(false);
    }
  }

  async function restoreDatabase() {
    const { open } = await import('@tauri-apps/plugin-dialog');
    const path = await open({ multiple: false, directory: false });
    if (!path) return;

    // Named, not generic: "are you sure" without saying what gets replaced is a
    // dialog people learn to click through.
    const id = service().id;
    const target = dbTarget.value.database ?? id;
    const ok = await confirm(t('db.confirmRestore', { db: target }), t('db.restore'));
    if (!ok) return;

    await restoreWithNet((net) =>
      runDb('restore', () => api.dbRestore(id, /** @type {string} */ (path), net), path)
    );
  }

  /**
   * Named snapshots, beside the dump-to-a-path buttons above.
   *
   * The difference between the two is worth keeping visible rather than
   * collapsing into one control: a dump goes somewhere the user chose and is
   * theirs to look after, and a snapshot is a name this app remembers and can put
   * back. People want both, and for different reasons.
   */
  const snapshots = ref([]);
  const snapshotName = ref('');
  const snapshotBusy = ref(null);

  const serviceSnapshots = computed(() =>
    snapshots.value.filter((s) => s.service === service()?.id)
  );

  async function loadSnapshots() {
    try {
      snapshots.value = asList(await api.dbSnapshots());
    } catch {
      // A workspace that has never taken one has no directory, which is not a
      // failure worth a red panel in a sheet about something else.
      snapshots.value = [];
    }
  }

  async function takeSnapshot() {
    const name = snapshotName.value.trim();
    if (!name) return;
    snapshotBusy.value = 'take';
    error.value = null;
    try {
      await api.dbSnapshotTake(service().id, name);
      snapshotName.value = '';
      await loadSnapshots();
    } catch (e) {
      error.value = e;
    } finally {
      snapshotBusy.value = null;
    }
  }

  async function restoreSnapshot(snapshot) {
    const id = service().id;
    const target = dbTarget.value?.database ?? id;
    // Named, like the file restore above: "are you sure" without saying what is
    // replaced is a dialog people learn to click through.
    const ok = await confirm(t('db.confirmRestore', { db: target }), t('snapshots.restore'));
    if (!ok) return;

    snapshotBusy.value = snapshot.name;
    error.value = null;
    try {
      await restoreWithNet((net) => api.dbSnapshotRestore(id, snapshot.name, net));
      dbResult.value = t('snapshots.restored', { name: snapshot.name });
    } catch (e) {
      error.value = e;
    } finally {
      snapshotBusy.value = null;
    }
  }

  async function deleteSnapshot(snapshot) {
    snapshotBusy.value = snapshot.name;
    error.value = null;
    try {
      await api.dbSnapshotDelete(service().id, snapshot.name);
      await loadSnapshots();
    } catch (e) {
      error.value = e;
    } finally {
      snapshotBusy.value = null;
    }
  }

  /**
   * Moving this instance's data into another one.
   *
   * The plan is fetched the moment a target is chosen, not when the button is
   * pressed. The whole point of the plan is the sentence "everything in X will be
   * replaced" and the refusal for a pair that cannot work — both of which have to
   * be readable *before* the decision, not reported after it.
   */
  const moveTarget = ref(null);
  const movePlan = ref(null);
  const moveBusy = ref(false);

  /**
   * Every other database instance, which is the only set that can be a target.
   *
   * Every one of them, not only the compatible ones. A dropdown that silently
   * omitted Postgres from a MySQL sheet would leave somebody wondering whether it
   * is missing or impossible; listing it and having the plan say why is the
   * answer to both.
   */
  const dbInstances = ref([]);
  const moveTargets = computed(() =>
    asList(dbInstances.value)
      .filter((row) => row.id !== service()?.id)
      .map((row) => ({
        value: row.id,
        title: `${row.id}${row.running ? '' : ' · ' + t('system.stopped')}`,
      }))
  );

  async function loadInstances() {
    try {
      dbInstances.value = asList(await api.dbInstances());
    } catch {
      // A workspace with no instance table has none, which is not a failure
      // worth a red panel in a sheet about something else.
      dbInstances.value = [];
    }
  }

  async function planMove() {
    movePlan.value = null;
    if (!moveTarget.value) return;
    try {
      movePlan.value = await api.dbMovePlan(service().id, moveTarget.value);
    } catch (e) {
      error.value = e;
    }
  }

  async function applyMove() {
    if (!movePlan.value?.possible) return;
    // Named, like every other destructive confirm in this sheet: "are you sure"
    // without saying what is replaced is a dialog people learn to click through.
    const ok = await confirm(t('dbMove.confirm', { to: moveTarget.value }), t('dbMove.title'));
    if (!ok) return;

    moveBusy.value = true;
    error.value = null;
    try {
      const moved = await api.dbMoveApply(service().id, moveTarget.value);
      dbResult.value = t('dbMove.done', { bytes: moved.bytes, to: moved.to });
    } catch (e) {
      error.value = e;
    } finally {
      moveBusy.value = false;
    }
  }

  /**
   * A different service is a different panel: nothing said about the last one,
   * and no move target chosen for it, carries over. Then read this one's lists.
   */
  function reload() {
    dbLine.value = '';
    dbResult.value = '';
    readTargets().catch(() => (dbTargets.value = []));
    loadSnapshots();
    loadInstances();
    // A target chosen for the previous service is meaningless for this one.
    moveTarget.value = null;
    movePlan.value = null;
  }

  // The dump tools report to stderr as they go. Shown as a single moving line
  // rather than a log panel: on a healthy dump there is almost nothing to say,
  // and a panel that is empty most of the time reads as broken.
  const events = useTauriEvent();
  onMounted(() => {
    events.on('db:progress', (_name, payload) => {
      dbLine.value = payload?.line ?? '';
    });
  });

  return {
    error,
    dbTarget,
    dbBusy,
    dbLine,
    dbResult,
    snapshots,
    snapshotName,
    snapshotBusy,
    serviceSnapshots,
    moveTarget,
    movePlan,
    moveBusy,
    moveTargets,
    dumpDatabase,
    restoreDatabase,
    takeSnapshot,
    restoreSnapshot,
    deleteSnapshot,
    planMove,
    applyMove,
    reload,
  };
}
