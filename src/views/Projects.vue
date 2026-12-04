<script setup>
import { computed, nextTick, onMounted, ref } from 'vue';
import { useI18n } from 'vue-i18n';
import { useRouter } from 'vue-router';
import { useInventoryStore } from '@/stores/inventory';
import { useOperationsStore } from '@/stores/operations';
import { useAdoption, IMPORT_SOURCES } from '@/composables/useAdoption';
import { useFavourites } from '@/composables/useFavourites';
import { useHostsPrompt } from '@/composables/useHostsPrompt';
import { useProjectRowActions } from '@/composables/useProjectRowActions';
import { useTauriEvent } from '@/composables/useTauriEvent';
import { useWorktreeIndex } from '@/composables/useWorktrees';
import { useAppStore } from '@/stores/app';
import { parentDomain, runtimeLook } from '@/lib/manifest';
import { EVENTS, REFRESH_TRIGGERS } from '@/lib/events';
import PageLayout from '@/components/PageLayout.vue';
import ErrorAlert from '@/components/ErrorAlert.vue';
import HostsDialog from '@/components/HostsDialog.vue';
import ProjectDeleteDialog from '@/components/ProjectDeleteDialog.vue';
import UnmanagedDialog from '@/components/UnmanagedDialog.vue';
import ComposeMigrationDialog from '@/components/ComposeMigrationDialog.vue';

const { t } = useI18n();
const router = useRouter();
const inventory = useInventoryStore();
const ops = useOperationsStore();
const app = useAppStore();

const search = ref('');
const actionError = ref(null);

const hostsFixFor = ref(null);

// A build that finishes on a name this machine cannot resolve asks about it
// here, rather than leaving the warning icon on the row to be noticed later.
// The same review dialog the icon opens — nothing is written unelevated and
// nothing is written unread.
useHostsPrompt((domain) => (hostsFixFor.value = domain));

const deleteTarget = ref(null);

/*
 * There is no `staleManifests` set any more, and that is the point.
 *
 * The badge used to be an accumulator: every `manifest:changed` the watcher
 * emitted added a name, and only a successful regenerate took one out. The
 * watcher cannot tell whose write it saw, so creating a project — the app
 * writing `stackvo.json`, then regenerating from it — added the name and
 * nothing removed it. The badge appeared on every new project and stayed.
 *
 * It reads `item.generatedStale` now, which the backend measures from the
 * manifest's timestamp against the generated output's. A watcher event only
 * triggers a reload; the answer comes from the files.
 */

/**
 * Which of these projects are worktrees, by name (N) — read once for the page;
 * see `useWorktreeIndex`.
 */
const { worktrees, load: loadWorktrees } = useWorktreeIndex();

/**
 * Rows grouped by parent domain, but only where a parent means something.
 *
 * The rule itself lives in `manifest.js` so it can be tested on its own; what
 * is left here is the counting. A parent with a single project keeps its own
 * domain as the key, so Vuetify makes a group of one and the header slot skips
 * it — the row then reads exactly as it did before grouping existed.
 */
const rows = computed(() => {
  const counts = new Map();
  for (const p of inventory.projects) {
    const parent = parentDomain(p.domain, app.tld);
    if (parent) counts.set(parent, (counts.get(parent) ?? 0) + 1);
  }
  return inventory.projects.map((p) => {
    const parent = parentDomain(p.domain, app.tld);
    return {
      ...p,
      worktree: worktrees.value.get(p.name) ?? null,
      // `null` when it stands alone, which is the table's own escape hatch: a
      // group with a null value has its header skipped and its rows always
      // flattened. Giving each one its own key instead made a group of one —
      // and groups start closed, so the header was suppressed, nothing was
      // left to open it, and five projects vanished from the page.
      parentDomain: parent && counts.get(parent) > 1 ? parent : null,
      // A field rather than a lookup in the cell: the table sorts on it, and a
      // sort key that is not on the row is a column that does not sort.
      favourite: favourites.isFavourite(p.name),
      // Flattened for the same reason. `git` is an object or null, and sorting
      // twenty rows by an object sorts them by nothing — the three states have
      // to be one comparable value for the column header to do anything.
      repo: p.git ? (p.git.remote ? 2 : 1) : 0,
    };
  });
});

/**
 * Groups start expanded.
 *
 * The table keeps that state internally — `opened` is a ref inside its own
 * composable, with no prop to seed it and nothing exposed on the component to
 * reach it. The only handle is `toggleGroup`, handed to this slot, so opening
 * has to be asked for from here.
 *
 * Deferred and remembered, for two reasons. Toggling during render mutates
 * state the same render reads, which Vue rightly complains about; and a group
 * the user collapsed must stay collapsed, so this fires once per group and
 * never again — `seen` is a plain Set rather than a ref because nothing should
 * re-render when it changes.
 */
