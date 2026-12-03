<script setup>
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { useTheme } from 'vuetify';
import { bytes, date, percent } from '@/lib/format';
import { heatLevel } from '@/composables/useContainerStats';
import PaneHeader from '@/components/PaneHeader.vue';

/**
 * One project's live resource use.
 *
 * First pane out of `ProjectDetail.vue` in the pane split — the view `Settings.vue`
 * used to sit beside at 0% coverage, and the last one still there.
 *
 * It takes its numbers as props rather than fetching them: the polling timer
 * belongs to the view, which starts and stops it with the container, and a pane
 * that polled on its own mount would keep a stopped container's chart moving.
 */
defineProps({
  stats: { type: Object, default: null },
  running: { type: Boolean, default: false },
  cpuSeries: { type: Array, default: () => [] },
  memoryPie: { type: Array, default: () => [] },
  networkPie: { type: Array, default: () => [] },
  diskPie: { type: Array, default: () => [] },
  heatmap: { type: Array, default: () => [] },
});

const { t } = useI18n();

/**
 * The charts, in the theme's colours rather than in a copy of them.
 *
 * Four colours were written into this pane and the stats composable as hex —
 * `#1976D2` twice over and `#2A313C` — and both are copies: the first of
 * `DEFAULT_APPEARANCE.primary`, the second of the graphite theme's
 * `surface-variant`. A user who moves the accent to purple got a purple
 * application with three blue pie charts and a blue sparkline in it, and on the
 * light theme the second slice of every pie was dark charcoal on a white card.
 *
 * `useTheme()` is reactive, so this follows the accent, the light/dark switch
 * and the neutral pack as they change, with no watcher and no reload.
 */
const theme = useTheme();
const colours = computed(() => theme.current.value.colors);

/**
 * A pie's slices, painted.
 *
 * By position and not by key: every pie here is *measured against remainder* —
 * used/free, down/up, read/write — so the first slice is the quantity and the
 * rest is the ground it is read against. `surface-variant` is that ground in
 * every theme this app ships, which is why the old hex only ever looked right
 * on one of them.
 */
const painted = (items) =>
  items.map((item, index) => ({
    ...item,
    color: index === 0 ? colours.value.primary : colours.value['surface-variant'],
  }));

/**
 * The CPU sparkline's gradient: accent through to the colour that means "up".
 *
 * `success` and not a second copy of `#4CAF50` for the same reason as above —
 * and it matters more here, because `success` is one of the three colours the
 * status palette rewrites for red-green deficiency. A hardcoded green ignored
 * that choice on the one chart where the choice was made.
 */
const sparkGradient = computed(() => [colours.value.primary, colours.value.success]);
</script>

