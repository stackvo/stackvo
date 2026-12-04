<script setup>
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { useAppStore } from '@/stores/app';
import { useOperationsStore } from '@/stores/operations';
import { useOpener } from '@/composables/useOpener';
import { quickCommandAbout } from '@/lib/catalogue-text';

/**
 * The project page's header bar: the name, its state, and every act on the
 * project — open it, run one of its commands, focus the stack on it, and its
 * lifecycle verbs.
 *
 * Markup only. Each act is an event, so the page that owns the error line and
 * the re-read after it decides what an act does; the one exception is opening
 * the site, which has nothing to report and nothing to re-read.
 */
const props = defineProps({
  project: { type: Object, required: true },
  /** The route's name, which the busy flag is keyed by. */
  name: { type: String, required: true },
  loading: { type: Boolean, default: false },
  quickCommands: { type: Array, default: () => [] },
  /** The id of the quick command running, or ''. */
  quickCommandBusy: { type: String, default: '' },
});

const emit = defineEmits([
  'terminal',
  'run-command',
  'editor',
  'folder',
  'focus',
  'act',
  'refresh',
]);

const { t } = useI18n();
const app = useAppStore();
const ops = useOperationsStore();
const { openInBrowser } = useOpener();

const running = computed(() => !!props.project.running);

/** Both URLs are shown; Traefik serves the project on HTTPS and redirects HTTP. */
const httpsUrl = computed(() => (props.project.domain ? `https://${props.project.domain}` : null));
</script>