const seen = new Set();
function openByDefault(item, isGroupOpen, toggleGroup) {
  const open = isGroupOpen(item);
  if (!open && !seen.has(item.id)) {
    seen.add(item.id);
    nextTick(() => toggleGroup(item));
  }
  // Returned so the binding that calls this reflects real state rather than
  // being an attribute that is always empty — an attribute that says nothing
  // is a worse home for a side effect than one that says something.
  return open;
}

const groupBy = [{ key: 'parentDomain', order: 'asc' }];

/**
 * The two narrowings the search box cannot express.
 *
 * Search matches text, and the two questions actually asked of this page are
 * not about text: "what is running right now" and "the handful I work on".
 * Typing a name answers neither, and sorting only moves them to the top of a
 * list you still have to read past.
 *
 * Filters rather than modes: both are visible while they are on and both clear
 * from the empty state, so neither can become a thing somebody is stuck in
 * wondering where their projects went. That is the same rule the inventory
 * store follows in refusing to hide broken projects.
 */
const statusFilter = ref('all');
const favouritesOnly = ref(false);

const STATUS_FILTERS = computed(() => [
  { value: 'all', label: t('projectsView.filter.all') },
  { value: 'running', label: t('projectsView.filter.running') },
  { value: 'stopped', label: t('projectsView.filter.stopped') },
  { value: 'unbuilt', label: t('projectsView.filter.unbuilt') },
]);

/**
 * Stopped means built and not running.
 *
 * A project with no image is not stopped, it has never started — and putting
 * the two together would make "stopped" the answer for a fresh checkout, which
 * is the one case where the next step is different.
 */
const visibleRows = computed(() =>
  rows.value.filter((row) => {
    if (favouritesOnly.value && !row.favourite) return false;
    if (statusFilter.value === 'running') return row.running;
    if (statusFilter.value === 'stopped') return row.built && !row.running;
    if (statusFilter.value === 'unbuilt') return !row.built;
    return true;
  })
);

/**
 * How many narrowings are on, for the badge on the funnel.
 *
 * The search term is not one of them: it is typed into a box that shows it
 * back, so it never needs a second indicator — while the two behind the menu
 * are invisible the moment the menu closes, which is what the count is for.
 */
const activeFilters = computed(
  () => (statusFilter.value !== 'all' ? 1 : 0) + (favouritesOnly.value ? 1 : 0)
);

/** Is anything narrowing the list — so an empty table is a filter, not a void? */
const narrowed = computed(() => !!search.value || activeFilters.value > 0);

function clearFilters() {
  search.value = '';
  statusFilter.value = 'all';
  favouritesOnly.value = false;
}

/**
 * Ordered by domain, inside a group and out.
 *
 * The table sorts by the group key before anything else, so without this the
 * rows arrived in whatever order the inventory returned them — which is the
 * order Docker happened to answer in, and changes between refreshes.
 */
/**
 * Starred projects first, then by domain.
 *
 * A sort rather than a filter: nothing is hidden, so this cannot become a mode
 * somebody gets stuck in — the same reason the inventory store refuses to hide
 * broken projects.
 */
const favourites = useFavourites();
const sortBy = [
  { key: 'favourite', order: 'desc' },
  { key: 'domain', order: 'asc' },
];

