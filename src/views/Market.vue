<script setup>
import { computed, onMounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { open } from '@tauri-apps/plugin-dialog';
import { useMarket } from '@/composables/useMarket';
import PackageAuthorDialog from '@/components/PackageAuthorDialog.vue';
import PackageOverrideSheet from '@/components/PackageOverrideSheet.vue';
import { useInventoryStore } from '@/stores/inventory';
import PageLayout from '@/components/PageLayout.vue';
import ErrorAlert from '@/components/ErrorAlert.vue';
import MarketHandoverBanner from '@/components/market/MarketHandoverBanner.vue';
import MarketCatalogueTree from '@/components/market/MarketCatalogueTree.vue';
import MarketInstancesTable from '@/components/market/MarketInstancesTable.vue';
import InstanceCreateDialog from '@/components/InstanceCreateDialog.vue';
import InstanceSettingsSheet from '@/components/InstanceSettingsSheet.vue';
import ServiceDetailSheet from '@/components/ServiceDetailSheet.vue';

/**
 * Where services come from.
 *
 * The Services page shows what is running. This shows what could be: the
 * catalogue a source publishes, which versions of each are on this machine, and
 * which of those an instance is using.
 *
 * The two panes are in that order on purpose. Installing a package and creating
 * an instance are different acts — the first puts files on disk, the second
 * decides that this workspace runs that version — and a page that merged them
 * would make "I want to try MySQL 9.4 alongside 8.0" indistinguishable from
 * "replace my database".
 */

const { t } = useI18n();
const market = useMarket();

/**
 * Which installed version's files are open, or null (decision 0031).
 *
 * A `{ service, version }` rather than a boolean and two refs: the sheet reads
 * both and they are only ever set together, so keeping them apart is keeping
 * two things in step for no reason.
 */
const overrideTarget = ref(null);

/**
 * C-1. Beside the source picker, because both answer "where do packages come
 * from" — one points at somebody else's, one writes your own.
 */
const authorOpen = ref(false);

/**
 * The Services page's rows, so the detail sheet can be opened from here too.
 *
 * Not a second source of truth: in a workspace on the market model
 * `services_list` walks the same instance table `instance_list` does, and the
 * two agree on `id` because both take it from the row. So this is a lookup, not
 * a copy — and it is a lookup rather than a widened `InstanceRow` because the
 * sheet wants what an instance *is doing* (running, ports as published,
 * credentials resolved) and this table is about what it *is*.
 */
const inventory = useInventoryStore();

/**
 * The catalogue as one tree: category → service → version.
 *
 * This replaced a vertical tab rail over a set of expansion panels, which was
 * two collapsing mechanisms stacked on one another — a category you switched to
 * and a service you opened, each with its own idea of where you were. One tree
 * has one, and the depth it adds is the depth the data already had.
 *
 * The nodes carry `kind` and the raw `entry`/`version` rather than only a
 * title, because the slots below render three different rows and the buttons on
 * the leaf need the pair the catalogue is keyed by. `id` is the value the tree
 * opens and closes on, so it has to be unique across all three depths — a
 * version number alone is not: two services can publish `8.0`.
 */
const catalogueTree = computed(() =>
  market.grouped.value.map((group) => ({
    id: `category:${group.category}`,
    kind: 'category',
    title: categoryLabel(group.category),
    group,
    children: group.packages.map((entry) => ({
      id: `service:${entry.service}`,
      kind: 'service',
      title: entry.name?.en ?? entry.service,
      entry,
      children: entry.versions.map((version) => ({
        id: `version:${entry.service}@${version.version}`,
        kind: 'version',
        title: version.version,
        entry,
        version,
      })),
    })),
  }))
);

/**
 * The same tree with only the open branches carrying children — what the
 * treeview is actually handed.
 *
 * Vuetify's treeview renders every node it is given, open or not — a closed
 * branch is hidden, not absent — and re-renders all of it on every toggle.
 * With the published catalogue (61 services, 175 versions) that was 222 rows
 * and nine thousand DOM nodes on a page showing twenty, each row with its
 * tooltips and buttons, and a click on a category held the main thread for
 * half a second while the whole tree was drawn again. Measured in Chromium
 * against the real index: 1.9 s to the page, 460–680 ms per toggle.
 *
 * So a closed node is handed an empty `children`: still an array, so the
 * toggle shows and the node opens, and the moment it is in `opened` this
 * recomputes with its real children. The tree only ever holds what is on
 * screen, and a toggle re-renders a screenful rather than the catalogue.
 * `catalogueTree` above stays whole, for everything that reads the data
 * rather than draws it.
 */
const visibleTree = computed(() => {
  const open = new Set(opened.value);
  return catalogueTree.value.map((category) => ({
    ...category,
    children: !open.has(category.id)
      ? []
      : category.children.map((service) => ({
          ...service,
          children: open.has(service.id) ? service.children : [],
        })),
  }));
});

/**
 * The instance whose settings are open.
 *
 * Here rather than on the Services page: what a service is configured with is a
 * property of the instance, and the instance is created here. The Services page
 * answers "is it running"; this one answers "which version, and set up how".
 */
const settingsInstance = ref(null);
const settingsSheet = ref(false);

function openSettings(instance) {
  settingsInstance.value = instance;
  settingsSheet.value = true;
}

/**
 * The version about to become an instance, and the dialog that asks about it.
 *
 * The `+` button used to create straight away with the package's defaults —
 * which for a database means `root`/`root`, set at first boot and unreachable
 * afterwards by any form. Asking first is not a confirmation step; it is the
 * only moment those values can be chosen.
 */
const createTarget = ref(null);
const createDialog = ref(false);

function askToCreate(service, version) {
  createTarget.value = { service, version };
  createDialog.value = true;
}

const doCreate = ({ service, version, settings, ports }) =>
  market.create(service, version, settings, ports);

/**
 * The row the detail sheet is reading, in the shape that sheet expects.
 *
 * Held as the resolved service rather than as an id: the sheet reads
 * `service.running` and `service.ports` on every render, and a lookup that
 * re-ran as the inventory reloaded would swap the object underneath an open
 * panel — which is how a sheet ends up showing one service's logs under
 * another's title.
 */
const detailTarget = ref(null);

/**
 * Which categories are open.
 *
 * The first one, and only on the first catalogue that arrives. A tree that
 * opened nothing is a column of eight words with the catalogue behind them;
 * one that opened everything is the stacked headings the rail replaced, on
 * twenty-five services. So: the way in is open, the rest is a click.
 *
 * Not re-applied on later loads — a refresh or a change of source rebuilds the
 * groups, and re-opening the first category there would close whatever the
 * reader had opened and move them somewhere else.
 */
const opened = ref([]);
let openedSeeded = false;

watch(
  () => market.grouped.value,
  (groups) => {
    if (openedSeeded || !groups.length) return;
    openedSeeded = true;
    opened.value = [`category:${groups[0].category}`];
  },
  { immediate: true }
);

onMounted(market.load);

/**
 * Re-read the services list whenever the instance table is answered.
 *
 * Every action on a row — the switch, restart, remove — reloads the instance
 * table and replaces the array, so this fires on each of them and on the first
 * load. Hanging it here rather than on each action is what keeps the two in
 * step: the detail sheet reads `running`, and a switch that turned an instance
 * on while this list still said off would open a panel describing a container
 * that stopped being stopped several seconds ago.
 */
watch(market.instances, () => inventory.loadServices(), { immediate: true });

/**
 * A source is an address or a folder, and this used to offer only the folder.
 *
 * The button opened a directory picker and nothing else, so on a machine whose
 * catalogue lives on the network there was no way to say so from this page —
 * the only field that took a URL was the first-run gate, which is seen once and
 * can be skipped. Somebody with the repository address had to find the gate
 * again or edit a file.
 *
 * Both, then, in the order people reach for them: the field is here, the picker
 * is beside it, and the whole setting — with a test that fetches nothing —
 * lives in Settings under the catalogue section.
 */
const address = ref('');
const sourceOpen = ref(false);

async function chooseFolder() {
  const chosen = await open({ directory: true, multiple: false });
  if (typeof chosen === 'string') {
    sourceOpen.value = false;
    await market.refresh(chosen);
  }
}

async function useAddress() {
  if (!address.value) return;
  sourceOpen.value = false;
  await market.refresh(address.value);
}

defineExpose({ market });

/**
 * `admin-uis` → "Admin UIs".
 *
 * The locale keys are camelCase and the category on a package is the directory
 * name, so the two are bridged here rather than by renaming one of them: the
 * directory name is in the published index and in every installed package's
 * path, and the locale key is in two locale files.
 */
const categoryLabel = (category) => {
  const key = category.replace(/-([a-z])/g, (_, c) => c.toUpperCase());
  const label = t(`serviceCategories.${key}`);
  // vue-i18n returns the key itself when it is missing. A category the repo
  // adds before the locales do should read as its own name, not as a path.
  return label === `serviceCategories.${key}` ? category : label;
};
</script>

<template>
  <PageLayout
    help="page-market"
    top-icon="mdi-storefront-outline"
    :top-title="t('marketView.title')"
    :top-subtitle="t('marketView.subtitle')"
    hide-bar
  >
    <!-- Beside the page title rather than on a bar of its own. The bar carried
         one word and one button, and that word was the page's own name said
         twice — so the row cost a strip of chrome and bought nothing, and the
         two cards under it started a row lower than they had to. -->
    <template #top-append>
      <v-btn
        variant="text"
        prepend-icon="mdi-package-variant-plus"
        class="mr-2"
        @click="authorOpen = true"
      >
        {{ t('authoring.title') }}
      </v-btn>

      <!-- A menu rather than a picker, because a source is an address or a
           folder and this offered only the second. -->
      <v-menu v-model="sourceOpen" :close-on-content-click="false" location="bottom end">
        <template #activator="{ props }">
          <v-btn
            v-bind="props"
            variant="tonal"
            prepend-icon="mdi-swap-horizontal"
            class="mr-5"
            :loading="market.loading.value"
          >
            {{ t('marketView.chooseSource') }}
          </v-btn>
        </template>
        <v-card min-width="420" class="pa-4">
          <div class="text-subtitle-2 mb-2">{{ t('marketView.sourceTitle') }}</div>
          <!-- Which source is in force, and how much of it to believe. It was
               a permanent line above the catalogue; it belongs here, where
               somebody is already asking the question.

               `signed` is about the index this machine HOLDS, not about what
               the build can verify — so a workspace that pins the official key
               and last refreshed from a folder still reads "not
               signature-checked", which is the truth. When it was verified the
               key is named, because "verified" and "verified by whose key" are
               different answers on a machine with a mirror. -->
          <div v-if="market.status.value" class="text-caption mb-3">
            <span class="font-mono">{{ market.status.value.sourceLocation ?? '—' }}</span>
            <div :class="market.status.value.signed ? 'text-success' : 'text-medium-emphasis'">
              {{
                t('marketView.sourceCounts', {
                  packages: market.status.value.packages,
                  installed: market.status.value.installed,
                })
              }}
              <template v-if="market.status.value.signed">
                ·
                {{ t('marketView.verifiedBy', { key: market.status.value.verifiedBy }) }}
              </template>
              <template v-else> · {{ t('marketView.unsigned') }} </template>
            </div>
          </div>
          <v-text-field
            v-model="address"
            :label="t('catalogueSettings.address')"
            :hint="t('catalogueSettings.addressHint')"
            persistent-hint
            density="compact"
            variant="outlined"
            class="mb-3"
            @keyup.enter="useAddress"
          />
          <div class="d-flex ga-2">
            <v-btn variant="text" prepend-icon="mdi-folder-search-outline" @click="chooseFolder">
              {{ t('catalogueSettings.pickFolder') }}
            </v-btn>
            <v-spacer />
            <v-btn color="primary" variant="flat" :disabled="!address" @click="useAddress">
              {{ t('catalogueSettings.use') }}
            </v-btn>
          </div>
          <!-- The whole setting, with a test that fetches into a scratch
               directory and keeps nothing, lives in Settings. -->
          <div class="text-caption text-medium-emphasis mt-3">
            {{ t('marketView.sourceInSettings') }}
          </div>
        </v-card>
      </v-menu>
    </template>

    <!-- The page's own scroll region, and it had none.
         `PageLayout`'s body is `display: flex; flex-direction: column` with
         `overflow: hidden`, so a page that does not bound itself does not
         overflow — its children **shrink**. That is what was on screen: the
         source line squeezed to a blue sliver a few pixels tall, the catalogue
         running under the bottom edge, and no scrollbar anywhere to reach it.
         The table pages avoid it by handing the data table `height="100%"`
         inside a `min-height: 0` wrapper; this one is expansion panels and a
         table, so it scrolls as one column. -->
    <div class="market-scroll">
      <ErrorAlert :error="market.error.value" class="mb-4" />

      <!-- Never fetched is not the same as empty, and the first one is the
           state a fresh install is genuinely in: nothing is embedded, so
           "no services found" would be a lie about why the list is blank. -->
      <v-empty-state
        v-if="!market.fetched.value && !market.loading.value"
        icon="mdi-package-variant-closed"
        :title="t('marketView.noCatalogue')"
        :text="t('marketView.noCatalogueBody')"
      >
        <template #actions>
          <v-btn color="primary" prepend-icon="mdi-swap-horizontal" @click="sourceOpen = true">
            {{ t('marketView.chooseSource') }}
          </v-btn>
        </template>
      </v-empty-state>

      <template v-else>
        <!-- The `.env` → instances.json handover, before the catalogue because
             on a workspace that has not migrated the instance list below is
             empty for a reason that has nothing to do with what is installed. -->
        <MarketHandoverBanner :market="market" />

        <!-- Two columns: what could be installed, and what is.
             They were stacked, so on a catalogue of twenty-five services the
             instance table — the half about *this* machine — was a scroll away
             below the fold, and an empty one read as if the page had ended.
             Side by side, installing something and seeing it appear are one
             glance apart. Below `lg` they stack again: two 300px columns are
             worse than one readable one. -->
        <div class="market-columns">
          <!-- The same card the settings panes are built from, because these
               are the same thing: a titled group of related controls. They were
               a bare `h3` over loose content, which on a page that also carries
               an alert and a source line left nothing saying where one list
               ended and the next began. Each scrolls inside its own card rather
               than growing the page — the catalogue is twenty-five services and
               the instance table is however many somebody has made. -->
          <MarketCatalogueTree
            v-model:opened="opened"
            class="market-col"
            :market="market"
            :items="visibleTree"
            @create="askToCreate"
            @override="(target) => (overrideTarget = target)"
          />

          <MarketInstancesTable
            class="market-col"
            :market="market"
            @detail="(service) => (detailTarget = service)"
            @settings="openSettings"
          />
        </div>
      </template>
    </div>

    <!-- Reloaded on apply rather than patched in place: applying rewrites the
         table and recreates the container, so the ports and the enabled flag
         the row shows are both answers this page has just made stale. -->
    <InstanceSettingsSheet
      v-model="settingsSheet"
      :instance="settingsInstance"
      @applied="market.load()"
    />

    <!-- Asked before an instance exists, because that is when a first-boot
         password can still be set. -->
    <InstanceCreateDialog v-model="createDialog" :target="createTarget" @create="doCreate" />

    <!-- One sheet for whichever row is open; `service` is what it reads. -->
    <ServiceDetailSheet
      :service="detailTarget"
      :model-value="!!detailTarget"
      @update:model-value="detailTarget = $event ? detailTarget : null"
    />

    <!-- One sheet for whichever version is open, like the detail sheet above.
         `changed` reloads the catalogue: the version row carries the override
         count, so it is stale the moment anything in here succeeds. -->
    <PackageOverrideSheet
      :service="overrideTarget?.service ?? ''"
      :version="overrideTarget?.version ?? ''"
      :model-value="!!overrideTarget"
      @update:model-value="overrideTarget = $event ? overrideTarget : null"
      @changed="market.load()"
    />

    <PackageAuthorDialog v-model="authorOpen" />
  </PageLayout>
</template>

<style scoped>
/* Takes the room the card has and scrolls inside it, rather than letting the
   flex column distribute a fixed height across children that each wanted more.
   `min-height: 0` is the half that is easy to leave out and is the half that
   matters: without it a flex item's floor is its content, so the container
   cannot be smaller than the list and the page grows instead of scrolling. */
.market-scroll {
  flex: 1 1 auto;
  min-height: 0;
  overflow-y: auto;
  /* A long address in the source line, or a package name in a narrow window,
     must not widen the page — the horizontal overflow was the other half of
     what was on screen, with the toggle's label cut off at the right edge. */
  overflow-x: hidden;
  padding: 16px;
}

/* Alerts, headings and panels keep their natural height. They are flex items of
   the column above and every one of them was being compressed to fit. */
.market-scroll > * {
  flex: 0 0 auto;
}

/* The catalogue and this machine, side by side.
   `minmax(0, …)` on both tracks rather than `1fr` alone: a grid item's floor is
   its content, so a long container name or a wide table would push the column
   past its share and the page would scroll sideways — the failure this page
   already had once. */
/* A quarter and three quarters. The catalogue is a tree of names and reads fine
   narrow; the instance table is eight columns and is where the work happens. */
.market-columns {
  display: grid;
  grid-template-columns: minmax(0, 1fr) minmax(0, 3fr);
  gap: 24px;
  align-items: start;
}

.market-col {
  min-width: 0;
}

/* Side by side, the two cards are exactly as tall as the space under the
   source line and each scrolls inside itself — so the page never scrolls and
   the two headers stay level. Stacked, none of this applies: there the page is
   the scroll and a card pinned to the viewport would hide the other one. */
@media (min-width: 1281px) {
  .market-scroll {
    overflow-y: hidden;
    display: flex;
    flex-direction: column;
  }
  .market-columns {
    flex: 1 1 auto;
    min-height: 0;
    /* Overrides the `start` above, which is what a grid does by default here
       and is why the two cards were different heights: each took its content's
       height instead of the row's. */
    align-items: stretch;
  }
  .market-col {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }
  /* The card's own body, so the scroll box below is a flex child of it rather
     than of the card — a scroll region whose parent has no height of its own
     grows instead of scrolling. */
  .market-col :deep(.group-body) {
    display: flex;
    flex-direction: column;
    flex: 1 1 auto;
    min-height: 0;
  }
  /* The scroll box is the only thing in the column that grows.
     Vuetify's `.v-input` is `flex: 1 1 auto`, which is right in the row it was
     written for and means "grow taller" here — so with the tree collapsed the
     search field split the leftover height with it and stood at twice its own
     size, a 40px input in an 80px box with the label adrift in the middle of
     it. It is a control, not a pane: it keeps the height it asks for. */
  .market-col :deep(.group-body) > .v-input {
    flex: 0 0 auto;
  }
}

/* Below this the two columns are narrower than the tables inside them, and a
   catalogue you have to scroll horizontally is worse than one under the other. */
@media (max-width: 1280px) {
  .market-columns {
    grid-template-columns: minmax(0, 1fr);
  }
}

.font-mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  overflow-wrap: anywhere;
}
</style>
