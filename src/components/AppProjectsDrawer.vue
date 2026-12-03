<script setup>
import { computed, ref } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useAppStore } from '@/stores/app';
import { useInventoryStore } from '@/stores/inventory';
import { useOperationsStore } from '@/stores/operations';
import { useProjectActions } from '@/composables/useProjectActions';
import { useProjectVerbs } from '@/composables/useProjectVerbs';
import { useOpener } from '@/composables/useOpener';
import { useShellError } from '@/composables/useShellError';
import { runtimeLook } from '@/lib/manifest';

/**
 * The projects rail: every project in the workspace, searchable when expanded,
 * with each row's own lifecycle menu.
 *
 * A refusal from a row lands in the shell's error line, which is the same one
 * the app bar's stack actions write to.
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
const ops = useOperationsStore();
const verbs = useProjectVerbs();
const { openInBrowser } = useOpener();
const { act: projectAction, openTerminal } = useProjectActions(useShellError());

const projectSearch = ref('');

const filteredProjects = computed(() => {
  const needle = projectSearch.value?.trim().toLowerCase() ?? '';
  if (!needle) return inventory.projects;
  return inventory.projects.filter(
    (p) => p.name.toLowerCase().includes(needle) || (p.domain || '').toLowerCase().includes(needle)
  );
});
</script>

<template>
  <v-navigation-drawer
    location="start"
    permanent
    :rail="rail"
    rail-width="66"
    width="330"
    class="elevation-6 border-0"
    :aria-label="t('projects.title')"
    @click="emit('toggle')"
  >
    <div v-if="!rail" class="px-3 pt-3 pb-2" @click.stop>
      <div class="d-flex align-center mb-3">
        <v-icon size="20" class="mr-2">mdi-folder-multiple</v-icon>
        <span class="text-subtitle-2 font-weight-bold">{{ t('projects.title') }}</span>
        <v-spacer />
        <v-chip size="x-small" variant="tonal" color="success" label>
          {{ inventory.runningProjects.length }} / {{ inventory.projects.length }}
        </v-chip>
      </div>
      <v-text-field
        v-model="projectSearch"
        flat
        variant="plain"
        rounded="0"
        hide-details
        single-line
        clearable
        :placeholder="t('projects.searchPlaceholder')"
        prepend-inner-icon="mdi-magnify"
      />
    </div>

    <div v-else class="d-flex justify-center pt-3 pb-2">
      <v-icon>mdi-folder-multiple</v-icon>
    </div>

    <v-divider />

    <v-list nav class="projects-scroll">
      <div
        v-if="inventory.loadingProjects && !inventory.projects.length"
        class="text-center text-medium-emphasis"
        :class="rail ? 'py-6' : 'pa-6'"
      >
        <v-progress-circular indeterminate size="22" />
      </div>

      <!-- Rail mode gets the icon and nothing else.
           Vuetify hides a `v-list-item-title` when the drawer is a rail, and
           this is plain markup inside the list rather than a list item — so
           the sentence stayed, wrapped to three lines inside 66px minus 48px
           of padding, and read as a rendering fault. The tooltip carries the
           words instead; they are one hover or one expand away. -->
      <div
        v-else-if="!filteredProjects.length"
        class="text-center text-medium-emphasis"
        :class="rail ? 'py-6' : 'pa-6'"
      >
        <v-icon size="30" :class="rail ? '' : 'mb-1'">mdi-folder-off-outline</v-icon>
        <div v-if="!rail" class="text-caption">{{ t('projects.empty') }}</div>
        <v-tooltip v-else activator="parent" location="right">
          {{ t('projects.empty') }}
        </v-tooltip>
      </div>

      <!-- No `rounded="0"` here. That marks a surface running to an edge,
           where a radius cuts a notch and shows the background through it —
           but `v-list nav` insets its items by 8px on both sides, so these
           rows reach no edge and follow the corner setting like everything
           else. -->
      <v-list-item
        v-for="project in filteredProjects"
        :key="project.name"
        :active="route.path === `/projects/${project.name}`"
        @click.stop="router.push(`/projects/${project.name}`)"
      >
        <template #prepend>
          <!-- The runtime it actually is. This was
               `runtime === 'node' ? node : php`, written when there were two
               runtimes, so every Go, Python, Ruby, Rust, Bun and Deno project
               in the rail wore a PHP elephant — the same wrong answer the
               projects table gave, arrived at independently. Both read one
               list now. -->
          <v-icon
            size="32"
            :color="project.running ? 'success' : ''"
            :class="{ 'project-icon--stopped': !project.running }"
            >{{ runtimeLook(project.runtime).icon }}</v-icon
          >
        </template>

        <v-list-item-title class="text-body-2 font-weight-medium">
          {{ project.domain || project.name }}
        </v-list-item-title>

        <!-- Collapsed, the row is one glyph and the domain is hidden with the
             title — so the rail became a column of identical marks with no
             way to tell one project from the next. The runtime is in here
             too, because that is the other thing the glyph was trying to say
             and the one it says least clearly. -->
        <v-tooltip v-if="rail" activator="parent" location="end">
          {{ project.domain || project.name }}
          <span class="text-medium-emphasis"> · {{ runtimeLook(project.runtime).label }} </span>
        </v-tooltip>

        <template #append>
          <!-- A broken manifest is visible right here rather than only in
               the list view; the render drops such projects silently. -->
          <v-icon v-if="!project.manifestValid" size="16" color="error" class="mr-1">
            mdi-file-alert-outline
          </v-icon>

          <v-menu>
            <template #activator="{ props }">
              <v-btn
                icon="mdi-dots-vertical"
                variant="text"
                size="small"
                :aria-label="t('a11y.moreActions')"
                v-bind="props"
                @click.stop
              />
            </template>
            <v-list min-width="240">
              <v-list-item
                prepend-icon="mdi-open-in-app"
                :title="t('projects.openDetail')"
                @click.stop="router.push(`/projects/${project.name}`)"
              />
              <v-divider class="my-1" />
              <v-list-item
                v-if="!project.built"
                prepend-icon="mdi-hammer-wrench"
                :title="t('actions.build')"
                base-color="info"
                :disabled="ops.isBusy(project.name) || !app.engineUp"
                @click.stop="projectAction(project.name, verbs.build)"
              />
              <v-list-item
                v-else-if="project.running"
                prepend-icon="mdi-stop"
                :title="t('actions.stop')"
                base-color="error"
                :disabled="ops.isBusy(project.name)"
                @click.stop="projectAction(project.name, verbs.stop)"
              />
              <v-list-item
                v-else
                prepend-icon="mdi-play"
                :title="t('actions.start')"
                base-color="success"
                :disabled="ops.isBusy(project.name)"
                @click.stop="projectAction(project.name, verbs.start)"
              />
              <v-list-item
                v-if="project.running"
                prepend-icon="mdi-restart"
                :title="t('actions.restart')"
                base-color="warning"
                :disabled="ops.isBusy(project.name)"
                @click.stop="projectAction(project.name, verbs.restart)"
              />
              <v-list-item
                v-if="project.running"
                prepend-icon="mdi-console"
                :title="t('detail.externalTerminal')"
                @click.stop="openTerminal(project)"
              />
              <!-- Only offered when the domain resolves: opening a browser at
                   a host with no /etc/hosts entry just shows an error page. -->
              <v-list-item
                v-if="project.domain && project.running && project.domainConfigured"
                prepend-icon="mdi-open-in-new"
                :title="t('projects.openSite')"
                base-color="primary"
                @click.stop="openInBrowser(`https://${project.domain}`)"
              />
            </v-list>
          </v-menu>
        </template>
      </v-list-item>
    </v-list>

    <template #append>
      <v-divider />
      <v-list nav>
        <!-- These two were given `undefined` titles at rail width rather
             than left to Vuetify's hiding, so collapsed they carried no text
             at all — not even for a screen reader. The tooltip is the name
             back, and `aria-label` is the half a tooltip cannot do. -->
        <v-list-item
          rounded="lg"
          prepend-icon="mdi-plus"
          :title="rail ? undefined : t('newProject.title')"
          :aria-label="rail ? t('newProject.title') : undefined"
          :disabled="!app.hasWorkspace"
          @click.stop="app.newProjectOpen = true"
        >
          <v-tooltip v-if="rail" activator="parent" location="end">
            {{ t('newProject.title') }}
          </v-tooltip>
        </v-list-item>
        <v-list-item
          rounded="lg"
          :prepend-icon="rail ? 'mdi-chevron-right' : 'mdi-chevron-left'"
          :title="rail ? undefined : t('nav.collapse')"
          :aria-label="rail ? t('nav.expand') : undefined"
          @click.stop="emit('toggle')"
        >
          <v-tooltip v-if="rail" activator="parent" location="end">
            {{ t('nav.expand') }}
          </v-tooltip>
        </v-list-item>
      </v-list>
    </template>
  </v-navigation-drawer>
</template>

<style scoped>
.projects-scroll {
  flex: 1 1 auto;
  overflow-y: auto;
}

/* A stopped project stays legible but recedes, so running ones read first. */
.project-icon--stopped {
  opacity: 0.45;
}

/* A railed drawer shows only the icon, but the list item's grid keeps all
   three columns — and `content` is `1fr`, so the invisible title still claims
   the width and pins the icon to the left edge. Collapse the grid to the one
   visible column and center it. The append slot (row menus, spinners) is
   hidden outright: clipped halves of buttons are not chrome, they are noise.
   Overlay menus are teleported to the body and unaffected. */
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
