import { getCurrentScope, onScopeDispose } from 'vue';
import { listenAll } from '@/lib/events';

/**
 * A set of event subscriptions that can be dropped at once — including the
 * ones still resolving.
 *
 * `listenAll` is async, and a component can unmount while it is in flight.
 * Teardown then runs before there is anything to tear down, and the listener
 * that lands afterwards stays attached for the life of the window. This is the
 * `disposed` + `keep()` guard `App.vue` grew for exactly that, made reusable:
 * a registration that resolves after `dispose()` is unlistened on arrival.
 *
 * Not bound to a component, so a view can hold one per session (a log stream,
 * a shell) and drop it on close. `useTauriEvent` is the component-scoped form.
 */
export function createListeners() {
  let disposed = false;
  const offs = new Set();

  /**
   * Subscribe to one event or several. Resolves to an unsubscribe function,
   * which is a no-op when the group was disposed before the subscription landed.
   *
   * @param {string | string[]} names
   * @param {(name: string, payload: any) => void} handler
   * @returns {Promise<() => void>}
   */
  async function on(names, handler) {
    const off = await listenAll(Array.isArray(names) ? names : [names], handler);
    if (disposed) {
      off();
      return () => {};
    }
    offs.add(off);
    return () => {
      if (offs.delete(off)) off();
    };
  }

  /** Drop everything, now and as it arrives. */
  function dispose() {
    disposed = true;
    for (const off of offs) off();
    offs.clear();
  }

  return { on, dispose, isDisposed: () => disposed };
}

/**
 * `createListeners`, disposed with the calling component (or effect scope).
 *
 * Call it synchronously in `setup`; after an `await` there is no scope left
 * to attach to.
 */
export function useTauriEvent() {
  const listeners = createListeners();
  if (getCurrentScope()) onScopeDispose(listeners.dispose);
  return listeners;
}
