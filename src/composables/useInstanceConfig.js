import { api, asList } from '@/lib/ipc';

/**
 * The settings of a package instance: what a new one would be created with,
 * what an existing one has, revealing a secret, and applying changes.
 *
 * The boundary half of `InstanceCreateDialog` and `InstanceSettingsSheet`; both
 * keep their own form state and error line. Every call throws.
 */
export function useInstanceConfig() {
  /**
   * The plan for a new instance, with the form seeded from it: this form is a
   * chance to change what a package ships with, not a demand to retype it.
   *
   * @param {string} service
   * @param {string} version
   */
  async function plan(service, version) {
    const answer = await api.instancePlan(service, version);
    /** @type {Record<string, string>} */
    const values = {};
    /** @type {Record<string, string>} */
    const ports = {};
    for (const row of asList(answer?.settings)) values[row.key] = row.value ?? '';
    for (const row of asList(answer?.ports)) ports[row.name] = row.host ? String(row.host) : '';
    return { answer, values, ports };
  }

  /** @param {string} id */
  const settings = async (id) => asList(await api.instanceSettings(id));

  /** @param {string} id @param {string} key */
  const reveal = (id, key) => api.instanceReveal(id, key);

  /**
   * @param {string} id
   * @param {Record<string, string>} values
   * @param {Record<string, number> | null} ports
   */
  const apply = (id, values, ports) => api.instanceApplySettings(id, values, ports);

  return { plan, settings, reveal, apply };
}