const headers = computed(() => [
  // Named even though the column shows a star and no text. An empty `<th>` is
  // a column a screen reader announces as nothing while reading every cell
  // under it — axe's `empty-table-header`. `.visually-hidden` keeps the header
  // row looking exactly as it did.
  {
    title: t('projectsView.colFavourite'),
    key: 'favourite',
    sortable: false,
    align: 'center',
    width: 44,
  },
  { title: t('projectsView.colDomain'), key: 'domain', sortable: true, align: 'start' },
  // The server used to be a column of its own. It is meaningful for exactly one
  // runtime out of eight — `manifest::read` warns that `server` is ignored on
  // anything but PHP — so seven rows in eight paid a column's width for an
  // em dash. It rides along in this cell instead, where a PHP project reads
  // "PHP 8.3 · nginx" and nothing else has to explain a blank.
  { title: t('projectsView.colRuntime'), key: 'runtime', sortable: true, align: 'start' },
  // Where the code came from. Sortable on purpose: "which of these did I clone
  // and which did I start here" is the question it answers, and answering it
  // by eye down a column of twenty is what sorting is for.
  {
    title: t('projectsView.colRepo'),
    key: 'repo',
    sortable: true,
    align: 'center',
    width: 72,
  },
  {
    title: t('projectsView.colConfiguration'),
    key: 'configuration',
    sortable: false,
    align: 'center',
    width: 120,
  },
  {
    title: t('projectsView.colStopStart'),
    key: 'control',
    sortable: false,
    align: 'center',
    width: 100,
  },
  {
    title: t('projectsView.colRestart'),
    key: 'restart',
    sortable: false,
    align: 'center',
    width: 100,
  },
  {
    title: t('projectsView.colTerminal'),
    key: 'terminal',
    sortable: false,
    align: 'center',
    width: 100,
  },
  { title: t('projectsView.colOpen'), key: 'open', sortable: false, align: 'center', width: 100 },
  {
    title: t('projectsView.colDetail'),
    key: 'detail',
    sortable: false,
    align: 'center',
    width: 100,
  },
  // Everything the row can do, said in words.
  //
  // Not a replacement for the columns before it — they are one click and this
  // is two, and the fast path is worth keeping for the acts done constantly.
  // What it adds is a name for each of them: a row of glyphs is a row of things
  // you learn by pressing them.
  //
  // Two acts are *only* here, and both were columns until they were not:
  //
  // - **Delete.** A destructive act one press away, in a table where the row
  //   above and the row below look the same, is a row somebody removes while
  //   aiming at the one under it. Behind a menu it costs a deliberate second
  //   press, which is the whole of what it needed.
  // - **Rebuild.** It shared a hammer with Build in the column beside it and
  //   meant something else — regenerate, build the image, recreate the
  //   container, against Build's first image. Two identical glyphs meaning two
  //   things is the case a name fixes and an icon cannot.
  //
  // It is also where the acts that never had a column live — applying a
  // changed manifest, fixing a hosts entry, opening the folder or the editor —
  // which until now were either a small icon beside the domain you had to know
  // was clickable, or only on the detail page.
  {
    title: t('projectsView.colMore'),
    key: 'more',
    sortable: false,
    align: 'center',
    width: 56,
  },
]);

/**
 * The row's acts — its columns and its overflow menu — and the delete the
 * dialog confirms. The hosts review and the delete dialog are this page's, so
 * the two menu entries that open them hand back here.
 */
const { build, start, stop, restart, openSite, openTerminal, remove, applyChange, rowActions } =
  useProjectRowActions(actionError, {
    onFixHosts: (domain) => (hostsFixFor.value = domain),
    onDelete: (project) => (deleteTarget.value = project),
  });

/**
 * What the runtime cell says: a glyph, a name and a version — and, for PHP, the
 * server as well.
 *
 * This cell used to be a two-way branch: `runtime === 'node'` drew Node and
 * *everything else* drew PHP. The app builds eight runtimes, so a Go project
 * appeared in the table as "PHP N/A" under an elephant, and so did Ruby, Rust,
 * Python, Bun and Deno. It was not a rounding error in the label — the row was
 * naming the wrong language.
 *
 * The version lives in a different block per family, which is what makes a
 * single expression impossible here: `php.version`, `node.version`, and one
 * `lang` block shared by the six `LANG_RUNTIMES`, keyed in the file by the
 * runtime's own name.
 */
function runtimeOf(item) {
  const look = runtimeLook(item.runtime);

  const version =
    item.manifest[item.runtime]?.version ??
    item.manifest.lang?.version ??
    item.manifest.php?.version;

  return {
    icon: look.icon,
    label: version ? `${look.label} ${version}` : look.label,
    // Ignored everywhere else — `manifest::read` says so in a warning — so it
    // is shown where it means something and nowhere else.
    server: item.runtime === 'php' ? item.manifest.server || null : null,
  };
}

/**
 * Code on this machine StackVo is not running — adoptable folders, other tools'
 * sites, compose files — counted on the overflow button and listed in
 * `UnmanagedDialog`. One instance for both, so the badge counts what the dialog
 * shows.
 */
const adoption = useAdoption(actionError);
const { unmanagedOpen, unmanagedCount, pickInstall, loadAdoptable, loadImports } = adoption;

/** Dropped on unmount, including any subscription still resolving then. */
const events = useTauriEvent();

onMounted(async () => {
  favourites.load();
  inventory.loadProjects();
  loadAdoptable();
  loadImports();
  loadWorktrees();

  // The list itself is reloaded by the shell, which listens to the same
  // events; a second `loadProjects` here was the same request twice.
  //
  // A worktree arriving or leaving is a project arriving or leaving, and it
  // travels on the same events — so the badge is refreshed by the same nudge
  // rather than by a second subscription that could drift out of step.
  await events.on(REFRESH_TRIGGERS, () => loadWorktrees());

  // The watcher reports a manifest change; it does not regenerate. Rebuilding a
  // container under someone who is mid-edit is worse than the staleness.
  //
  // The event is a nudge to look again, not the answer: whether the project is
  // actually behind its generated output is `generatedStale`, which the reload
  // brings back with the row.
  await events.on(['manifest:changed'], () => inventory.loadProjects());

  await events.on(['hosts:changed'], () => inventory.loadProjects());

  // A folder arriving in the parked directory. This is what makes the badge a
  // live number instead of one from whenever the view last mounted: clone a
  // repository into the project folder and the count goes up, which is the
  // whole of what parking a directory means.
  //
  // Refetch rather than believe the payload. The event names a folder that
  // appeared; only `project_adoptable` can say whether it is adoptable, and a
  // clone of a repository that ships its own `stackvo.json` is not.
  await events.on(EVENTS.folder, () => {
    loadAdoptable();
    inventory.loadProjects();
  });
});
</script>

