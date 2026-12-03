import { ref } from 'vue';
import { useRouter } from 'vue-router';
import { api, asList } from '@/lib/ipc';

/**
 * Crash reports this install has not been told about.
 *
 * The application could crash, write a perfectly good report, and never mention
 * it — so "I would like to report this" never started, because nobody knew
 * there was anything to report. Nothing leaves the machine; `PRIVACY.md`
 * promises no telemetry and no crash reporting service, and this keeps that.
 *
 * The marker is written when the person dismisses the line or follows it, not
 * when it is read: marking on read would dismiss a notice nobody looked at,
 * which is the same as not having one.
 */
export function useCrashNotice() {
  const router = useRouter();
  const crashes = ref([]);

  /**
   * `asList` as well as the `catch`, because the two cover different failures.
   * The catch is for a command that *rejects*; this guards one that **resolves
   * with something that is not a list**. The snackbar reads `crashes.length`
   * during render, so a non-list here is not a wrong notice, it is a shell that
   * throws while painting. Today's Rust returns `Vec<Report>`, which is never
   * null; the guard is what keeps a contract change from taking the window's
   * render down with it.
   */
  async function load() {
    crashes.value = asList(await api.crashReports().catch(() => []));
  }

  async function dismiss() {
    crashes.value = [];
    await api.crashReportsSeen().catch(() => {});
  }

  /** Mark them seen and go to the pane that can bundle them. */
  async function open() {
    await dismiss();
    router.push({ name: 'Settings', query: { tab: 'doctor' } }).catch(() => {});
  }

  return { crashes, load, dismiss, open };
}