<template>
  <!-- A stack of cards, not one card holding others: the four measurements, the
     composition and the activity grid are three views of the same container
     and none of them is inside another. -->
  <v-alert type="success" variant="tonal" class="mb-4" :icon="running ? 'mdi-pulse' : 'mdi-pause'">
    {{ running ? t('projectDetail.live') : t('projects.stopped') }}
  </v-alert>

  <v-row>
    <v-col cols="12" sm="6" lg="3">
      <v-card variant="flat" class="pane metric-tile">
        <div class="d-flex align-center mb-2">
          <v-icon size="18" color="info" class="mr-2">mdi-cpu-64-bit</v-icon>
          <span class="tile-label">{{ t('stats.cpu') }}</span>
          <v-spacer />
          <span class="text-h6 text-success">{{ percent(stats?.cpuPercent, 0) }}</span>
        </div>
        <v-sparkline
          :model-value="cpuSeries.length > 1 ? cpuSeries : [0, 0]"
          :gradient="sparkGradient"
          line-width="3"
          smooth="8"
          height="46"
        />
        <div class="tile-foot">{{ stats?.onlineCpus ?? '—' }} {{ t('stats.cores') }}</div>
      </v-card>
    </v-col>

    <v-col cols="12" sm="6" lg="3">
      <v-card variant="flat" class="pane metric-tile">
        <div class="d-flex align-center mb-2">
          <v-icon size="18" color="info" class="mr-2">mdi-memory</v-icon>
          <span class="tile-label">{{ t('stats.memory') }}</span>
          <v-spacer />
          <span class="text-h6 text-success">{{ percent(stats?.memoryPercent) }}</span>
        </div>
        <!-- Named: Vuetify emits `role="progressbar"` with a value and no
             name, so a screen reader read a bare number off a page with four
             of these on it. -->
        <v-progress-linear
          :aria-label="t('stats.memory')"
          :model-value="stats?.memoryPercent ?? 0"
          color="success"
          height="6"
          rounded
          class="my-4"
        />
        <div class="tile-foot">
          {{ bytes(stats?.memoryUsed) }} / {{ bytes(stats?.memoryLimit) }}
        </div>
      </v-card>
    </v-col>

    <v-col cols="12" sm="6" lg="3">
      <v-card variant="flat" class="pane metric-tile">
        <div class="d-flex align-center mb-2">
          <v-icon size="18" color="info" class="mr-2">mdi-harddisk</v-icon>
          <span class="tile-label">{{ t('projectDetail.disk') }}</span>
          <v-spacer />
          <span class="text-h6">{{ bytes(stats?.blockRead) }}</span>
        </div>
        <!-- No bar here, and that is the fix rather than the omission.
             This was `model-value="12"` — a hardcoded constant drawn beside
             the real read/write figures, so it read as a measurement and was
             a decoration. Block I/O is a pair of counters, not a ratio; there
             is no percentage to draw. -->
        <div class="my-4" />
        <div class="tile-foot">
          R {{ bytes(stats?.blockRead) }} / W {{ bytes(stats?.blockWrite) }}
        </div>
      </v-card>
    </v-col>

    <v-col cols="12" sm="6" lg="3">
      <v-card variant="flat" class="pane metric-tile">
        <div class="d-flex align-center mb-2">
          <v-icon size="18" color="info" class="mr-2">mdi-lan</v-icon>
          <span class="tile-label">{{ t('stats.network') }}</span>
          <v-spacer />
          <span class="text-body-2">
            <span class="text-success">↓{{ bytes(stats?.netRx) }}</span>
            <span class="text-warning ml-1">↑{{ bytes(stats?.netTx) }}</span>
          </span>
        </div>
        <v-divider color="success" thickness="2" class="my-4" />
        <div class="tile-foot">
          {{ stats?.pids ?? '—' }} pids · ↓{{ bytes(stats?.netRx) }} ↑{{ bytes(stats?.netTx) }}
        </div>
      </v-card>
    </v-col>
  </v-row>

  <v-card variant="flat" class="pane mt-4">
    <PaneHeader
      help="project-indicator-composition"
      icon="mdi-chart-donut"
      :title="t('projectDetail.composition')"
      :description="t('projectDetail.compositionExplain')"
    />

    <v-row v-if="stats" class="mt-2">
      <v-col
        v-for="c in [
          {
            key: 'mem',
            title: t('stats.memory'),
            items: painted(memoryPie),
            foot: `${percent(stats.memoryPercent, 0)} ${t('projectDetail.usedShort')}`,
          },
          {
            key: 'net',
            title: t('stats.network'),
            items: painted(networkPie),
            foot: `↓${bytes(stats.netRx)} / ↑${bytes(stats.netTx)}`,
          },
          {
            key: 'disk',
            title: t('dashboard.diskIo'),
            items: painted(diskPie),
            foot: `R${bytes(stats.blockRead)} / W${bytes(stats.blockWrite)}`,
          },
        ]"
        :key="c.key"
        cols="12"
        md="4"
        class="text-center"
      >
        <div class="text-body-2 mb-2">{{ c.title }}</div>
        <v-pie
          :items="c.items"
          :size="150"
          inner-cut="55"
          gap="1"
          :legend="false"
          animation
          class="justify-center"
        />
        <div class="tile-foot mt-2">{{ c.foot }}</div>
      </v-col>
    </v-row>

    <div v-else class="text-caption text-medium-emphasis py-8 text-center">
      {{ t('projects.stopped') }}
    </div>
  </v-card>

  <v-card variant="flat" class="pane">
    <PaneHeader
      help="project-indicator-cpu-activity"
      icon="mdi-calendar"
      :title="t('projectDetail.cpuActivity')"
      :description="t('projectDetail.cpuActivityExplain')"
    />

    <div v-if="!heatmap.length" class="text-caption text-medium-emphasis py-6 text-center">
      {{ t('projectDetail.noHistory') }}
    </div>

    <div v-else class="heatmap mt-3">
      <div class="heat-hours">
        <span v-for="h in [0, 6, 12, 18]" :key="h" :style="{ left: `${(h / 24) * 100}%` }">{{
          h
        }}</span>
      </div>
      <div v-for="day in heatmap" :key="day.label.toDateString()" class="heat-row">
        <span class="heat-day">
          {{ date(day.label, { weekday: 'short', day: 'numeric' }) }}
        </span>
        <div class="heat-cells">
          <v-tooltip v-for="(value, hour) in day.hours" :key="hour" location="top">
            <template #activator="{ props: tip }">
              <span v-bind="tip" class="heat-cell" :class="heatLevel(value)" />
            </template>
            <span class="text-caption">
              {{ hour }}:00 —
              {{ value === null ? t('projectDetail.noSample') : percent(value) }}
            </span>
          </v-tooltip>
        </div>
      </div>
      <div class="heat-legend">
        <span class="text-caption">{{ t('projectDetail.less') }}</span>
        <span v-for="l in ['l0', 'l1', 'l2', 'l3', 'l4']" :key="l" class="heat-cell" :class="l" />
        <span class="text-caption">{{ t('projectDetail.more') }}</span>
      </div>
    </div>
  </v-card>
