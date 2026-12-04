import { api, asList } from '@/lib/ipc';

/**
 * A package's files, and taking one over into the workspace or giving it back.
 *
 * The boundary half of `PackageOverrideSheet`, which keeps its own state and
 * error line. Every call throws.
 */
export function usePackageOverrides() {
  /** @param {string} service @param {string} version */
  const files = async (service, version) => asList(await api.packageFiles(service, version));
  /** @param {string} service @param {string} version @param {string} path */
  const take = (service, version, path) => api.packageOverride(service, version, path);
  /** @param {string} service @param {string} version @param {string} path */
  const revert = (service, version, path) => api.packageOverrideRevert(service, version, path);
  return { files, take, revert };
}
