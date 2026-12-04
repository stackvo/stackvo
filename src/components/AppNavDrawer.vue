<script setup>
import { computed } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useAppStore } from '@/stores/app';
import { useInventoryStore } from '@/stores/inventory';

/**
 * The primary navigation, and the engine's state on its floor.
 *
 * Whether it is a rail is the shell's to say: it and the projects drawer are
 * mutually exclusive, so the one value that decides both lives above them.
 */
defineProps({
  rail: { type: Boolean, default: true },
});
const emit = defineEmits(['toggle']);

const { t } = useI18n();
const route = useRoute();
const router = useRouter();
const app = useAppStore();
const inventory = useInventoryStore();

const NAV = [
  { key: 'dashboard', to: '/', icon: 'mdi-view-dashboard-outline', label: 'nav.dashboard' },
  { key: 'projects', to: '/projects', icon: 'mdi-folder-multiple-outline', label: 'nav.projects' },
  { key: 'market', to: '/market', icon: 'mdi-storefront-outline', label: 'nav.market' },
  {
    key: 'logs',
    to: '/logs',
    icon: 'mdi-text-box-multiple-outline',
    label: 'nav.logs',
  },
  { key: 'dumps', to: '/dumps', icon: 'mdi-bug-outline', label: 'nav.dumps' },
  { key: 'mail', to: '/mail', icon: 'mdi-email-outline', label: 'nav.mail' },
  { key: 'settings', to: '/settings', icon: 'mdi-cog-outline', label: 'nav.settings' },
];

const containerCount = computed(
  () => inventory.runningProjects.length + inventory.runningServices.length
);
</script>

<template>
  <!-- Named, because there are three `<nav>` elements in this window and a
       landmark list of "navigation, navigation, navigation" is a list nobody
       can use. axe rates it moderate (`landmark-unique`) and it was on every
       page. -->
  <!-- `start`, not `left`: the position is the reading side, and in a
       mirrored window that is the right-hand edge. `left` is where this sat
       and it pinned the navigation to the wrong side of an RTL layout while
       everything inside it mirrored. -->
  <v-navigation-drawer
    location="start"
    permanent
    :rail="rail"
    rail-width="64"
    width="180"
    class="nav-drawer border-0 elevation-6"
    :aria-label="t('a11y.primaryNav')"
    @click="emit('toggle')"
  >
    <!-- The name, while the drawer is a rail.
         Vuetify hides a list item's title at rail width, so collapsed these
         were seven unlabelled glyphs and the only way to learn one was to
         press it and see where you landed. Expanded the title is on the row,
         so the tooltip would be the same word twice. -->
    <v-list nav class="nav-list mt-2">
      <v-list-item
        v-for="item in NAV"
        :key="item.key"
        rounded="lg"
        color="primary"
        :prepend-icon="item.icon"
        :title="t(item.label)"
        :active="route.path === item.to"
        @click.stop="router.push(item.to)"
      >
        <v-tooltip v-if="rail" activator="parent" location="end">
          {{ t(item.label) }}
        </v-tooltip>
      </v-list-item>
    </v-list>

    <!-- Everything below the destinations lives in the drawer's append slot,
         so it sits on the floor of the drawer rather than trailing whatever
         the list above happens to end at. The append region is also outside
         the scroll area, which is what these are: fixed chrome, not content.

         This is what the `<v-spacer />` that used to be here was reaching for
         and never achieved — `.nav-drawer` has no rule making the content a
         flex column, so there was nothing for it to grow in. -->
    <template #append>
      <!-- The engine row is the one the web UI could not show honestly: a
           container-hosted dashboard needs Docker up to render at all. -->
      <template v-if="!rail">
        <div class="status-panel mx-3 mb-2">
          <div class="status-row">
            <span class="status-dot" :class="app.engineUp ? 'is-up' : 'is-down'" />
            <span class="status-key">{{ t('system.docker') }}</span>
            <span class="status-val" :class="app.engineUp ? 'text-success' : 'text-error'">
              {{ app.engineUp ? t('system.running') : t('system.stopped') }}
            </span>
          </div>
          <div class="status-divider" />
          <div class="status-row">
            <v-icon size="15" class="status-ic">mdi-cube-outline</v-icon>
            <span class="status-key">{{ t('system.containers') }}</span>
            <span class="status-val">{{ containerCount }}</span>
          </div>
        </div>
      </template>

      <div v-else class="rail-status">
        <v-tooltip
          :text="`${t('system.docker')} · ${app.engineUp ? t('system.running') : t('system.stopped')}`"
          location="end"
        >
          <template #activator="{ props }">
            <div v-bind="props" class="rail-stat">
              <v-icon size="20" :color="app.engineUp ? 'success' : 'error'">mdi-docker</v-icon>
              <span class="rail-stat-dot" :class="app.engineUp ? 'is-up' : 'is-down'" />
            </div>
          </template>
        </v-tooltip>

        <v-tooltip :text="`${t('system.containers')}: ${containerCount}`" location="end">
          <template #activator="{ props }">
            <div v-bind="props" class="rail-stat">
              <v-badge :content="containerCount" color="info" offset-x="-2" offset-y="-2">
                <v-icon size="20" class="text-medium-emphasis">mdi-cube-outline</v-icon>
              </v-badge>
            </div>
          </template>
        </v-tooltip>
      </div>

      <v-divider />
      <v-list nav>
        <v-list-item
          rounded="lg"
          :prepend-icon="rail ? 'mdi-chevron-right' : 'mdi-chevron-left'"
          :title="rail ? t('nav.expand') : t('nav.collapse')"
          @click.stop="emit('toggle')"
        >
          <!-- The one whose label matters most while it is hidden: a chevron
               on the floor of a collapsed rail is the control that undoes the
               collapse, and nothing said so. -->
          <v-tooltip v-if="rail" activator="parent" location="end">
            {{ t('nav.expand') }}
          </v-tooltip>
        </v-list-item>
      </v-list>
    </template>
  </v-navigation-drawer>