<template>
  <v-toolbar class="detail-toolbar">
    <v-toolbar-title class="text-h6 font-weight-bold">{{ project.name }}</v-toolbar-title>

    <v-chip
      size="large"
      variant="tonal"
      :color="running ? 'success' : 'grey'"
      :prepend-icon="running ? 'mdi-check-circle' : 'mdi-stop-circle'"
      class="mr-2"
    >
      {{ running ? t('projects.running') : t('projects.stopped') }}
    </v-chip>

    <!-- Only when the domain resolves; otherwise the browser shows an error
         page and the user has no idea why. -->
    <v-btn
      v-if="httpsUrl && running && project.domainConfigured"
      icon
      variant="tonal"
      size="small"
      elevation="0"
      color="primary"
      class="mr-2"
      :aria-label="t('projectsView.colOpen')"
      @click="openInBrowser(httpsUrl)"
    >
      <v-icon>mdi-open-in-new</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('projectsView.colOpen') }}</v-tooltip>
    </v-btn>
    <v-btn
      v-if="running"
      icon
      variant="tonal"
      size="small"
      elevation="0"
      color="info"
      class="mr-2"
      :aria-label="t('detail.externalTerminal')"
      @click="emit('terminal')"
    >
      <v-icon>mdi-application-export</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('detail.externalTerminal') }}</v-tooltip>
    </v-btn>
    <!-- The commands the project's own files imply — artisan, composer,
         npm — in the bar rather than in a pane you had to navigate to. They
         are things you run while looking at the project, not things you go
         somewhere to read about. -->
    <v-menu location="bottom end">
      <template #activator="{ props: menu }">
        <v-btn
          v-bind="menu"
          icon
          variant="tonal"
          size="small"
          elevation="0"
          class="mr-2"
          :loading="!!quickCommandBusy"
          :aria-label="t('quickCmd.title')"
        >
          <v-icon>mdi-console-line</v-icon>
          <v-tooltip activator="parent" location="bottom">{{ t('quickCmd.title') }}</v-tooltip>
        </v-btn>
      </template>

      <v-list density="compact" class="cmd-menu">
        <v-list-subheader>{{ t('quickCmd.title') }}</v-list-subheader>
        <div class="px-4 pb-2 text-caption text-medium-emphasis">
          {{ t('quickCmd.explain') }}
        </div>

        <!-- They exec into the container, so there has to be one. Said here
             rather than left to a disabled item with no reason on it. -->
        <v-list-item v-if="!running" :subtitle="t('quickCmd.needsRunning')" />

        <!-- The button stays even with nothing to offer: hiding it would
             leave someone expecting artisan with no button and no reason. -->
        <v-list-item v-else-if="!quickCommands.length" :subtitle="t('quickCmd.none')" />

        <!-- A rule where the source file changes: artisan, then composer,
             then npm. The catalog already returns them in that order, so the
             break is where one tool's commands end rather than a grouping
             invented here. -->
        <template v-for="(command, i) in quickCommands" :key="command.id">
          <v-divider v-if="i && command.because !== quickCommands[i - 1].because" class="my-1" />

          <!-- The project's own rows need the project up; a package's row
               needs its own instance up, which this page does not know about
               — so it is not disabled here and the backend refuses by name
               instead. Disabling it on the project's state would grey out a
               working button for a reason that is not true. -->
          <v-list-item
            :disabled="(!running && !command.instance) || !!quickCommandBusy"
            @click="emit('run-command', command)"
          >
            <template #prepend>
              <v-icon
                size="small"
                :icon="command.interactive ? 'mdi-console' : 'mdi-play'"
                class="mr-2"
              />
            </template>
            <v-list-item-title class="mono">{{ command.display }}</v-list-item-title>
            <!-- A package's sentence is the package author's, in the language
                 they wrote it — `lang=""` for the same reason a package
                 description carries one. Everything else here is this
                 application's own text and is translated. -->
            <v-list-item-subtitle :lang="command.foreignAbout ? '' : undefined">
              {{ quickCommandAbout(command) }}
            </v-list-item-subtitle>
            <v-list-item-subtitle class="text-disabled">
              {{ t('quickCmd.because', { file: command.because }) }}
            </v-list-item-subtitle>
            <template #append>
              <!-- Where the row came from, said rather than implied.
                 A command out of the repository somebody cloned is a
                 different kind of thing from one this application shipped,
                 and the person deciding whether to press it is entitled to
                 know which they are looking at. -->
              <v-chip
                v-if="command.declared"
                size="x-small"
                variant="tonal"
                color="info"
                class="mr-2"
              >
                {{ t('quickCmd.declared') }}
              </v-chip>
              <!-- Where it runs, and it is not this project. A package's
                   command runs inside that service instance's own container,
                   so "this does not touch your project" is exactly the kind
                   of thing somebody about to press it should be told. -->
              <v-chip
                v-if="command.instance"
                size="x-small"
                variant="tonal"
                color="secondary"
                class="mr-2"
              >
                {{ t('quickCmd.inInstance', { instance: command.instance }) }}
              </v-chip>
              <!-- Said on the row, not discovered by pressing it: one of these
                 opens a terminal window and the other prints into the
                 console below, and they look identical otherwise. -->
              <v-chip v-if="command.interactive" size="x-small" variant="tonal">
                {{ t('quickCmd.opensTerminal') }}
              </v-chip>
              <v-progress-circular
                v-else-if="quickCommandBusy === command.id"
                size="14"
                width="2"
                indeterminate
              />
            </template>
          </v-list-item>
        </template>
      </v-list>
    </v-menu>

    <v-btn
      icon
      variant="tonal"
      size="small"
      elevation="0"
      class="mr-2"
      :aria-label="t('detail.openInEditor')"
      @click="emit('editor')"
    >
      <v-icon>mdi-code-tags</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('detail.openInEditor') }}</v-tooltip>
    </v-btn>

    <!-- The folder icon now means the folder. It read as "open in editor"
         before, which is a different application and a different intention:
         one is where you write the code, the other is where you look at what
         is on disk beside it. -->
    <v-btn
      icon
      variant="tonal"
      size="small"
      elevation="0"
      class="mr-2"
      :aria-label="t('detail.openFolder')"
      @click="emit('folder')"
    >
      <v-icon>mdi-folder-open</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('detail.openFolder') }}</v-tooltip>
    </v-btn>
    <!-- The most-wanted verb on a laptop, and the one no competitor in this
         category can offer: `services` in stackvo.json declares what this
         project needs, so "stop the rest" is arithmetic rather than a guess.
         Beside stop rather than in the quick-commands menu — that menu runs
         things inside this container, and this one acts on the stack. -->
    <v-btn
      icon
      variant="tonal"
      size="small"
      elevation="0"
      class="mr-2"
      :aria-label="t('focus.action')"
      :disabled="!app.engineUp"
      @click="emit('focus')"
    >
      <v-icon>mdi-target</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('focus.action') }}</v-tooltip>
    </v-btn>
    <v-btn
      v-if="running"
      icon
      variant="tonal"
      size="small"
      elevation="0"
      class="mr-2"
      :aria-label="t('actions.stop')"
      :loading="ops.isBusy(name)"
      @click="emit('act', 'stop')"
    >
      <v-icon>mdi-stop</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('actions.stop') }}</v-tooltip>
    </v-btn>
    <v-btn
      v-else-if="project.built"
      icon
      variant="tonal"
      size="small"
      elevation="0"
      color="success"
      class="mr-2"
      :aria-label="t('actions.start')"
      :disabled="!app.engineUp"
      :loading="ops.isBusy(name)"
      @click="emit('act', 'start')"
    >
      <v-icon>mdi-play</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('actions.start') }}</v-tooltip>
    </v-btn>
    <!-- Always here, not only while the project is unbuilt.
         It was the `v-else` of stop/start, so it vanished the moment there
         was an image — and that is the moment it starts mattering, because
         the Dockerfile is what changes when the PHP version, an extension or
         a tool does. The only way to rebuild was to stop the project first,
         which is a step nothing on screen asked for.

         One command, three acts: regenerate, build the image, recreate the
         container. Restart shares none of them, and the badge on the Projects
         table used to do only the first. -->
    <!-- `icon` as a flag with the glyph as a child, not `icon="mdi-…"`.
         The prop form is only read when the default slot is empty, and this
         button has to carry a tooltip in that slot — so the prop form drew a
         button with nothing in it. Every other control in this bar is written
         this way for the same reason. -->
    <v-btn
      icon
      variant="tonal"
      size="small"
      elevation="0"
      color="info"
      class="mr-2"
      :aria-label="project.built ? t('actions.rebuild') : t('actions.build')"
      :disabled="!app.engineUp || !project.manifestValid"
      :loading="ops.isBusy(name)"
      @click="emit('act', 'build')"
    >
      <v-icon>mdi-hammer-wrench</v-icon>
      <v-tooltip activator="parent" location="bottom">
        {{ project.built ? t('detail.rebuildHint') : t('actions.build') }}
      </v-tooltip>
    </v-btn>
    <v-btn
      v-if="running"
      icon
      variant="tonal"
      size="small"
      elevation="0"
      color="warning"
      class="mr-2"
      :aria-label="t('actions.restart')"
      :loading="ops.isBusy(name)"
      @click="emit('act', 'restart')"
    >
      <v-icon>mdi-restart</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('actions.restart') }}</v-tooltip>
    </v-btn>
    <!-- The one button in this bar that had no tooltip, and the one where a
         misread glyph costs the most. `icon` moves to the flag form with the
         glyph in the slot: the prop form is read only while the default slot
         is empty, and a tooltip is slot content. -->
    <v-btn
      icon
      variant="tonal"
      size="small"
      elevation="0"
      color="error"
      :aria-label="t('projectsView.colDelete')"
      @click="emit('act', 'remove')"
    >
      <v-icon>mdi-delete</v-icon>
      <v-tooltip activator="parent" location="bottom">
        {{ t('projectsView.colDelete') }}
      </v-tooltip>
    </v-btn>

    <v-divider vertical class="mx-3 my-3" />

    <v-btn
      icon
      variant="tonal"
      size="small"
      elevation="0"
      class="mr-3"
      :aria-label="t('app.refresh')"
      :loading="loading"
      @click="emit('refresh')"
    >
      <v-icon>mdi-refresh</v-icon>
      <v-tooltip activator="parent" location="bottom">{{ t('app.refresh') }}</v-tooltip>
    </v-btn>
  </v-toolbar>
</template>

<style scoped>
/* A menu, not a page. Its width was whatever the longest description came to,
   which put a 1000px panel over the window; the text wraps inside a fixed
   width instead. */
.cmd-menu {
  width: 340px;
}

.cmd-menu :deep(.v-list-item-subtitle) {
  white-space: normal;
  line-height: 1.35;
}

.detail-toolbar {
  flex: 0 0 auto;
}
</style>
