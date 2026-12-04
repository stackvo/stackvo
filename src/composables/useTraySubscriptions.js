import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useInventoryStore } from '@/stores/inventory';
import { useTauriEvent } from '@/composables/useTauriEvent';
import { useProjectVerbs } from '@/composables/useProjectVerbs';
import { REFRESH_TRIGGERS } from '@/lib/events';
import { notify } from '@/lib/notify';

/**
 * What the window hears from outside itself: the tray, the close button and
 * the backend's two unprompted alarms.
 *
 * Call it synchronously in `setup` — the subscriptions belong to the calling
 * component and are dropped with it, including any that land after it has
 * gone. Nothing is subscribed until `subscribe()`, which the shell awaits after
 * its boot so that a notice cannot race the gate.
 *
 * @param {{ onCloseRequested: () => void }} handlers
 */
export function useTraySubscriptions({ onCloseRequested }) {
  const router = useRouter();
  const { t } = useI18n();
  const inventory = useInventoryStore();
  const verbs = useProjectVerbs();
  const events = useTauriEvent();

  async function subscribe() {
    await events.on(REFRESH_TRIGGERS, () => inventory.loadAll());

    // Rust prevents the close and hands the decision here when the preference
    // is "ask"; every other value is applied natively without a round trip.
    await events.on(['app:close_requested'], () => onCloseRequested());

    /**
     * Start or stop a project from the tray, without the window coming forward.
     *
     * Handled here rather than in Rust for the same reason routing is: the
     * commands, the store and the refresh all live on this side, and a second
     * implementation of "start a project" in the tray handler would sooner or
     * later disagree with this one about hooks. Hiding a window does not
     * destroy its webview, so this code is running even when nothing is on
     * screen.
     *
     * The notification is the whole feedback channel: there is no pane to show
     * a spinner in, and an action with no acknowledgement reads as a menu item
     * that did nothing.
     */
    await events.on(['tray:toggle_project'], async (_event, name) => {
      if (!name) return;
      const project = inventory.projects.find((p) => p.name === name);
      if (!project) return;
      const stopping = project.running;
      try {
        await (stopping ? verbs.stop(name) : verbs.start(name));
        await inventory.loadAll();
        notify(name, t(stopping ? 'tray.stopped' : 'tray.started', { name }));
      } catch (e) {
        notify(name, e?.message ?? t('tray.failed', { name }));
      }
    });

    /**
     * Something broke on a server nobody is looking at.
     *
     * The backend does the noticing — a screen's own poll only runs while its
     * page is open, which is the one case where a notification is not needed.
     * Unlike the operation notifications, this fires whether or not the window
     * is in front: a process on somebody's server that has just given up is
     * worth saying while they are reading a different page of this app.
     */
    await events.on(['supervisor:alarm'], (_event, alarm) => {
      if (!alarm) return;
      notify(
        t(`supervisors.alarms.${alarm.kind}`, { process: alarm.process }),
        // The server first, because the process name means nothing without it
        // — two servers run a `php-fpm` and they are not the same one.
        [alarm.server, alarm.detail].filter(Boolean).join(' · ')
      );
    });

    /**
     * A project has passed the budget somebody set for it.
     *
     * Whether or not the window is in front, for the reason the alarm above
     * is. The backend fires this once a day per project — see `usage.rs` — so
     * this does not need to remember anything.
     */
    await events.on(['usage:over-budget'], (_event, payload) => {
      if (!payload?.project) return;
      notify(
        t('usage.overNotice', { name: payload.project }),
        t('usage.overDetail', {
          cpu: Math.round(payload.cpuMinutes ?? 0),
          gb: (payload.gbHours ?? 0).toFixed(1),
        })
      );
    });

    // A project or a page picked from the tray. Routing is decided here rather
    // than in Rust: the route table and the guard that waits for a workspace
    // both live on this side, and a second answer to "can this page open yet"
    // is how the two come to disagree.
    await events.on(['tray:open_project', 'tray:navigate'], (event, payload) => {
      if (!payload) return;
      if (event === 'tray:open_project') {
        router.push({ name: 'ProjectDetail', params: { name: payload } });
      } else {
        // The payload is the route's own name, so the tray never has to know
        // what path a page lives at — that is the router's business.
        router.push({ name: payload }).catch(() => {});
      }
    });
  }

  return { subscribe, isDisposed: events.isDisposed };
}
