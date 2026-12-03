import { ref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * Does this machine match what the repository declares — and the lock file
 * that lets the answer name versions rather than presence.
 *
 * Also the boundary calls behind the overview's one-button repairs, so the
 * pane's repair table names what each line does without reaching for `api`.
 *
 * Lifted out of `OverviewPane.vue`.
 *
 * @param {import('vue').Ref<string | undefined>} name
 */
export function useProjectVerify(name) {
  const verification = ref(null);
  const verifying = ref(false);
  const verifyError = ref(null);

  const locking = ref(false);
  const locked = ref(null);
  const lockError = ref(null);

  async function verify() {
    verifying.value = true;
    verifyError.value = null;
    try {
      verification.value = await api.projectVerify(name.value);
    } catch (e) {
      verification.value = null;
      verifyError.value = e;
    } finally {
      verifying.value = false;
    }
  }

  async function lock() {
    locking.value = true;
    lockError.value = null;
    try {
      locked.value = await api.projectLock(name.value);
      // Re-asked immediately, because the answer has changed: every declared
      // service the lock now names is checked against a version rather than
      // against presence. Showing the old verification beside a new lock
      // would be showing two answers to one question.
      if (verification.value) await verify();
    } catch (e) {
      locked.value = null;
      lockError.value = e;
    } finally {
      locking.value = false;
    }
  }

  /** A result about one project must not stay on screen for the next one. */
  function reset() {
    verification.value = null;
    verifyError.value = null;
    locked.value = null;
    lockError.value = null;
  }

  /** The commands the repairs run — each one an existing command, nothing new. */
  const repairs = {
    dropExtension: (project, extension) => api.doctorDropExtension(project, extension),
    regenerate: () => api.generateRun('projects'),
    build: (project) => api.projectBuild(project),
    phpSet: (project, patch) => api.projectPhpSet(project, patch),
  };

  const openInBrowser = (url) => api.openInBrowser(url);

  return {
    verification,
    verifying,
    verifyError,
    locking,
    locked,
    lockError,
    verify,
    lock,
    reset,
    repairs,
    openInBrowser,
  };
}
