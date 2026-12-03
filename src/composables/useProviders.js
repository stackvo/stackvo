import { computed, ref } from 'vue';
import { api, asList } from '@/lib/ipc';
import { useAsyncAction } from '@/composables/useAsyncAction';

/**
 * A project's provider recipes — pulling a database from somewhere else, or
 * pushing one there — with the consent and secrets each direction needs.
 *
 * Lifted out of `ProvidersPane.vue`.
 */
export function useProviders(name) {
  const set = ref(null);
  /**
   * The database this pulls into, or pushes from.
   *
   * Asked here rather than declared in the recipe. A recipe travels in the
   * repository and says how to reach *somewhere else*; which of this machine's
   * instances it lands in is a property of this machine, and a committed file
   * naming `mysql-8-4` would be wrong on the first teammate's laptop.
   */
  const services = ref([]);
  /** Which row's call is running: a plan's `key`, a secret field, or `recipe:<name>`. */
  const { run: start, busyKey: busy, error } = useAsyncAction();
  const service = ref('');
  const snapshotFirst = ref(true);
  const secretDrafts = ref({});
  /**
   * The starting points this build ships.
   *
   * Fetched beside the plans rather than lazily behind a disclosure: the whole
   * problem being fixed is that somebody had to know this existed.
   */
  const recipes = ref([]);

  const plans = computed(() => set.value?.plans ?? []);
  /** A direction a recipe does not offer is not a row — it is not a choice. */
  const offered = computed(() => plans.value.filter((p) => p.blocked !== 'not-offered'));

  /**
   * Offered only to a project with nothing declared.
   *
   * A project that already has recipes has answered the question these exist
   * to ask, and a permanent list of starting points under somebody's working
   * configuration reads as an invitation to add another.
   */
  const startingPoints = computed(() =>
    set.value && !set.value.recipes?.length ? recipes.value : []
  );

  async function load() {
    error.value = null;
    try {
      set.value = await api.projectProviders(name.value);
      if (!recipes.value.length) recipes.value = asList(await api.providerRecipes());
      if (!services.value.length) {
        services.value = asList(await api.dbTargets()).map((target) => target.service ?? target);
      }
      if (!service.value) service.value = services.value[0] ?? '';
    } catch (e) {
      set.value = null;
      error.value = e;
    }
  }

  const key = (plan) => `${plan.provider}:${plan.direction}`;

  const approve = (plan, granted) =>
    start(async () => {
      await api.providerConsent(name.value, plan.provider, plan.direction, granted);
      await load();
    }, key(plan));

  function saveSecret(plan, secret) {
    const field = `${plan.provider}/${secret}`;
    return start(async () => {
      await api.providerSecretSet(
        name.value,
        plan.provider,
        secret,
        secretDrafts.value[field] ?? ''
      );
      secretDrafts.value[field] = '';
      await load();
    }, field);
  }

  const run = (plan) =>
    start(
      () =>
        api.providerRun(
          name.value,
          plan.provider,
          plan.direction,
          service.value,
          // Only a pull replaces something on this machine. A push reads the
          // local database and sends it; there is nothing here for a net to
          // catch.
          plan.direction === 'pull' ? snapshotFirst.value : false
        ),
      key(plan)
    );

  const addRecipe = (recipe) =>
    start(async () => {
      await api.providerRecipeAdd(name.value, recipe.name);
      await load();
    }, `recipe:${recipe.name}`);

  return {
    set,
    services,
    error,
    busy,
    service,
    snapshotFirst,
    secretDrafts,
    recipes,
    plans,
    offered,
    startingPoints,
    load,
    key,
    approve,
    saveSecret,
    run,
    addRecipe,
  };
}
