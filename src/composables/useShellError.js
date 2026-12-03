import { inject, provide, ref } from 'vue';

const KEY = Symbol('shell-error');

/**
 * The one error line the shell shows at the bottom of the window.
 *
 * The app bar's stack actions and the projects rail's row menus both report
 * into it, and they are separate components now. Provided by `App.vue` and
 * injected by both, so a refusal from either lands in the same snackbar — and
 * an action starting in one clears what the other left there, as it did when
 * all of it was one file.
 */
export function provideShellError() {
  const error = ref(null);
  provide(KEY, error);
  return error;
}

/** The shell's error ref; a private one when nothing provides it (a test mount). */
export function useShellError() {
  return inject(KEY, () => ref(null), true);
}
