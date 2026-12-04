import { defineAsyncComponent } from 'vue';

/**
 * A component loaded on first render, with the router's recovery when its
 * chunk cannot be fetched.
 *
 * The chunk really can go missing — see `src/router/index.js`, which is where
 * this was learned: in dev, Vite discovers a new dependency the first time a
 * module is transformed, re-bundles, and invalidates the URLs an in-flight
 * import was using, and a failed dynamic import stays failed for the life of
 * the document. A pane that silently never appears is the same dead click the
 * router's fallback exists to prevent, so the answer is the same one: reload
 * once, rate-limited through the same session key, so a route and a pane that
 * fail together reload the window once rather than twice, and a genuinely
 * broken build does not reload in a loop.
 */
const RELOAD_KEY = 'stackvo.chunk-reload-at';
const RELOAD_COOLDOWN_MS = 10_000;

/**
 * @param {() => Promise<any>} loader
 */
export function lazyComponent(loader) {
  return defineAsyncComponent({
    loader,
    onError(error, _retry, fail) {
      const last = Number(sessionStorage.getItem(RELOAD_KEY)) || 0;
      if (Date.now() - last < RELOAD_COOLDOWN_MS) {
        fail();
        return;
      }
      sessionStorage.setItem(RELOAD_KEY, String(Date.now()));
      console.warn('[lazy] chunk failed to load, reloading once', error);
      // The document is being replaced; neither retrying nor failing would
      // matter, and failing would render the error state for a frame.
      location.reload();
    },
  });
}

/**
 * The same, for a component that lives in a module of several — so a page can
 * put every pane of one section in one chunk and still mount them one by one.
 *
 * @param {() => Promise<Record<string, any>>} loadModule
 * @param {string} name the export to take.
 */
export function lazyExport(loadModule, name) {
  return lazyComponent(() => loadModule().then((m) => m[name]));
}
