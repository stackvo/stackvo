import { api } from '@/lib/ipc';

/**
 * The third-party notice, compiled into the binary (`include_str!`), so the
 * About window can show it to somebody who has only the app. Resolves to the
 * text, `''` when the command answers nothing; rejects when it fails.
 */
export function useLicences() {
  const notice = async () => (await api.licencesNotice()) ?? '';
  return { notice };
}
