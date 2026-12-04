<script setup>
import { useI18n } from 'vue-i18n';
import { bytes } from '@/lib/format';
import SettingsGroup from '@/components/SettingsGroup.vue';

/**
 * The catalogue column of the Market page: the search, the end-of-life switch
 * and the category → service → version tree with each version's acts.
 *
 * The tree's shape (`items`, already pruned to the open branches) and which
 * branches are open belong to the page; installing and removing go straight
 * to `useMarket`, and the two acts that open something the page owns — a new
 * instance, a version's files — are events.
 */
const props = defineProps({
  /** `useMarket()`, owned by the page. */
  market: { type: Object, required: true },
  /** The tree as the treeview is handed it — see `visibleTree` on the page. */
  items: { type: Array, required: true },
});

const opened = defineModel('opened', { type: Array, default: () => [] });
const emit = defineEmits(['create', 'override']);

const { t, locale } = useI18n();

/** The search and the end-of-life switch, which are the market's own refs. */
const { query, showOlder } = props.market;

/**
 * What the ⓘ on a category or service row has to say, one fact per entry.
 *
 * A list rather than a sentence. These were joined with middots — "5 versions ·
 * 2 end-of-life · Runs more than one version" — which reads as one statement
 * and is three: a count, a subset of that count, and a property of the service
 * that has nothing to do with either. Stacked, each is found by looking rather
 * than by parsing, and the glyph beside it says which kind of fact it is
 * before the words do.
 */
function countFacts(item) {
  const facts = [];

  if (item.kind === 'category') {
    facts.push({
      icon: 'mdi-cube-outline',
      text: t('marketView.serviceCount', { n: item.group.packages.length }),
    });
    if (item.group.hidden) {
      facts.push({
        icon: 'mdi-clock-alert-outline',
        text: t('marketView.hiddenCount', { n: item.group.hidden }),
      });
    }
    return facts;
  }

  // The package's own sentence, first and set apart. It used to be a second
  // line under the name, which made every row a different height and gave a
  // quarter-width column a hyphenated service name. It is a *fact about the
  // service* like the four below it, so it belongs in the one place the row
  // already keeps those — rather than in a tooltip of its own on the name,
  // which no keyboard reaches and no touch opens.
  const summary = item.kind === 'service' ? summaryOf(item.entry) : null;
  if (summary) {
    facts.push({ icon: 'mdi-text-short', text: summary, lead: true });
  }
  facts.push({
    icon: 'mdi-tag-outline',
    text: t('marketView.versionCount', { n: item.entry.versions.length }),
  });
  if (item.entry.hidden) {
    facts.push({
      icon: 'mdi-clock-alert-outline',
      text: t('marketView.hiddenCount', { n: item.entry.hidden }),
    });
  }
  // Here rather than on a glyph of its own beside the name. A row with two
  // information buttons on it invites the question of which one holds the
  // information, and in a quarter-width column the two took the room the
  // service name needed.
  if (item.entry.multiple) {
    facts.push({ icon: 'mdi-layers-triple-outline', text: t('marketView.multiVersion') });
  }
  // Whose package this is. The index has carried the field for as long as the
  // manifest had it and every published package fills it in, but nothing read
  // it — the same loss `keywords` had, and with a sharper edge: a catalogue
  // that means to carry third-party packages is asking somebody to run
  // somebody else's compose fragment, and who wrote it is the one fact they
  // weigh before saying yes.
  if (item.entry.maintainer) {
    facts.push({
      icon: 'mdi-account-outline',
      text: t('marketView.maintainer', { who: item.entry.maintainer }),
    });
  }
  return facts;
}

/**
 * The same facts on one line, for the button's accessible name.
 *
 * A screen reader is read a name, not a layout, so the stacking that helps the
 * eye is nothing to it. Derived from the same list rather than assembled
 * separately: a sentence built twice in two places is a sentence that comes
 * apart in one of them — and a tooltip is the only place this text lives on
 * screen, so the label is not a nicety, it is the reader who never hovers.
 */
const countLabel = (item) =>
  countFacts(item)
    .map((fact) => fact.text)
    .join(' · ');

/** The glyph for each of the three depths. */
const NODE_ICON = {
  category: 'mdi-folder-outline',
  service: 'mdi-cube-outline',
  version: 'mdi-tag-outline',
};

/**
 * The package's one-line summary in this locale, or null.
 *
 * Null for every package in the official catalogue today — none of the
 * twenty-five fills the field in — so the line is absent rather than empty,
 * and appears on its own the day a source starts publishing them.
 */
const summaryOf = (entry) => entry.summary?.[locale.value] ?? entry.summary?.en ?? null;

const supportColour = (support) =>
  ({ supported: 'success', deprecated: 'warning', eol: 'error' })[support] ?? 'default';

