<script setup>
import { computed, onMounted, onUnmounted, ref, watch } from 'vue';
import { useRoute, useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useAppStore } from '@/stores/app';
import { usePrefsStore } from '@/stores/prefs';
import { useMetricsStore } from '@/stores/metrics';
import { useInventoryStore } from '@/stores/inventory';
import { useOperationsStore } from '@/stores/operations';
import { useAppearanceStore } from '@/stores/appearance';
import { usePolling } from '@/composables/usePolling';
import { provideShellError } from '@/composables/useShellError';
import { useShellGates } from '@/composables/useShellGates';
import { useShellShortcuts } from '@/composables/useShellShortcuts';
import { useTraySubscriptions } from '@/composables/useTraySubscriptions';
import { useCrashNotice } from '@/composables/useCrashNotice';
import { useUpdater } from '@/composables/useUpdater';
import { lazyComponent } from '@/lib/lazy';
import { toasts } from '@/lib/toast';
import OperationConsole from '@/components/OperationConsole.vue';
import ErrorAlert from '@/components/ErrorAlert.vue';
import AppBar from '@/components/AppBar.vue';
import AppNavDrawer from '@/components/AppNavDrawer.vue';
import AppProjectsDrawer from '@/components/AppProjectsDrawer.vue';
import AppGates from '@/components/AppGates.vue';
import CloseDialog from '@/components/CloseDialog.vue';
import HelpSheet from '@/components/HelpSheet.vue';

/**
 * Off the first paint: neither is on screen until somebody asks for it, and
 * each is mounted the first time it is opened and kept after, so closing one
 * still animates.
 */
const NewProjectDrawer = lazyComponent(() => import('@/components/NewProjectDrawer.vue'));
const CommandPalette = lazyComponent(() => import('@/components/CommandPalette.vue'));

const app = useAppStore();
const prefsStore = usePrefsStore();
const metrics = useMetricsStore();
const inventory = useInventoryStore();
const ops = useOperationsStore();
const appearance = useAppearanceStore();
const route = useRoute();
const router = useRouter();
const { t } = useI18n();

/**
 * Is this the About window rather than the main one?
 *
 * Read from the route, not from the window label: the label needs an async
 * Tauri call, and the shell would flash on screen for the frame before it
 * resolved. The route is known before the first render.
 */
const isAboutWindow = computed(() => route.name === 'About');

/** Which full-window screen is up, if any — see the composable for the order. */
const gates = useShellGates();
const { gated, needsCatalogue, needsMigration, needsBootstrap, needsTour, chromeHidden } = gates;

/**
 * Which of the two left drawers is expanded, if either.
 *
 * One value rather than a boolean per drawer: the two are mutually exclusive,
 * and with two flags "both expanded" is a representable state that four
 * separate click handlers would each have to remember to prevent. Here it
 * cannot be expressed at all. Both start collapsed — the window opens on the
 * content, not on two sidebars.
 */
const expandedDrawer = ref(null);

/** Expand this drawer, collapsing the other; clicking the open one closes it. */
function toggleDrawer(which) {
  expandedDrawer.value = expandedDrawer.value === which ? null : which;
}

/** The one error line the bar and the projects rail both report into. */
const stackError = provideShellError();

const crash = useCrashNotice();
const { crashes } = crash;

/**
 * A newer release, found once at launch and said once. The line leads to
 * Settings, where the check runs again and Install is — see `useUpdater`.
 */
const updater = useUpdater();
const { found: updateFound } = updater;

function openUpdates() {
  updater.dismiss();
  router.push({ name: 'Settings' }).catch(() => {});
}

const showCloseDialog = ref(false);

/**
 * The command palette and its shortcut. Never while a gate is up, for the
 * reason the bar and both rails are hidden: every command acts on the thing
 * that is missing.
 */
const { paletteOpen, paletteKeys } = useShellShortcuts({
  blocked: () => chromeHidden.value || isAboutWindow.value,
});

/** Mounted on first open and kept, so the second open is instant. */
const paletteMounted = ref(false);
const newProjectMounted = ref(false);
watch(paletteOpen, (open) => open && (paletteMounted.value = true), { immediate: true });
watch(
  () => app.newProjectOpen,
  (open) => open && (newProjectMounted.value = true),
  { immediate: true }
);

const tray = useTraySubscriptions({
  onCloseRequested: () => {
    showCloseDialog.value = true;
  },
});

function onFocus() {
  appearance.refreshSystemAccent();
}

/**
 * Everything installed after the boot awaits, and whether this shell still
 * exists to own it.
 *
 * `onMounted` is async, so every line after its first `await` runs at a moment
 * when the component may already be gone — a window closed during a slow boot,
 * or a test that unmounts while `boot()` is in flight. `onUnmounted` has run by
 * then and stopped things that had not started yet, so a poll installed
 * afterwards outlives the component that installed it and nothing can ever
 * clear it.
 *
 * That is not hypothetical: it is why `metrics.start()`'s two-second timer went
 * on firing after the test environment had been torn down, reading
 * `document.visibilityState` on a `document` that no longer existed. It failed
 * roughly one run in two — a timer that leaks is a race, and a race in CI is a
 * red build nobody can reproduce.
 */