</template>

<style scoped>
.nav-list {
  padding-top: 2px;
}

.status-panel {
  border: 1px solid rgba(var(--v-border-color), var(--v-border-opacity));
  border-radius: var(--app-radius);
  padding: 8px 10px;
}

.status-row {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 0.75rem;
}

.status-key {
  opacity: 0.7;
}

.status-val {
  margin-inline-start: auto;
  font-weight: 600;
}

.status-divider {
  height: 1px;
  margin: 6px 0;
  background: rgba(var(--v-border-color), var(--v-border-opacity));
}

.status-dot,
.rail-stat-dot {
  width: 8px;
  height: 8px;
  border-radius: 50%;
  display: inline-block;
}

.status-dot.is-up,
.rail-stat-dot.is-up {
  background: rgb(var(--v-theme-success));
}

.status-dot.is-down,
.rail-stat-dot.is-down {
  background: rgb(var(--v-theme-error));
}

.status-ic {
  opacity: 0.6;
}

.rail-status {
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 14px;
  padding: 10px 0;
}

.rail-stat {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
}

.rail-stat-dot {
  position: absolute;
  right: -2px;
  bottom: -2px;
}

/* A railed drawer shows only the icon, but the list item's grid keeps all
   three columns — and `content` is `1fr`, so the invisible title still claims
   the width and pins the icon to the left edge. Collapse the grid to the one
   visible column and center it. The append slot is hidden outright: clipped
   halves of buttons are not chrome, they are noise. The projects drawer
   carries the same rule for the same reason. */
.v-navigation-drawer--rail :deep(.v-list-item) {
  grid-template-columns: min-content;
  justify-content: center;
}

.v-navigation-drawer--rail :deep(.v-list-item .v-list-item__spacer),
.v-navigation-drawer--rail :deep(.v-list-item .v-list-item__content),
.v-navigation-drawer--rail :deep(.v-list-item .v-list-item__append) {
  display: none;
}
</style>
