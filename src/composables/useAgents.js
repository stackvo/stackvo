import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useInventoryStore } from '@/stores/inventory';

/**
 * The MCP server's registrations in other applications, and the rules files
 * that tell those applications what it is for.
 *
 * Lifted out of `AgentsPane` so the pane owns markup and nothing else. Per
 * call: one pane reads it. The project list is the inventory store's, loaded
 * here only if nothing has loaded it yet — a second `projects_list` of its own
 * was a second answer to a question the app already holds.
 */
export function useAgents() {
  const inventory = useInventoryStore();

  /** @type {import('vue').Ref<any>} — `agents_status` is untyped on the boundary. */
  const status = ref({ binary: null, source: null, root: null, clients: [] });
  const error = ref(null);
  const busy = ref(null);
  const loading = ref(false);
  const allowWrites = ref(false);
  /** Empty is every project, which is what a grant with no `--project` means. */
  const scope = ref([]);
  /** `null` is no limit — the server's own default, and what omitting `--for`
   *  means. Zero is treated the same way rather than as an expired grant. */
  const minutes = ref(null);

  /**
   * The flags this grant renders to.
   *
   * A second implementation of `grant::Grant::to_args`, and the only one that
   * had to be written twice: the preview has to show what will be written
   * before anything is written, and the value that would be written lives in
   * Rust. The pair is held by `agents_install`'s own round trip — what this
   * sends produces these flags on the other side — and the order here is the
   * order there.
   */
  const grantArgs = computed(() => {
    const args = [];
    if (allowWrites.value) args.push('--allow-writes');
    if (scope.value.length) args.push(`--project=${scope.value.join(',')}`);
    if (allowWrites.value && minutes.value > 0) {
      const m = Number(minutes.value);
      args.push(m % 60 === 0 ? `--for=${m / 60}h` : `--for=${m}m`);
    }
    return args;
  });

  /**
   * The rules half.
   *
   * Registering the server makes the tools reachable; it does not make them
   * used — which is why every rival ships a rules file beside its MCP server.
   * The two are one decision: somebody who registers Cursor wants Cursor told
   * what the server is for.
   */
  const rules = ref([]);
  /** `null` is the workspace root, which is the sensible default and the only
   *  choice that works before any project exists. */
  const project = ref(null);
  const rulesBusy = ref(null);

  const projects = computed(() => inventory.projects.map((p) => p.name));

  const ready = computed(() => Boolean(status.value.binary));

  const rows = computed(() =>
    [...status.value.clients].sort((a, b) => Number(b.present) - Number(a.present))
  );

  const workspaceRules = computed(() => rules.value.filter((r) => r.scope === 'workspace'));
  const globalRules = computed(() => rules.value.filter((r) => r.scope === 'global'));

  async function load() {
    loading.value = true;
    error.value = null;
    try {
      status.value = await api.agentsStatus();
      // Not fatal, and deliberately not awaited together: the client list is
      // about the machine and answers with no workspace open, while the rules
      // list needs one for its workspace half. A failure in the second must not
      // blank the first.
      // `asList`, not the value: a command that answers with nothing must not
      // leave the two computeds above iterating `undefined`.
      rules.value = asList(await api.rulesStatus(project.value ?? undefined));
    } catch (e) {
      error.value = e;
    } finally {
      loading.value = false;
    }

    // Not fatal either: a machine with no workspace still has clients to
    // register. The store catches its own failure and answers with no projects.
    if (!inventory.projects.length) await inventory.loadProjects();
  }

  /**
   * Re-read first, then report — the same order SecretsPane settled on, for
   * the same reason: a failed write may still have changed the file, and a row
   * showing the old state would be a claim nobody checked. `load()` clears the
   * error on the way in, so it is set afterwards.
   */
  async function act(flag, key, fn) {
    flag.value = key;
    error.value = null;
    try {
      await fn();
      await load();
    } catch (e) {
      await load();
      error.value = e;
    } finally {
      flag.value = null;
    }
  }

  const applyRules = (row) =>
    act(rulesBusy, `${row.id}:${row.scope}`, () =>
      api.rulesApply(row.id, row.scope, project.value ?? undefined)
    );

  const removeRules = (row) =>
    act(rulesBusy, `${row.id}:${row.scope}`, () =>
      api.rulesRemove(row.id, row.scope, project.value ?? undefined)
    );

  const install = (client) =>
    act(busy, client.id, () =>
      api.agentsInstall(
        client.id,
        allowWrites.value,
        scope.value,
        allowWrites.value ? minutes.value : null
      )
    );

  const remove = (client) => act(busy, client.id, () => api.agentsRemove(client.id));

  return {
    status,
    error,
    busy,
    loading,
    allowWrites,
    scope,
    minutes,
    grantArgs,
    rules,
    projects,
    project,
    rulesBusy,
    ready,
    rows,
    workspaceRules,
    globalRules,
    load,
    applyRules,
    removeRules,
    install,
    remove,
  };
}
