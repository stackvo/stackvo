import { ref, unref } from 'vue';
import { api } from '@/lib/ipc';

/**
 * Focus: stop every service instance a project does not declare.
 *
 * Two steps rather than one button, and the reason is on the Rust side too —
 * the plan is a list somebody has to be able to read before pressing anything.
 * A project that declares nothing declares *nothing*, not "nothing needed", and
 * on that project the honest answer is a refusal with the field named.
 *
 * The plan is fetched fresh each time the dialog opens and made again by
 * `focus_apply` on the other side; this copy is what to show, never what to act
 * on.
 *
 * @param {import('vue').MaybeRef<string>} name
 * @param {{ error?: import('vue').Ref<any>, onApplied?: () => any }} [options]
 *   `error` is the page's error line; `onApplied` re-reads the page.
 */
export function useProjectFocus(name, { error = ref(null), onApplied = () => {} } = {}) {
  const plan = ref(null);
  const open = ref(false);
  const busy = ref(false);

  async function show() {
    error.value = null;
    plan.value = null;
    open.value = true;
    try {
      plan.value = await api.focusPlan(unref(name));
    } catch (e) {
      error.value = e;
      open.value = false;
    }
  }

  async function apply() {
    busy.value = true;
    try {
      await api.focusApply(unref(name));
      open.value = false;
      await onApplied();
    } catch (e) {
      error.value = e;
      open.value = false;
    } finally {
      busy.value = false;
    }
  }

  return { plan, open, busy, show, apply };
}
