/**
 * The native "are you sure" box, for the few places that want the system's
 * dialog rather than `<ConfirmDialog>`.
 *
 * Always a warning: every caller is about to replace or discard something.
 * The plugin is imported on first use, as it was at each call site, so it
 * stays out of the boot path.
 *
 * @param {string} message
 * @param {string} title
 * @returns {Promise<boolean>}
 */
export async function confirm(message, title) {
  const dialog = await import('@tauri-apps/plugin-dialog');
  return dialog.confirm(message, { title, kind: 'warning' });
}
