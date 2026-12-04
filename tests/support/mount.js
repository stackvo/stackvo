import { mount } from '@vue/test-utils';
import { createPinia } from 'pinia';
import { createRouter, createMemoryHistory } from 'vue-router';
import { createVuetify } from 'vuetify';
import * as components from 'vuetify/components';
import * as directives from 'vuetify/directives';
import { i18n as appI18n } from '@/i18n';

/**
 * The `global` mount options most component specs repeat.
 *
 * Usage:
 *
 *   import { mountWith } from './support/mount.js';
 *   const wrapper = mountWith(Pane, { props: { name: 'shop' }, pinia: true, attachTo: document.body });
 *
 * Imported statically is fine: nothing here imports `@/lib/ipc`, so it cannot
 * trigger a spec's hoisted ipc factory before the spec's own tables exist.
 */

/**
 * One Vuetify instance per spec file — the same sharing the specs had when
 * each declared `const vuetify = createVuetify(...)` at the top. Vitest
 * isolates files, so this module (and the instance) is fresh in each one.
 */
export const vuetify = createVuetify({ components, directives });

/** A memory-history router that matches every path, for components that read the route. */
export function memoryRouter(
  routes = [{ path: '/:pathMatch(.*)*', component: { template: '<div />' } }]
) {
  return createRouter({ history: createMemoryHistory(), routes });
}

/** A detached host `div` appended to the document, for `attachTo`. */
export function attachHost() {
  const host = document.createElement('div');
  document.body.appendChild(host);
  return host;
}

/**
 * The `global` object: `[pinia?, router?, vuetify, i18n, ...plugins]`.
 *
 * - `pinia`: `true` for a fresh `createPinia()`, or a pinia instance the test
 *   also handed to `setActivePinia` so it reads the same stores.
 * - `router`: `true` for `memoryRouter()`, or a router instance.
 * - `i18n`: the app's own `@/i18n` instance unless the spec passes another
 *   (several build `createI18n({ ..., messages: { en } })` on purpose).
 * - anything else (`stubs`, `provide`, `mocks`, ...) is passed through.
 */
export function globalOptions({ pinia, router, i18n, plugins = [], ...rest } = {}) {
  return {
    plugins: [
      ...(pinia ? [pinia === true ? createPinia() : pinia] : []),
      ...(router ? [router === true ? memoryRouter() : router] : []),
      vuetify,
      i18n ?? appI18n,
      ...plugins,
    ],
    ...rest,
  };
}

/**
 * `mount` with `globalOptions`. `pinia`, `router`, `i18n`, `plugins`, `stubs`
 * and `provide` go to `global`; everything else (`props`, `attrs`, `slots`,
 * `attachTo`, ...) goes to `mount` unchanged.
 */
export function mountWith(
  component,
  { pinia, router, i18n, plugins, stubs, provide, ...options } = {}
) {
  const global = globalOptions({ pinia, router, i18n, plugins });
  if (stubs) global.stubs = stubs;
  if (provide) global.provide = provide;
  return mount(component, { ...options, global });
}