</template>

<style scoped>
/* This pane's own: the four metric tiles and the heat grid. They lived in
   `project-panes.css` while nothing else used them. */
.metric-tile {
  height: 100%;
}

/* Heatmap ------------------------------------------------------------------ */
.heatmap {
  position: relative;
}

.heat-hours {
  position: relative;
  height: 16px;
  margin-inline-start: 64px;
  font-size: 0.68rem;
  opacity: 0.6;
}

.heat-hours span {
  position: absolute;
}

.heat-row {
  display: flex;
  align-items: center;
  gap: 8px;
  margin-bottom: 4px;
}

.heat-day {
  flex: 0 0 56px;
  font-size: 0.7rem;
  opacity: 0.65;
  text-align: end;
}

.heat-cells {
  display: grid;
  grid-template-columns: repeat(24, 1fr);
  gap: 3px;
  flex: 1 1 auto;
}

.heat-cell {
  height: 26px;
  border-radius: min(var(--app-radius), 6px);
  display: block;
}

/* An hour with no sample is not an hour that measured zero — the two must not
   look alike, or the grid invents history it never had. */
.heat-cell.empty {
  background: rgba(var(--v-border-color), 0.08);
}

/* The ramp, in the theme's colours.
 *
 * Five fixed greens stood here — #0e2a16 through #66bb6a — tied to nothing:
 * not the theme, not the accent, not the status palette. Two consequences, and
 * the second is the one that made this worth doing. On the light theme the two
 * quiet bands are near-black squares on a white card. And `success` is one of
 * the three colours the colour-blind palette rewrites, so a person who had
 * chosen Okabe-Ito got it everywhere in the app except on the one card that is
 * nothing but a field of colour.
 *
 * Intensity through opacity rather than through five hand-picked shades, and
 * that is what makes it work in both themes: the cell is the theme's `success`
 * laid over the card, so the ramp runs from the card's own surface up to the
 * full colour whatever that surface happens to be. Five hues cannot do this —
 * they are picked against one background.
 *
 * `rgb(var(--v-theme-success))` is Vuetify's own runtime channel: it publishes
 * every theme colour as an "R, G, B" triple on `:root` and rewrites them when
 * the theme changes, so this follows the palette live, with no build step.
 *
 * Opacity and not `color-mix`, which would say the same thing more directly.
 * This ships inside whichever WebView the machine has — WKWebView, WebView2,
 * WebKitGTK — and none of those is a version this repository pins or can test
 * against, which is the same reason `ci.yml` refuses to make claims about the
 * runtime engine. `opacity` needs no such claim. */
.heat-cell.l0 {
  background: rgb(var(--v-theme-success));
  opacity: 0.16;
}
.heat-cell.l1 {
  background: rgb(var(--v-theme-success));
  opacity: 0.35;
}
.heat-cell.l2 {
  background: rgb(var(--v-theme-success));
  opacity: 0.55;
}
.heat-cell.l3 {
  background: rgb(var(--v-theme-success));
  opacity: 0.78;
}
.heat-cell.l4 {
  background: rgb(var(--v-theme-success));
  opacity: 1;
}

.heat-legend {
  display: flex;
  align-items: center;
  gap: 4px;
  margin-top: 10px;
}

.heat-legend .heat-cell {
  width: 14px;
  height: 14px;
}
</style>
