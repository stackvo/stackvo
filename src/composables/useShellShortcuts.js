import { computed, getCurrentScope, onScopeDispose, ref } from 'vue';

/**
 * The command palette's shortcut, and the flag it toggles.
 *
 * ## Window-scoped, not an operating-system shortcut
 *
 * Tauri can register a real global accelerator, and that would be the wrong
 * thing: it takes ⌘K away from every other application on the machine — the
 * editor's jump-to-file, the browser's search bar — for a palette that can only
 * act on the window in front of you anyway. A `keydown` on `window` is
 * available exactly when the app is, which is the whole of what this needs.
 *
 * ## It fires from inside text fields on purpose
 *
 * ⌘K is not a text-editing key and every tool that has a palette opens it from
 * anywhere; a shortcut that stopped working because the cursor was in the
 * project search box would be the one case a user reaches for it hardest.
 *
 * ## Never while a gate is up
 *
 * Every command acts on a workspace or a daemon that is the thing missing, so
 * the palette would list a screenful of actions that cannot run. `blocked` is
 * the shell's own answer to that question.
 *
 * Installed when called rather than after a mount: the shortcut is the one
 * thing that must work before the boot finishes, because a slow engine check
 * is exactly when somebody starts pressing keys. Removed with the calling
 * component.
 *
 * @param {{ blocked: () => boolean }} options
 */
export function useShellShortcuts({ blocked }) {
  const paletteOpen = ref(false);

  /**
   * The shortcut, written the way this machine's keyboard has it: `⌘K` on a
   * Mac and `Ctrl+K` everywhere else. Showing the wrong one is worse than
   * showing none, because the reader will try it.
   */
  const paletteKeys = computed(() =>
    /mac/i.test(navigator.platform || navigator.userAgent) ? '⌘K' : 'Ctrl+K'
  );

  function onKeydown(event) {
    if (event.key?.toLowerCase() !== 'k') return;
    if (!(event.metaKey || event.ctrlKey) || event.altKey || event.shiftKey) return;
    if (blocked()) return;
    event.preventDefault();
    paletteOpen.value = !paletteOpen.value;
  }

  window.addEventListener('keydown', onKeydown);
  if (getCurrentScope()) {
    onScopeDispose(() => window.removeEventListener('keydown', onKeydown));
  }

  return { paletteOpen, paletteKeys };
}