let disposed = false;

const enginePoll = usePolling(() => app.refreshEngine(), 5000, { pauseHidden: true });

onMounted(async () => {
  // Before anything else that paints: the saved theme, colours and type size
  // are what the first frame should already be wearing.
  await appearance.load();

  await app.boot();
  await ops.bind();
  if (disposed) return;

  // After the boot rather than before it: a crash notice competing with the
  // preflight gate would be two things asking for attention at once, and the
  // gate is the one that stops the app being usable.
  await crash.load();
  // The one flag the shell needs from preferences is whether the introduction
  // has been shown. Read once, through the store every other reader shares.
  await prefsStore.load();
  // Not awaited: a network round trip has no business holding the shell.
  updater.notice();

  metrics.start();
  if (app.hasWorkspace) inventory.loadAll();

  await tray.subscribe();

  if (disposed) return;

  enginePoll.start();

  // The desktop accent can change while the app is open; the moment the window
  // comes back to the front is when a mismatch would be noticed.
  window.addEventListener('focus', onFocus);
});

onUnmounted(() => {
  // First, so anything still in flight above installs nothing further.
  disposed = true;

  window.removeEventListener('focus', onFocus);
  metrics.stop();
  ops.unbind();
});
</script>

<template>
  <!-- The about window loads the same document as the main one. Rendering the
       shell around it would put a navigation rail and a stack toolbar in a box
       whose whole job is to show a version number. -->
  <v-app v-if="isAboutWindow">
    <v-main>
      <router-view />
    </v-main>
  </v-app>

  <v-app v-else>
    <AppBar v-if="!chromeHidden" :palette-keys="paletteKeys" @palette="paletteOpen = true" />

    <AppNavDrawer
      v-if="!chromeHidden"
      :rail="expandedDrawer !== 'nav'"
      @toggle="toggleDrawer('nav')"
    />

    <AppProjectsDrawer
      v-if="!chromeHidden"
      :rail="expandedDrawer !== 'projects'"
      @toggle="toggleDrawer('projects')"
    />

    <!-- Content ----------------------------------------------------------- -->
    <v-main>
      <AppGates
        :gated="gated"
        :needs-catalogue="needsCatalogue"
        :needs-migration="needsMigration"
        :needs-bootstrap="needsBootstrap"
        :needs-tour="needsTour"
        @finish="gates.finish"
      >
        <router-view />
      </AppGates>
    </v-main>

    <!-- The app crashed last time and nothing used to say so.
         A report was written, it travels in a diagnostic bundle if somebody
         builds one, and they never learned there was anything to attach. This
         is that line, and it stays on their machine: PRIVACY.md promises no
         telemetry and no crash reporting service, and this keeps it. -->
    <v-snackbar
      :model-value="crashes.length > 0"
      color="transparent"
      location="bottom"
      timeout="-1"
    >
      <v-alert
        type="warning"
        variant="tonal"
        density="compact"
        closable
        @click:close="crash.dismiss"
      >
        <div class="text-body-2">{{ t('crash.notice', { count: crashes.length }) }}</div>
        <template #append>
          <v-btn size="small" variant="tonal" @click="crash.open">
            {{ t('crash.open') }}
          </v-btn>
        </template>
      </v-alert>
    </v-snackbar>

    <!-- A release this install has not got, said once per launch. The
         Settings page already finds it; this is for the person who does not
         open Settings — see `useUpdater`. -->
    <v-snackbar :model-value="!!updateFound" color="transparent" location="bottom" timeout="-1">
      <v-alert
        type="info"
        variant="tonal"
        density="compact"
        closable
        @click:close="updater.dismiss"
      >
        <div class="text-body-2">{{ t('update.notice', { version: updateFound }) }}</div>
        <template #append>
          <v-btn size="small" variant="tonal" @click="openUpdates">{{ t('update.open') }}</v-btn>
        </template>
      </v-alert>
    </v-snackbar>

    <!-- Global overlays --------------------------------------------------- -->
    <v-snackbar :model-value="!!stackError" color="transparent" location="bottom" timeout="8000">
      <ErrorAlert :error="stackError" type="error" closable @close="stackError = null" />
    </v-snackbar>

    <OperationConsole />

    <!-- The global toast queue: operations announce their outcome here in one
         line, while the console reserves itself for output worth reading —
         which, on success, there is none of. -->
    <v-snackbar-queue v-model="toasts" closable location="top right" :timeout="4000" />

    <CloseDialog v-model="showCloseDialog" />

    <!-- One panel for every help button in the application: they write a topic
         into a shared ref and this is what reads it. -->
    <HelpSheet />

    <CommandPalette v-if="paletteMounted" v-model="paletteOpen" />

    <NewProjectDrawer
      v-if="newProjectMounted"
      v-model="app.newProjectOpen"
      @created="inventory.loadProjects()"
    />
  </v-app>
</template>
