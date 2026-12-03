import { computed, ref } from 'vue';
import { api } from '@/lib/ipc';
import { useAppStore } from '@/stores/app';

/**
 * The first-run setup the bootstrap gate runs in front of the person waiting:
 * write the compose files, bring the core stack up, issue the certificate, and
 * get the machine to trust it.
 *
 * Order is not a preference. `up` is handed what `generate` writes, and the
 * certificate comes last on purpose: issuing it while the proxy is already
 * running is the case `certs::apply` reloads for, and a failure there leaves a
 * started stack rather than nothing at all — HTTP works, HTTPS is untrusted,
 * and the Certificates pane can finish the job.
 *
 * @param {{ onDone?: () => void }} [options]
 */
export function useBootstrap({ onDone = () => {} } = {}) {
  const app = useAppStore();

  const STEPS = ['generate', 'start', 'certificates', 'trust'];

  const current = ref(0);
  const failed = ref(null);
  const error = ref(null);
  /** Issued, but the machine was not persuaded to trust the issuer. */
  const untrusted = ref(null);
  /** A terminal is open and somebody is being asked for their password. */
  const waitingForPassword = ref(false);
  /** Kept so a failure can be retried without another trip through preflight. */
  const running = ref(false);

  const progress = computed(() => (current.value / STEPS.length) * 100);

  /** @param {number} index */
  function state(index) {
    if (failed.value === index) return 'failed';
    if (index < current.value) return 'done';
    if (index === current.value && running.value) return 'running';
    return 'pending';
  }

  const caTrusted = async () => (await api.certStatus().catch(() => null))?.caTrusted === true;

  /**
   * Poll until the certificate is trusted, or until waiting stops being polite.
   *
   * There is no event for "the user typed their password in another window",
   * so the state is asked for. Bounded because the answer may be "they closed
   * the terminal": sixty seconds is long enough to find a password manager and
   * short enough not to strand somebody who has decided not to.
   */
  async function waitForTrust() {
    for (let i = 0; i < 30; i++) {
      await new Promise((r) => setTimeout(r, 2000));
      if (await caTrusted()) return true;
    }
    return false;
  }

  async function run() {
    running.value = true;
    failed.value = null;
    error.value = null;

    try {
      await api.generateRun('all');
      current.value = 1;

      // `minimal` is the profile Traefik is in — the proxy every domain
      // resolves through, including the two the gate insisted on. Not `all`:
      // nobody asked for twenty-five containers on first launch.
      await api.composeUp('minimal', []);
      current.value = 2;

      // Without this the whole thing looked finished and nothing answered.
      // `routes.yml` puts every router on `websecure` and points the TLS store
      // at `/certs/stackvo-wildcard.crt`; with no such file Traefik builds no
      // certificate store, so both names resolved, reached the proxy and got a
      // dropped connection. Issue only: trusting is a different job with a
      // different failure, and it needs a password.
      await api.certApply(false);
      current.value = 3;

      // Trust, here, rather than by sending somebody to Settings afterwards.
      // macOS grants the authorization for trust settings only interactively,
      // and a terminal is the one place the password can be asked for and
      // answered — so the app opens one instead of explaining where to go.
      if (!(await caTrusted())) {
        waitingForPassword.value = true;
        await api.certTrustInTerminal();
        untrusted.value = (await waitForTrust()) ? null : 'not trusted';
        waitingForPassword.value = false;
      }
      current.value = 4;

      // Only now. The marker used to be a file the first step happened to
      // leave behind, which made a run that generated the compose files and
      // then failed to issue a certificate look finished for ever.
      await api.bootstrapComplete();

      await app.refreshWorkspace();
      onDone();
    } catch (e) {
      error.value = e;
      failed.value = current.value;
    } finally {
      running.value = false;
    }
  }

  return {
    STEPS,
    current,
    failed,
    error,
    untrusted,
    waitingForPassword,
    running,
    progress,
    state,
    run,
  };
}