<template>
  <PageLayout
    help="page-projects"
    top-icon="mdi-folder-multiple"
    :top-title="t('projectsView.title')"
    :top-subtitle="t('projectsView.subtitle')"
    :bar-title="t('projectsView.list')"
  >
    <template #bar-append>
      <div class="d-flex ga-2 align-center">
        <v-chip size="large" variant="tonal" color="success">
          {{ inventory.runningProjects.length }} / {{ inventory.projects.length }}
          {{ t('projectsView.running') }}
        </v-chip>
        <v-btn
          icon
          variant="tonal"
          size="small"
          elevation="0"
          :aria-label="t('newProject.title')"
          :disabled="!app.hasWorkspace"
          @click="app.newProjectOpen = true"
        >
          <v-icon>mdi-plus</v-icon>
          <v-tooltip activator="parent" location="bottom">{{ t('newProject.title') }}</v-tooltip>
        </v-btn>
        <v-btn
          icon
          variant="tonal"
          size="small"
          elevation="0"
          :aria-label="t('app.refresh')"
          :loading="inventory.loadingProjects"
          @click="inventory.loadProjects()"
        >
          <v-icon>mdi-refresh</v-icon>
          <v-tooltip activator="parent" location="bottom">{{ t('app.refresh') }}</v-tooltip>
        </v-btn>

        <!-- The things you do to the workspace rather than to a project. Both
             of them answer "there is code on this machine StackVo is not
             running", which is a question about the folder the table is a view
             of — so it belongs beside the table's own controls. -->
        <!-- Bounded. A menu sizes itself to its widest child, and a subtitle is
             a sentence — unbounded, the first version ran the full width of the
             window because one row explained itself in a line of prose. -->
        <v-menu location="bottom end" min-width="280" max-width="360">
          <template #activator="{ props: menu }">
            <v-btn
              v-bind="menu"
              icon
              variant="tonal"
              size="small"
              elevation="0"
              class="mr-2"
              :aria-label="t('unmanaged.title')"
            >
              <!-- The number, not a dot: "eleven folders are sitting there
                   undeclared" is the whole of what the strip above the table
                   used to say at a glance, and a dot says only "something". -->
              <v-badge
                :model-value="!!unmanagedCount"
                :content="unmanagedCount"
                color="primary"
                offset-x="-2"
                offset-y="-2"
              >
                <v-icon>mdi-dots-vertical</v-icon>
              </v-badge>
              <v-tooltip activator="parent" location="bottom">
                {{ t('unmanaged.title') }}
              </v-tooltip>
            </v-btn>
          </template>

          <v-list density="compact" class="more-menu">
            <v-list-subheader>{{ t('unmanaged.title') }}</v-list-subheader>

            <!-- Every item says what it does under its name. A menu where one
                 row is explained and the next two are not reads as the first
                 one needing an excuse.

                 The count is folders and sites together, as the badge is:
                 "{n} folders" would read 0 on a machine whose only unmanaged
                 code is a XAMPP installation. -->
            <v-list-item
              prepend-icon="mdi-folder-search-outline"
              :title="t('unmanaged.review')"
              :subtitle="
                unmanagedCount
                  ? t('unmanaged.waiting', { n: unmanagedCount })
                  : t('unmanaged.nothing')
              "
              @click="unmanagedOpen = true"
            />

            <v-divider class="my-1" />

            <!-- The scans that ran on load only looked where the installers
                 put things. This is for the second drive. -->
            <v-list-item
              v-for="source in IMPORT_SOURCES"
              :key="source"
              prepend-icon="mdi-folder-open-outline"
              :title="t('imports.pick', { tool: source })"
              :subtitle="t('unmanaged.pickExplain')"
              @click="pickInstall(source)"
            />
          </v-list>
        </v-menu>
      </div>
    </template>

    <ErrorAlert
      :error="actionError || inventory.projectsError"
      type="error"
      closable
      class="ma-2"
      @close="actionError = null"
    />

    <!-- Unmanaged code, and the compose review it can open. Both read the
         same `useAdoption` instance as the overflow menu above. -->
    <UnmanagedDialog :adoption="adoption" />
    <ComposeMigrationDialog :adoption="adoption" />

    <!-- One control, not a row of them. Four status buttons and a star beside
         the search box was a second toolbar competing with the page's own, and
         the widths of four translated words decided how much room was left to
         type in. They are a menu on the end of the field now.
         The field still says what is on: the funnel takes the accent colour
         and carries a count while anything is narrowing the list, because a
         filter you cannot see is a filter you get stuck in. -->
    <v-text-field
      v-model="search"
      prepend-inner-icon="mdi-magnify"
      :label="t('projectsView.searchPlaceholder')"
      class="rounded-0 search-field"
      variant="filled"
      rounded="0"
      single-line
      hide-details
      clearable
    >
      <template #append-inner>
        <v-menu location="bottom end" min-width="240" :close-on-content-click="false">
          <template #activator="{ props: menu }">
            <v-btn
              v-bind="menu"
              icon
              size="small"
              variant="text"
              class="filter-btn"
              :color="activeFilters ? 'primary' : undefined"
              :aria-label="t('projectsView.filter.title')"
              @click.stop
            >
              <v-badge :model-value="!!activeFilters" :content="activeFilters" color="primary">
                <v-icon size="small">
                  {{ activeFilters ? 'mdi-filter' : 'mdi-filter-outline' }}
                </v-icon>
              </v-badge>
              <v-tooltip activator="parent" location="bottom">
                {{ t('projectsView.filter.title') }}
              </v-tooltip>
            </v-btn>
          </template>

          <v-list density="compact" class="py-2 px-2">
            <v-list-subheader>{{ t('projectsView.filter.status') }}</v-list-subheader>
            <!-- Checkmarks rather than a radio group: the state has to be
                 readable at a glance in a menu that stays open, and a list item
                 that merely looks selected reads as hover. -->
            <v-list-item
              v-for="f in STATUS_FILTERS"
              :key="f.value"
              :active="statusFilter === f.value"
              :prepend-icon="statusFilter === f.value ? 'mdi-check' : 'mdi-blank'"
              :title="f.label"
              @click="statusFilter = f.value"
            />

            <v-divider class="my-1" />

            <!-- Not a fifth status. It narrows *with* the status rather than
                 instead of it, and "my starred projects that are running" is
                 the pair somebody actually wants. -->
            <v-list-item
              :active="favouritesOnly"
              :prepend-icon="favouritesOnly ? 'mdi-star' : 'mdi-star-outline'"
              :base-color="favouritesOnly ? 'warning' : undefined"
              :title="t('projectsView.filter.favourites')"
              @click="favouritesOnly = !favouritesOnly"
            />

            <template v-if="activeFilters">
              <v-divider class="my-1" />
              <v-list-item
                prepend-icon="mdi-filter-off-outline"
                :title="t('projectsView.filter.clear')"
                @click="clearFilters"
              />
            </template>
          </v-list>
        </v-menu>
      </template>
    </v-text-field>

    <div class="table-wrap">
      <v-data-table
        :headers="headers"
        :items="visibleRows"
        :group-by="groupBy"
        :sort-by="sortBy"
        :search="search"
        :loading="inventory.loadingProjects"
        items-per-page="-1"
        class="elevation-0"
        fixed-header
        hover
        item-value="name"
        striped="even"
        hide-default-footer
        height="100%"
        density="compact"
      >
        <!-- Standalone projects never reach this slot: their group value is
             null and the table skips the header for those outright. The guard
             is here anyway so a future key change cannot quietly reintroduce a
             one-row group with a heading over it. -->
        <template #group-header="{ item, columns, toggleGroup, isGroupOpen }">
          <tr
            v-if="item.items.length > 1"
            class="group-row"
            :data-open="openByDefault(item, isGroupOpen, toggleGroup)"
          >
            <td :colspan="columns.length">
              <div class="d-flex align-center ga-2">
                <v-btn
                  icon
                  size="x-small"
                  variant="text"
                  :aria-label="item.value"
                  @click="toggleGroup(item)"
                >
                  <v-icon>{{
                    isGroupOpen(item) ? 'mdi-chevron-down' : 'mdi-chevron-right'
                  }}</v-icon>
                  <v-tooltip activator="parent" location="top">{{ item.value }}</v-tooltip>
                </v-btn>
                <v-icon size="small" icon="mdi-sitemap-outline" />
                <span class="font-weight-medium">{{ item.value }}</span>
                <v-chip size="x-small" variant="tonal">{{ item.items.length }}</v-chip>
              </div>
            </td>
          </tr>
        </template>

        <!-- The column shows a star and no words, and an empty `<th>` is a
             column a screen reader announces as nothing while reading every
             cell under it (axe's `empty-table-header`). The name is rendered
             and hidden rather than left out, so the header row looks exactly as
             it did. -->
        <template #header.favourite>
          <span class="visually-hidden">{{ t('projectsView.colFavourite') }}</span>
        </template>

        <template #item.favourite="{ item }">
          <v-btn
            icon
            size="x-small"
            variant="text"
            data-test="favourite"
            :aria-label="
              item.favourite
                ? t('projectsView.aria.unfavourite', { name: item.name })
                : t('projectsView.aria.favourite', { name: item.name })
            "
            @click="favourites.toggle(item.name)"
          >
            <v-icon :color="item.favourite ? 'warning' : undefined" size="small">
              {{ item.favourite ? 'mdi-star' : 'mdi-star-outline' }}
            </v-icon>
            <v-tooltip activator="parent" location="top">
              {{
                item.favourite
                  ? t('projectsView.aria.unfavourite', { name: item.name })
                  : t('projectsView.aria.favourite', { name: item.name })
              }}
            </v-tooltip>
          </v-btn>
        </template>

        <template #item.domain="{ item }">
          <div v-if="item.domain" class="d-flex align-center ga-2">
            <!-- A button, not an anchor. It carries no href — it calls a
                 command — and an anchor without one takes no focus and is
                 announced as text, so the whole table was unreachable by
                 keyboard. Found by the first run of the browser suite. -->
            <button
              type="button"
              class="domain-link"
              :disabled="!item.domainConfigured"
              @click="openSite(item)"
            >
              {{ item.domain }}
            </button>

            <!-- N. Without this the list shows `shop` and `shop-feature-x` as
                 two unrelated siblings, which is exactly the confusion
                 worktrees would otherwise introduce. -->
            <v-chip
              v-if="item.worktree"
              size="x-small"
              variant="tonal"
              label
              prepend-icon="mdi-source-branch"
              data-test="worktree-badge"
            >
              {{ t('projectsView.worktreeOf', { parent: item.worktree.parent }) }}
            </v-chip>

            <!-- A domain with no hosts entry cannot resolve. The web UI could
                 detect this; here the icon is also the fix. -->
            <v-tooltip v-if="!item.domainConfigured" location="top">
              <template #activator="{ props }">
                <v-icon
                  v-bind="props"
                  color="warning"
                  size="small"
                  :aria-label="t('projectsView.aria.fixHosts', { name: item.domain })"
                  :aria-hidden="false"
                  @click.stop="hostsFixFor = item.domain"
                  >mdi-alert-circle</v-icon
                >
              </template>
              <div class="text-caption">
                <strong>{{ t('projectsView.noDnsRecord') }}</strong><br />
                {{ t('projectsView.addToHosts') }}<br />
                <code>127.0.0.1 {{ item.domain }}</code>
              </div>
            </v-tooltip>

            <!-- Contract violations, shown rather than swallowed: the render
                 skips such projects without a word. -->
            <v-tooltip v-if="!item.manifestValid" location="top">
              <template #activator="{ props }">
                <v-icon v-bind="props" color="error" size="small">mdi-file-alert</v-icon>
              </template>
              <div class="text-caption">
                <strong>{{ t('projects.invalidManifest') }}</strong><br />
                <span v-for="(issue, i) in item.manifest.errors" :key="i">
                  {{ issue.code }} {{ issue.path }} — {{ issue.message }}<br />
                </span>
              </div>
            </v-tooltip>

            <v-tooltip v-if="item.generatedStale" location="top">
              <template #activator="{ props }">
                <v-icon v-bind="props" color="info" size="small" @click.stop="applyChange(item)"
                  >mdi-sync-alert</v-icon
                >
              </template>
              <span class="text-caption">
                {{
                  item.built ? t('projects.manifestChangedBuilt') : t('projects.manifestChanged')
                }}
              </span>
            </v-tooltip>
          </div>
          <span v-else class="text-medium-emphasis">—</span>
        </template>

        <template #item.runtime="{ item }">
          <v-icon start>{{ runtimeOf(item).icon }}</v-icon>
          {{ runtimeOf(item).label }}
          <!-- PHP's server, on the runtime it belongs to. Faint and after a
               separator, because it is a property of the runtime rather than a
               second thing the row is about. -->
          <span v-if="runtimeOf(item).server" class="text-medium-emphasis">
            · {{ runtimeOf(item).server }}
          </span>
        </template>

        <!-- Three states, and the middle one is the reason this is not a tick.
             A directory that was never versioned, a repository with local
             history and no upstream, and a clone: "did this come from
             somewhere" has three honest answers and a boolean would fold the
             first two together.

             The remote is in the tooltip rather than the cell. It is a URL —
             the widest thing that could go in a table — and it is read once,
             when somebody wants to know *which* repository. -->
        <template #item.repo="{ item }">
          <span v-if="!item.git" class="text-disabled">—</span>
          <v-btn
            v-else
            icon
            size="x-small"
            variant="text"
            :color="item.git.remote ? 'primary' : undefined"
            :aria-label="item.git.remote || t('projectsView.repoLocal')"
            @click.stop
          >
            <v-icon size="small">{{ item.git.remote ? 'mdi-source-branch' : 'mdi-git' }}</v-icon>
            <v-tooltip activator="parent" location="top">
              {{ item.git.remote || t('projectsView.repoLocal') }}
            </v-tooltip>
          </v-btn>
        </template>

        <template #item.configuration>
          <v-chip size="small" variant="tonal" color="grey" class="w-100">
            <v-icon start size="small">mdi-cog-outline</v-icon>{{ t('projectsView.default') }}
          </v-chip>
        </template>

        <template #item.control="{ item }">
          <v-btn
            v-if="!item.built"
            block
            size="small"
            color="info"
            variant="tonal"
            :loading="ops.isBusy(item.name)"
            :disabled="!app.engineUp || !item.manifestValid"
            :aria-label="t('projectsView.aria.build', { name: item.name })"
            @click="build(item)"
          >
            <v-icon>mdi-hammer-wrench</v-icon>
            <v-tooltip activator="parent" location="top">{{
              t('projectsView.menu.build')
            }}</v-tooltip>
          </v-btn>
          <v-btn
            v-else-if="item.running"
            block
            size="small"
            color="error"
            variant="tonal"
            :loading="ops.isBusy(item.name)"
            :aria-label="t('projectsView.aria.stop', { name: item.name })"
            @click="stop(item)"
          >
            <v-icon>mdi-stop</v-icon>
            <v-tooltip activator="parent" location="top">{{
              t('projectsView.menu.stop')
            }}</v-tooltip>
          </v-btn>
          <v-btn
            v-else
            block
            size="small"
            color="success"
            variant="tonal"
            :loading="ops.isBusy(item.name)"
            :disabled="!app.engineUp"
            :aria-label="t('projectsView.aria.start', { name: item.name })"
            @click="start(item)"
          >
            <v-icon>mdi-play</v-icon>
            <v-tooltip activator="parent" location="top">{{
              t('projectsView.menu.start')
            }}</v-tooltip>
          </v-btn>
        </template>

        <template #item.restart="{ item }">
          <v-btn
            v-if="item.running"
            block
            size="small"
            color="warning"
            variant="tonal"
            :loading="ops.isBusy(item.name)"
            :aria-label="t('projectsView.aria.restart', { name: item.name })"
            @click="restart(item)"
          >
            <v-icon>mdi-restart</v-icon>
            <v-tooltip activator="parent" location="top">{{
              t('projectsView.menu.restart')
            }}</v-tooltip>
          </v-btn>
        </template>

        <template #item.terminal="{ item }">
          <v-btn
            v-if="item.running"
            block
            size="small"
            color="info"
            variant="tonal"
            :aria-label="t('detail.externalTerminal')"
            @click="openTerminal(item)"
          >
            <v-icon>mdi-console</v-icon>
            <v-tooltip activator="parent">{{ t('detail.externalTerminal') }}</v-tooltip>
          </v-btn>
        </template>

        <template #item.open="{ item }">
          <!-- Only when the domain resolves; otherwise the browser shows an
               error page and the user has no idea why. -->
          <v-btn
            v-if="item.domain && item.running && item.domainConfigured"
            block
            size="small"
            color="primary"
            variant="tonal"
            :aria-label="t('projectsView.aria.open', { name: item.name })"
            @click="openSite(item)"
          >
            <v-icon>mdi-open-in-new</v-icon>
            <v-tooltip activator="parent" location="top">{{ item.domain }}</v-tooltip>
          </v-btn>
        </template>

        <template #item.detail="{ item }">
          <v-btn
            block
            size="small"
            color="info"
            variant="tonal"
            :aria-label="t('projectsView.aria.detail', { name: item.name })"
            @click="router.push(`/projects/${item.name}`)"
          >
            <v-icon>mdi-open-in-app</v-icon>
            <v-tooltip activator="parent" location="top">{{
              t('projectsView.colDetail')
            }}</v-tooltip>
          </v-btn>
        </template>

        <!-- The same acts as the columns, named, plus the ones that have no
             column of their own.
             Built from `rowActions(item)` rather than written out as fifteen
             `v-list-item`s with `v-if` on each: the conditions are the columns'
             own — a rebuild needs an image, a restart needs a running
             container — and duplicating them in a second place is how the menu
             and the row start disagreeing about what a project can do. -->
        <template #item.more="{ item }">
          <v-menu location="bottom end" min-width="240">
            <template #activator="{ props: menu }">
              <!-- Sized to its neighbours rather than to Vuetify's idea of an
                   icon button. `.v-btn--icon` adds 12px to the height at
                   default density, so this one circle stood taller than the
                   nine rectangles beside it and made the row look misaligned
                   at its own end. -->
              <v-btn
                v-bind="menu"
                icon
                size="small"
                variant="tonal"
                class="row-more"
                :aria-label="t('projectsView.aria.more', { name: item.name })"
              >
                <v-icon>mdi-dots-vertical</v-icon>
                <v-tooltip activator="parent" location="top">
                  {{ t('projectsView.colMore') }}
                </v-tooltip>
              </v-btn>
            </template>

            <v-list density="compact">
              <template v-for="action in rowActions(item)" :key="action.key">
                <v-divider v-if="action.divider" class="my-1" />
                <v-list-item
                  v-else
                  :prepend-icon="action.icon"
                  :title="action.title"
                  :base-color="action.colour"
                  :disabled="action.disabled"
                  @click="action.run()"
                />
              </template>
            </v-list>
          </v-menu>
        </template>

        <!-- Two empty states, not one.
             "Nothing here yet" and "nothing matched what you typed" are
             different situations with different next moves, and a single
             centred sentence answered neither: on a first run it named the
             problem and offered nothing, and after a typo it implied the
             projects were gone. Each now carries the action that resolves it. -->
        <template #no-data>
          <!-- A filter can empty this table as easily as a typo can, and the
               two look identical from here. The button clears both, so an empty
               table is never a place somebody is stuck in. -->
          <v-empty-state
            v-if="narrowed"
            icon="mdi-magnify-close"
            :title="t('projects.noMatch')"
            :text="
              search ? t('projects.noMatchText', { term: search }) : t('projects.noMatchFilter')
            "
          >
            <template #actions>
              <v-btn variant="tonal" prepend-icon="mdi-close" @click="clearFilters">
                {{ t('projects.clearSearch') }}
              </v-btn>
            </template>
          </v-empty-state>

          <v-empty-state
            v-else
            icon="mdi-folder-plus-outline"
            :title="t('projects.empty')"
            :text="t('projects.emptyText')"
          >
            <template #actions>
              <v-btn
                color="primary"
                variant="flat"
                prepend-icon="mdi-plus"
                :disabled="!app.hasWorkspace"
                @click="app.newProjectOpen = true"
              >
                {{ t('newProject.title') }}
              </v-btn>
            </template>
          </v-empty-state>
        </template>

        <template #bottom />
      </v-data-table>
    </div>

    <ProjectDeleteDialog v-model="deleteTarget" @confirm="remove" />

    <HostsDialog
      v-if="hostsFixFor"
      :add="[hostsFixFor]"
      :model-value="!!hostsFixFor"
      @update:model-value="hostsFixFor = $event ? hostsFixFor : null"
      @applied="inventory.loadProjects()"
    />
  </PageLayout>
</template>

<style scoped>
/* The overflow button, at the height of the action buttons it sits beside.
   Derived from the same variable they are, so a density change moves all of
   them together instead of moving nine and leaving one. */
.row-more.v-btn--icon {
  width: var(--v-btn-height);
  height: var(--v-btn-height);
}

/* The subtitles wrap instead of being clipped.
   Against a bounded menu the stock rule turns every explanation into its first
   four words and an ellipsis, which is a sentence that costs a line and says
   nothing. `white-space` is not what does it and setting that alone was the
   first, failed attempt: the truncation is `-webkit-line-clamp: 1` from
   `.v-list-item--one-line`, and a clamp only applies to `display:
   -webkit-box`. Both have to go, so the paragraph is a paragraph. */
.more-menu :deep(.v-list-item-subtitle) {
  display: block;
  -webkit-line-clamp: unset;
  white-space: normal;
  line-height: 1.35;
  padding-block: 2px;
}

/* A heading, not a row of data: it carries the parent domain and a count, and
   should read as the label above the rows rather than as one of them. */
.group-row td {
  background: rgba(var(--v-theme-on-surface), 0.04);
}

.domain-link {
  /* The reset a button needs to read as the text it replaced. */
  appearance: none;
  background: none;
  border: 0;
  padding: 0;
  font: inherit;
  text-align: inherit;

  color: inherit;
  cursor: pointer;
  text-decoration: none;
}

.domain-link:disabled {
  cursor: default;
}

.domain-link:hover {
  text-decoration: underline;
}

/* The search field keeps its natural height; the table fills the rest. */
.search-field {
  flex: 0 0 auto;
}

.table-wrap {
  flex: 1 1 auto;
  min-height: 0;
}

.table-wrap :deep(.v-table) {
  height: 100%;
}

/* Column labels are short phrases, and wrapping them onto a second line makes
   the header band twice the height of a row for no gain. They stay on one line
   and take the width they need. */
.table-wrap :deep(thead th) {
  white-space: nowrap;
}

.table-wrap :deep(.v-data-table-header__content) {
  flex-wrap: nowrap;
}
</style>