/**
 * A glyph per state, not one glyph in three colours.
 *
 * The mark is small and the state is the whole of what it says, so colour
 * cannot be the only thing carrying it — that is WCAG 1.4.1, and it is also
 * simply how this list is read: somebody scanning for the version that stopped
 * being patched should not have to resolve a hue to find it.
 */
const supportIcon = (support) =>
  ({
    supported: 'mdi-check-circle',
    deprecated: 'mdi-alert-circle',
    eol: 'mdi-close-circle',
  })[support] ?? 'mdi-help-circle';

/**
 * Everything the mark stands for, on one line, for its accessible name.
 *
 * Both facts used to be printed into the row itself. The date is the widest
 * thing in a column a quarter of the window wide, and for a supported version
 * it is a year a decade out — a number that decides nothing and pushes the ones
 * that do decide something off the end of the row. The tooltip stacks them; a
 * screen reader gets them joined, because it is read a name and not a layout.
 */
function supportLabel(version) {
  const state = t(`marketView.support.${version.support}`);
  return version.eolDate
    ? `${state} · ${t('marketView.supportUntil', { date: version.eolDate })}`
    : state;
}
</script>

<template>
  <SettingsGroup
    help="page-market-available"
    icon="mdi-store-outline"
    :title="t('marketView.available')"
    :description="t('marketView.availableDesc')"
  >
    <!-- In the body rather than in the header's append slot. This
       column is a quarter of the window and the header already
       carries a title and a description; the switch's label was
       being squeezed to one letter per line beside them. A row of
       its own costs nothing here and reads at any width. -->
    <!-- The catalogue had no search: twenty-five services and a
       hundred versions behind eight collapsed categories, and
       finding Valkey meant knowing it is filed under `cache`. It
       matches keywords and capabilities as well as names, because
       that is what the index publishes them for — MySQL is meant to
       be findable by typing `database`, and by typing `mariadb`. -->
    <v-text-field
      v-model="query"
      :label="t('marketView.search')"
      prepend-inner-icon="mdi-magnify"
      density="compact"
      variant="outlined"
      clearable
      hide-details
      class="mb-2"
    />

    <div class="d-flex align-center mb-2">
      <v-switch
        v-model="showOlder"
        :label="t('marketView.showOlder')"
        density="compact"
        hide-details
        color="primary"
      />
      <!-- Why an unsupported version is published at all, beside the
         switch that reveals them. It was four lines of prose under
         the heading, which is a paragraph everybody reads once and
         then scrolls past forever — and in a quarter-width column it
         cost more height than the catalogue it explained. On the
         button, and on its accessible name, so it is a sentence you
         ask for rather than one you step over. -->
      <v-btn icon size="small" variant="text" class="ml-1" :aria-label="t('marketView.eolWhy')">
        <v-icon size="small">mdi-information-outline</v-icon>
        <v-tooltip activator="parent" location="bottom" max-width="420">
          {{ t('marketView.eolWhy') }}
        </v-tooltip>
      </v-btn>
    </div>

    <!-- The catalogue's own shape, as one tree: a category holds
       services, a service holds versions. It replaced a vertical tab
       rail over expansion panels — two collapsing mechanisms stacked,
       each with its own idea of where you were.

       The `eager` those panels carried is not needed here and is not
       missing: `VTreeview` writes every descendant into the document
       and collapses it visually, so all twenty-five services are
       still findable by a browser and surveyable by a screen reader
       with the tree shut. Measured, not read about.

       `prepend-gap="0"` is what makes the indent lines visible, and
       it is not a spacing choice. The md3 blueprint this app runs
       sets `VList: { prependGap: 16 }`; `VList` turns any prepend gap
       into `--v-list-group-prepend: 0px`, `--prepend-width` reads
       that, and the lines are a grid of
       `repeat(var(--v-indent-parts), var(--prepend-width))` — so
       every column is zero pixels wide. The vertical trunk survives,
       because a 1px left border still paints on a zero-width box; the
       elbows are `width: 100%` of that box and vanish. One line down
       the left and nothing else, which is a plausible-looking tree
       and is why it took a while to see. Rendered both ways in a real
       browser before this was written. -->
    <div class="pane-scroll">
      <v-treeview
        v-model:opened="opened"
        :items="items"
        item-value="id"
        item-title="title"
        density="compact"
        :indent-lines="true"
        :prepend-gap="0"
        open-on-click
        bg-color="transparent"
        class="catalogue-tree"
      >
        <!-- A glyph per depth, as Vuetify's own treeview has. It is not
         decoration in a column this narrow: it is what tells a
         category from a service from a version at a glance, now that
         the words that used to do that have moved into tooltips. -->
        <template #prepend="{ item }">
          <v-icon size="small" class="mr-2">{{ NODE_ICON[item.kind] }}</v-icon>
        </template>

        <template #title="{ item }">
          <!-- Three rows out of one slot, because the tree is three
           depths of one thing and splitting them into components
           would put the version number and the category label in
           different files for no reason a reader would find. -->
          <template v-if="item.kind === 'version'">
            <span class="font-mono">{{ item.version.version }}</span>
            <v-chip v-if="item.version.recommended" size="x-small" color="primary" class="ml-2">
              {{ t('marketView.recommended') }}
            </v-chip>
            <!-- A mark, with the sentence on hover. This was a chip
               printing "Supported · 2032-04-30" into every row: the
               date is the widest thing in a column a quarter of the
               window wide, and on a supported version it is a year a
               decade away — it decides nothing and it crowds out the
               version number, which decides everything.

               A button rather than a coloured span, for the reason
               every other glyph in this file is one: a tooltip on
               something unfocusable is a tooltip the keyboard cannot
               reach, and the `aria-label` is what a screen reader
               gets instead of a shape. `.stop` because the row opens
               on click and reading a date is not asking for that. -->
            <v-btn
              icon
              size="x-small"
              variant="text"
              class="ml-1"
              :color="supportColour(item.version.support)"
              :aria-label="supportLabel(item.version)"
              @click.stop
            >
              <v-icon size="small">{{ supportIcon(item.version.support) }}</v-icon>
              <v-tooltip activator="parent" location="top">
                <div class="tip-line">
                  <v-icon size="x-small">{{ supportIcon(item.version.support) }}</v-icon>
                  <span>{{ t(`marketView.support.${item.version.support}`) }}</span>
                </div>
                <div v-if="item.version.eolDate" class="tip-line">
                  <v-icon size="x-small">mdi-calendar-range-outline</v-icon>
                  <span>{{ t('marketView.supportUntil', { date: item.version.eolDate }) }}</span>
                </div>
              </v-tooltip>
            </v-btn>
            <!-- What it costs to fetch, before deciding to. Also
               already on the wire and never shown. -->
            <span
              v-if="item.version.sizeBytes && !item.version.installed"
              class="text-caption text-medium-emphasis ml-2"
            >
              {{ bytes(item.version.sizeBytes) }}
            </span>
          </template>
          <!-- Just the name. "Runs more than one version" used to be a
             glyph of its own here, next to the count glyph, so a
             service row carried two buttons that both meant "here is
             something about this service" — and in a quarter-width
             column those two took the room the name needed. It says
             the same thing inside the count's tooltip now. -->
          <template v-else-if="item.kind === 'service'">
            <span class="font-weight-medium">{{ item.title }}</span>
          </template>
          <span v-else>{{ item.title }}</span>

          <!-- Beside the name it counts, not at the far end of the row.
           In the append slot it sat against the right edge with the
           whole width between it and the thing it was counting, and
           on a narrow column that gap is most of the row. `.stop`
           because the row opens on click and a count is not a reason
           to open anything. -->
          <v-btn
            v-if="item.kind !== 'version'"
            icon
            size="x-small"
            variant="text"
            class="ml-1"
            :aria-label="countLabel(item)"
            @click.stop
          >
            <v-icon size="small">mdi-information-outline</v-icon>
            <!-- One fact per line. The `aria-label` above carries the
               same facts joined into one string, because a screen
               reader is read a name and not a layout. -->
            <v-tooltip activator="parent" location="top" max-width="360">
              <!-- The sentence reads as prose and the counts read as a
                 list, so they are not drawn the same. `lang=""` on
                 the sentence: it is the package's own text in
                 whichever language it was published in, and claiming
                 this interface's language for it would be a guess
                 stated as a fact — the rule `SidecarsPane` follows
                 for the same kind of string. -->
              <div
                v-for="fact in countFacts(item)"
                :key="fact.text"
                :class="fact.lead ? 'tip-lead' : 'tip-line'"
                :lang="fact.lead ? '' : undefined"
              >
                <template v-if="fact.lead">{{ fact.text }}</template>
                <template v-else>
                  <v-icon size="x-small">{{ fact.icon }}</v-icon>
                  <span>{{ fact.text }}</span>
                </template>
              </div>
            </v-tooltip>
          </v-btn>
        </template>

        <!-- Only a version has anything to act on; a category and a
         service carry their count beside the name instead. -->
        <template #append="{ item }">
          <!-- Icons with the label in a tooltip. `icon` is a bare flag
           and the glyph goes in the slot: Vuetify reads
           `icon="mdi-…"` only while the slot is empty, and a tooltip
           *is* slot content — the prop form renders a blank button
           and nothing complains. `button-icons.spec.js` holds that
           rule.

           `.stop` on every one of them: the row opens on click, and
           a click that installed a package *and* toggled the node it
           was on would be one act reported as two. -->
          <template v-if="item.kind === 'version'">
            <v-btn
              v-if="!item.version.installed"
              icon
              size="small"
              variant="tonal"
              :aria-label="t('marketView.install')"
              :loading="market.working.value === item.id.slice('version:'.length)"
              @click.stop="market.install(item.entry.service, item.version.version)"
            >
              <v-icon size="small">mdi-download-outline</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.install') }}
              </v-tooltip>
            </v-btn>
            <template v-else>
              <v-btn
                icon
                size="small"
                variant="tonal"
                color="primary"
                class="mr-2"
                :aria-label="t('marketView.addInstance')"
                :loading="market.working.value === item.id.slice('version:'.length)"
                @click.stop="emit('create', item.entry.service, item.version.version)"
              >
                <v-icon size="small">mdi-plus</v-icon>
                <v-tooltip activator="parent" location="top">
                  {{ t('marketView.addInstance') }}
                </v-tooltip>
              </v-btn>
              <!-- The workspace's own copy of a file this package
               ships. Beside Uninstall rather than in the row's
               detail sheet: it is the answer to "this behaves unlike
               the documentation", and somebody asking that has no
               reason to open a sheet about the version. -->
              <v-btn
                icon
                size="small"
                variant="text"
                :color="item.version.overridden ? 'primary' : undefined"
                :aria-label="t('overrides.files')"
                @click.stop="
                  emit('override', { service: item.entry.service, version: item.version.version })
                "
              >
                <v-icon size="small">mdi-file-edit-outline</v-icon>
                <v-tooltip activator="parent" location="top">
                  {{
                    item.version.overridden
                      ? t('overrides.overriddenCount', { n: item.version.overridden })
                      : t('overrides.files')
                  }}
                </v-tooltip>
              </v-btn>
              <!-- Refused in Rust while an instance names it; disabled
               here so the refusal is visible before the click. The
               tooltip hangs off the span rather than the button: a
               disabled button emits no pointer events, so
               `activator="parent"` on it would go quiet in the one
               state whose sentence is the one worth reading. -->
              <span>
                <v-btn
                  icon
                  size="small"
                  variant="text"
                  :disabled="item.version.inUse"
                  :aria-label="t('marketView.uninstall')"
                  @click.stop="market.uninstall(item.entry.service, item.version.version)"
                >
                  <v-icon size="small">mdi-delete-outline</v-icon>
                </v-btn>
                <v-tooltip activator="parent" location="top">
                  {{ item.version.inUse ? t('marketView.inUse') : t('marketView.uninstall') }}
                </v-tooltip>
              </span>
            </template>
          </template>
        </template>
      </v-treeview>
    </div>
  </SettingsGroup>
</template>

<style scoped>
/* One fact of a tooltip, on its own line with its glyph.
 *
 * `align-items: start` rather than `center`: a fact long enough to wrap should
 * hang under its own first line, not centre the glyph against two lines of
 * text. `white-space: nowrap` is deliberately absent — Vuetify bounds the
 * tooltip and a fact that wraps is still a fact you can read. */
.tip-line {
  display: flex;
  align-items: start;
  gap: 6px;
  line-height: 1.5;
}

/* The glyph sits on the text's baseline rather than on the line box's top. */
.tip-line .v-icon {
  margin-top: 2px;
  flex: 0 0 auto;
}

/* The package's own sentence, above the counts and set apart from them. No
   glyph and no clamp: it is prose rather than a labelled fact, and the tooltip
   is where the whole of it can finally be read — the line it replaced was
   clamped to two because the column was a quarter of the window. */
.tip-lead {
  line-height: 1.4;
  padding-bottom: 4px;
  margin-bottom: 4px;
  border-bottom: 1px solid rgb(255 255 255 / 20%);
}

/* Each card keeps its own scroll rather than growing the page. A viewport
   fraction while the columns are stacked, because there the page scrolls and a
   pane with no ceiling would push the other one off the bottom; in the
   two-column layout below it is replaced by "whatever the row leaves". */
.pane-scroll {
  max-height: min(62vh, 720px);
  overflow-y: auto;
}

/* Side by side (see the page's own rule at the same width), the card is as
   tall as the row and this is the one thing in it that grows. */
@media (min-width: 1281px) {
  .pane-scroll {
    flex: 1 1 auto;
    min-height: 0;
    max-height: none;
  }
}

/* A quarter of the window, and a service name plus its chips is wider than
   that. Wrapping rather than truncating: the version number and the support
   chip are the two things a leaf exists to say, and an ellipsis takes the
   second one away. */
.catalogue-tree :deep(.v-list-item-title) {
  white-space: normal;
}

/* The count sits at the end of a row that already carries a name and a chip,
   so it gets the smallest share and gives it back when the row needs it. */
.catalogue-tree :deep(.v-list-item__append) {
  flex: 0 1 auto;
  min-width: 0;
}

.font-mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  overflow-wrap: anywhere;
}
</style>
