<script setup>
import { computed, nextTick, onMounted, onUnmounted, ref, toRef, watch } from 'vue';
import { useRouter } from 'vue-router';
import { useI18n } from 'vue-i18n';
import { useContainerStats } from '@/composables/useContainerStats';
import { useCopyTick } from '@/composables/useCopyTick';
import { useXdebug } from '@/composables/useXdebug';
import { useIconRail } from '@/composables/useIconRail';
import { useHostsPrompt } from '@/composables/useHostsPrompt';
import { useProjectActions } from '@/composables/useProjectActions';
import { useProjectVerbs } from '@/composables/useProjectVerbs';
import { useProjectDetail } from '@/composables/useProjectDetail';
import { useProjectFocus } from '@/composables/useProjectFocus';
import { useQuickCommands } from '@/composables/useQuickCommands';
import { useOperationsStore } from '@/stores/operations';
import { lazyExport } from '@/lib/lazy';
import { sectionsFor } from '@/views/project-sections';
import PageLayout from '@/components/PageLayout.vue';
import ErrorAlert from '@/components/ErrorAlert.vue';
import HostsDialog from '@/components/HostsDialog.vue';
import ProjectSettingsSheet from '@/components/ProjectSettingsSheet.vue';
import ProjectHeader from '@/components/project/ProjectHeader.vue';
import ProjectFocusDialog from '@/components/project/ProjectFocusDialog.vue';

/**
 * The panes, one chunk per section, fetched the first time that section opens.
 *
 * Only one section is ever on screen, and the page used to pay for all
 * forty-three panes before it could draw the first — xterm's terminal among
 * them. Every pane of a section shares one chunk, so opening a tab is one
 * fetch. A chunk that fails to load reloads the window once, as a route's
 * does; see `lib/lazy.js`.
 */
const indicatorPanes = () => import('@/components/project/sections/indicator.js');
const IndicatorPane = lazyExport(indicatorPanes, 'IndicatorPane');
const configurationPanes = () => import('@/components/project/sections/configuration.js');
const OverviewPane = lazyExport(configurationPanes, 'OverviewPane');
const DependenciesPane = lazyExport(configurationPanes, 'DependenciesPane');
const BoostPane = lazyExport(configurationPanes, 'BoostPane');
const RequirementsPane = lazyExport(configurationPanes, 'RequirementsPane');
const ManifestPane = lazyExport(configurationPanes, 'ManifestPane');
const LocalOverridePane = lazyExport(configurationPanes, 'LocalOverridePane');
const HooksPane = lazyExport(configurationPanes, 'HooksPane');
const SidecarsPane = lazyExport(configurationPanes, 'SidecarsPane');
const ComponentsPane = lazyExport(configurationPanes, 'ComponentsPane');
const WorktreePane = lazyExport(configurationPanes, 'WorktreePane');
const DockerfilePane = lazyExport(configurationPanes, 'DockerfilePane');
const containerPanes = () => import('@/components/project/sections/container.js');
const ContainerPane = lazyExport(containerPanes, 'ContainerPane');
const EditorPane = lazyExport(containerPanes, 'EditorPane');
const TunnelPane = lazyExport(containerPanes, 'TunnelPane');
const LanPane = lazyExport(containerPanes, 'LanPane');
const OAuthPane = lazyExport(containerPanes, 'OAuthPane');
const StripePane = lazyExport(containerPanes, 'StripePane');
const jobsPanes = () => import('@/components/project/sections/jobs.js');
const WorkersPane = lazyExport(jobsPanes, 'WorkersPane');
const SchedulerPane = lazyExport(jobsPanes, 'SchedulerPane');
const SupervisorPane = lazyExport(jobsPanes, 'SupervisorPane');
const shellPanes = () => import('@/components/project/sections/shell.js');
const TerminalPane = lazyExport(shellPanes, 'TerminalPane');
const ReplPane = lazyExport(shellPanes, 'ReplPane');
const logsPanes = () => import('@/components/project/sections/logs.js');
const LogsPane = lazyExport(logsPanes, 'LogsPane');
const debugPanes = () => import('@/components/project/sections/debug.js');
const WhySlowPane = lazyExport(debugPanes, 'WhySlowPane');
const DuskPane = lazyExport(debugPanes, 'DuskPane');
const BisectPane = lazyExport(debugPanes, 'BisectPane');
const XdebugPane = lazyExport(debugPanes, 'XdebugPane');
const ProfilerPane = lazyExport(debugPanes, 'ProfilerPane');
const SpxPane = lazyExport(debugPanes, 'SpxPane');
const DumpsPane = lazyExport(debugPanes, 'DumpsPane');
const ProvidersPane = lazyExport(debugPanes, 'ProvidersPane');
const QueryLogPane = lazyExport(debugPanes, 'QueryLogPane');
const TimelinePane = lazyExport(debugPanes, 'TimelinePane');
const runtimePanes = () => import('@/components/project/sections/runtime.js');
const OctanePane = lazyExport(runtimePanes, 'OctanePane');
const DashboardsPane = lazyExport(runtimePanes, 'DashboardsPane');
const DevServerPane = lazyExport(runtimePanes, 'DevServerPane');
const PhpIniPane = lazyExport(runtimePanes, 'PhpIniPane');
const PerfPane = lazyExport(runtimePanes, 'PerfPane');
const SitePane = lazyExport(runtimePanes, 'SitePane');
const releasePanes = () => import('@/components/project/sections/release.js');
const ReleasePane = lazyExport(releasePanes, 'ReleasePane');
const DevcontainerPane = lazyExport(releasePanes, 'DevcontainerPane');
const agentPanes = () => import('@/components/project/sections/agent.js');
const AgentPane = lazyExport(agentPanes, 'AgentPane');

const props = defineProps({ name: { type: String, required: true } });

const { t } = useI18n();
const router = useRouter();
const ops = useOperationsStore();

const error = ref(null);
const loading = ref(true);

/** The project, its container and its manifest text — see the composable. */
const detail = useProjectDetail(toRef(props, 'name'), error);
const { project, details, manifestText, manifestDirty, manifestSaving } = detail;

// The snackbar below the page confirms a copy made in any of the panes — see
// `useCopyTick`, which is shared for exactly this reason.
const { copied } = useCopyTick();

/**
 * The rail badges Xdebug as pending — enabled but not yet doing anything — and
 * the rail is on screen whether or not the Debug section is open, so the view
 * reads the status for itself rather than waiting for a pane that may never
 * mount. `XdebugPane` keeps its own; the two are cheap and neither owns the
 * other's lifetime.
 */
const { pending: xdebugPending, load: loadXdebugBadge } = useXdebug(toRef(props, 'name'));
/**
 * Live resource use and its two hours of history.
 *
 * The timer lives here rather than in the pane: it has to start and stop with
 * the container, and a pane that polled on its own mount would keep a stopped
 * container's chart moving.
 */
const {
  stats,
  cpuSeries,
  memoryPie,
  networkPie,
  diskPie,
  heatmap,
  loadHistory,
  start: startStats,
  stop: stopStats,
} = useContainerStats(t);

const showHostsFix = ref(false);
const showSettings = ref(false);

// Same offer as the projects list makes, for the build this page's toolbar
// starts. Guarded by name because the subscription is to every build, and a
// build started elsewhere is not this page's project.
useHostsPrompt((_domain, project) => {
  if (project === props.name) showHostsFix.value = true;
});

/** The rail's sections, filtered by what this project's runtime has. */
const section = ref('indicator');
const sections = computed(() => sectionsFor(project.value?.runtime));

/**
 * Has the shell tab ever been opened on this page?
 *
 * The shell pane is kept mounted so its session survives a trip to another
 * tab, and this is what stops that costing anything for the people who never
 * open one: nothing is mounted until the first visit, and after it the pane is
 * hidden rather than destroyed.
 */
const shellVisited = ref(false);
watch(section, (key) => {
  if (key === 'shell') shellVisited.value = true;
});

/**
 * Is this pane the one on screen, and is there anything to show yet?
 *
 * The panes were a v-else-if chain, which is what kept each of them its own
 * tab: only the first matching branch renders, so two panes could never share
 * one. They are independent conditions now and several answer to the same tab,
 * which also means each has to exclude the loading state itself — the chain
 * used to do that for them.
 */
const shows = (key) => !loading.value && section.value === key;

/**
 * Icons only while the window is narrow — the reasoning is in the composable,
 * which the settings rail shares.
 *
 * No lower bound, unlike Settings: this rail has no other shape to fall back
 * to, and 240px of labels is a third of a 700px window spent on navigation.
 */
const railOnly = useIconRail();

const running = computed(() => !!project.value?.running);

const projectActions = useProjectActions(error);
const verbs = useProjectVerbs();
const openExternalTerminal = () => projectActions.openTerminal(project.value);
const openInEditor = detail.openInEditor;
const openProjectFolder = detail.openFolder;
const saveManifest = () => detail.saveManifest(load);

/**
 * Run one operation against this project.
 *
 * The `load()` here is deliberately **not** the reload that matters. Every one
 * of these commands returns an operation id as soon as the work starts — that
 * is what the operation console is for — so this `await` resolves while docker
 * is still building or recreating, and reading the project at that moment reads
 * the state that is about to change. It is kept because it clears the buttons
 * and picks up whatever is already true; the watcher below is what re-reads
 * once the work has actually finished.
 */
const act = (fn) => projectActions.act(props.name, fn, { after: load });

/** Rebuild and start through compose — the right action after a manifest edit. */
const bringUp = () => act(verbs.composeUp);

/** The services this project declares, after they were switched on. */
async function startRequired(services) {
  if (!services.length) return;
  await act(detail.startRequired(services));
}

/** Make the running project match the manifest: regenerate, then rebuild. */
const applyManifest = () => act(detail.applyManifest);

/**
 * Put the overlay's settings into the running container.
 *
 * **Not a restart**, and the difference is the whole bug. `project_restart`
 * calls Docker's `restart`, which restarts the process inside the container it
 * already has — and a container's environment and mounts are fixed when it is
 * *created*. So the "restart the project to apply them" that both the profiler
 * and the dumps panes have been telling people to do could never work: the
 * warning stayed up, `dd()` kept rendering into the response, and the profile
 * list stayed at zero, no matter how many times it was clicked.
 *
 * `compose up -d` is the operation that can: compose compares each service
 * against its definition and recreates the ones whose definition changed, which
 * after an overlay is written is exactly this project.
 */
const applyToContainer = () => act(verbs.composeUp);

/** Focus: stop every service instance this project does not declare. */
const focus = useProjectFocus(toRef(props, 'name'), { error, onApplied: () => load() });

/** The commands the project's own files imply, in the header's menu. */
const {
  commands: quickCommands,
  busy: quickCommandBusy,
  load: loadQuickCommands,
  run: runQuickCommand,
} = useQuickCommands(toRef(props, 'name'), error);

// Navigating from a PHP project's Xdebug pane straight to a node project keeps
// the component and the selected section, which would leave the page on a pane
// the rail no longer offers — an empty panel with no way back to it.
watch(sections, (available) => {
  if (!available.some((s) => s.key === section.value)) section.value = 'indicator';
});

/**
 * Every section opens at its own top.
 *
 * One scrolling element serves all of them, so the position carried over: a
 * long tab left it a thousand pixels down, and the next tab — often shorter
 * than that — rendered its content above the viewport and arrived looking
 * blank. The rail said one thing had been selected and the panel showed the
 * end of it, or nothing.
 *
 * After the DOM has the new section in it. Resetting before that sets the
 * offset on the old, taller content, and the browser clamps it right back when
 * the shorter one replaces it.
 *
 * `scrollTop`, not `scrollTo` — jsdom implements the property and not the
 * method, so the method threw inside a watcher on every mount test while the
 * suite stayed green and only stderr said so.
 */
const contentEl = ref(null);
watch(section, () =>
  nextTick(() => {
    if (contentEl.value) contentEl.value.scrollTop = 0;
  })
);

/**
 * Re-read when the operation ends, which is a different moment from when the
 * call returned.
 *
 * The busy flag is cleared by the operation's own `finished` event, so its
 * falling edge is the first instant at which the container on disk is the one
 * this page is describing.
 */
watch(
  () => ops.isBusy(props.name),
  (busyNow, wasBusy) => {
    if (wasBusy && !busyNow) load();
  }
);

const reloadManifest = detail.reloadManifest;

async function load() {
  error.value = null;
  try {
    await detail.read();
  } catch (e) {
    error.value = e;
    loading.value = false;
    return;
  }

  // An untyped boundary can answer `null` without rejecting, and everything
  // below reads fields off this. Treated as "no such project" — the same state
  // a rejection produces — rather than left to throw out of an async function
  // nobody awaits, which is an unhandled rejection and a blank page.
  if (!project.value) {
    loading.value = false;
    return;
  }

  await reloadManifest();

  await loadXdebugBadge(project.value.runtime);

  const container = project.value.containerName;
  await detail.inspect(container);

  // Best effort: a project with no recorded history is the ordinary first
  // visit, not a failure worth reporting on the page.
  await loadHistory(container).catch(() => {});
  loadQuickCommands();

  loading.value = false;
  startStats(project.value?.containerName, running.value);
}

watch(() => props.name, load);
onMounted(load);
onUnmounted(() => {
  stopStats();
});
</script>

<template>
  <PageLayout
    help="page-project-detail"
    top-icon="mdi-information"
    :top-title="t('projectDetail.title')"
    :top-subtitle="t('projectDetail.subtitle')"
    hide-bar
  >
    <template #top-append>
      <!-- aria-label as well as the tooltip: a tooltip renders
           aria-describedby, which is a description, not a name. A screen reader
           announces an unlabelled icon button as just "button". -->
      <v-btn icon :aria-label="t('projectDetail.back')" @click="router.push('/projects')">
        <v-icon>mdi-arrow-left</v-icon>
        <v-tooltip activator="parent" location="bottom">{{ t('projectDetail.back') }}</v-tooltip>
      </v-btn>
    </template>

    <ProjectHeader
      v-if="project"
      :project="project"
      :name="name"
      :loading="loading"
      :quick-commands="quickCommands"
      :quick-command-busy="quickCommandBusy"
      @terminal="openExternalTerminal"
      @run-command="runQuickCommand"
      @editor="openInEditor"
      @folder="openProjectFolder"
      @focus="focus.show"
      @act="(verb) => act(verbs[verb])"
      @refresh="load"
    />

    <div class="detail-body">
      <div
        ref="contentEl"
        class="detail-content"
        :class="{ 'detail-content--flush': section === 'logs' }"
      >
        <ErrorAlert :error="error" type="error" closable class="mb-4" @close="error = null" />

        <div v-if="loading" class="d-flex justify-center py-16">
          <v-progress-circular indeterminate color="primary" />
        </div>

        <!-- INDICATOR ---------------------------------------------------- -->
        <template v-if="shows('indicator')">
          <IndicatorPane
            :stats="stats"
            :running="running"
            :cpu-series="cpuSeries"
            :memory-pie="memoryPie"
            :network-pie="networkPie"
            :disk-pie="diskPie"
            :heatmap="heatmap"
          />
        </template>

        <!-- CONFIGURATION ------------------------------------------------ -->
        <template v-if="shows('configuration')">
          <OverviewPane
            :project="project"
            :details="details"
            @settings="showSettings = true"
            @fix-hosts="showHostsFix = true"
          />
        </template>

        <!-- WHY WAS THIS REQUEST SLOW ---------------------------------------- -->
        <!-- First on the tab rather than last. Everything below it is
             an instrument; this is the question the instruments were bought to
             answer, and a reader who arrives with a slow page should not have
             to know which three panes to open and how to line their clocks up.
             It leads with an empty state until something has been recorded,
             which is the honest order: the recording is made in the php-spx
             card underneath. -->
        <template v-if="shows('debug')">
          <WhySlowPane :name="name" :runtime="project?.runtime" />
        </template>

        <!-- DEPENDENCIES (Z-1) --------------------------------------------- -->
        <!-- Beside the manifests rather than in the debug section: what a
             project depends on is part of what it *is*, and the card is read
             when somebody is deciding what to upgrade rather than when
             something is broken. -->
        <template v-if="shows('configuration')">
          <DependenciesPane :name="name" />
        </template>

        <!-- OCTANE RELOAD (F-5) -------------------------------------------- -->
        <!-- In the runtime section, next to the dev server: both answer the
             same question — "I saved a file and the site did not change" —
             and the two answers are different for different reasons. -->
        <template v-if="shows('runtime')">
          <OctanePane :name="name" />
        </template>

        <!-- DUSK (F-4) ----------------------------------------------------- -->
        <!-- In the debug section rather than beside the workers: what this card
             sets up is a diagnosis tool, and the half that actually breaks —
             a browser that will not accept this machine's certificate — is the
             same kind of question the other cards here answer. -->
        <template v-if="shows('debug')">
          <DuskPane :name="name" />
        </template>

        <!-- TELESCOPE / HORIZON / PULSE (F-2) ------------------------------ -->
        <!-- In the runtime section, beside the workers: two of the three
             preconditions this reports ARE workers, and the third is a
             scheduled job. A card that tells you Horizon is empty because its
             sidecar is down belongs next to the row that starts it. -->
        <template v-if="shows('runtime')">
          <DashboardsPane :name="name" />
        </template>

        <!-- BOOST / laravel-mcp (F-1) -------------------------------------- -->
        <!-- Beside the dependency card rather than in the debug section: what
             an assistant can ask this project is part of how the project is
             set up, and the break it reports — `boost:install` registering a
             php that is not on this machine — is a configuration fault, not a
             symptom. -->
        <template v-if="shows('configuration')">
          <BoostPane :name="name" />
        </template>

        <!-- BISECT (K-6) --------------------------------------------------- -->
        <!-- In the debug section rather than beside the worktree pane, because
             a bisect is a diagnosis and not a configuration: the question it
             answers is "which commit did this", and the pane's own half of the
             answer is what environment that commit expected. -->
        <template v-if="shows('debug')">
          <BisectPane :name="name" :has-git="!!project?.git" />
        </template>

        <!-- XDEBUG --------------------------------------------------------- -->
        <!-- Three layers reported separately. Collapsing them into one "on"
             would put a switch in the UI that reads as done while nothing has
             been compiled in, which is worse than no switch. -->
        <template v-if="shows('debug')">
          <!-- The two remedies it can offer are `RemedyAlert`s inside the pane
               and run themselves; this page re-reads on the falling edge of the
               same busy flag they set. -->
          <XdebugPane
            :name="name"
            :runtime="project?.runtime"
            :running="running"
            @changed="reloadManifest"
          />
        </template>

        <!-- COMMANDS ------------------------------------------------------- -->
        <!-- A fixed catalog, filtered by the files the project actually has.
             Offering `artisan migrate` to a project with no artisan produces
             `not found` in the console, which reads as a broken app rather
             than as a button that never applied. -->

        <!-- DEV SERVER ----------------------------------------------------- -->
        <!-- Three requirements, kept apart because they fail separately: the
             source has to be mounted, the dev server has to be what is running,
             and the dev server has to accept a request for this domain. Only
             the first two are this app's to fix. -->
        <template v-if="shows('runtime')">
          <DevServerPane :name="name" :runtime="project?.runtime" />
        </template>

        <!-- PROFILER ------------------------------------------------------- -->
        <!-- Xdebug's own profiler. Blackfire needs an account and SPX is not
             in the extension contract; this needs neither. -->
        <template v-if="shows('debug')">
          <ProfilerPane
            :name="name"
            :runtime="project?.runtime"
            :running="running"
            @apply="applyToContainer"
          />
          <!-- Beside the Xdebug profiler rather than replacing it: that one
               records every call exactly and costs several times the request,
               this one samples. They answer different questions and the pane
               above says which. -->
          <SpxPane :name="name" :runtime="project?.runtime" @apply="applyToContainer" />
        </template>

        <!-- DUMPS ---------------------------------------------------------- -->
        <!-- One renderer, two scopes: this pane and the Dumps page share
             `DumpView`, so search, the source link and the capture switch
             cannot drift between them. -->
        <template v-if="shows('debug')">
          <DumpsPane :name="name" @apply="applyToContainer" />
          <!-- Beside the dumps because it is the same act with a longer
               arm: a pull ends in the restore the dumps pane already offers,
               with the copy that restore takes of what it replaces. -->
          <ProvidersPane :name="name" />
          <!-- Beside the dumps because they answer the same question from
               two ends: `dd()` says what the code thought, this says what the
               database was actually asked. -->
          <QueryLogPane />
          <!-- And this puts the two on one axis, which is the thing
               neither pane above can do on its own. -->
          <TimelinePane :name="name" />
        </template>

        <!-- RELEASE -------------------------------------------------------- -->
        <!-- The dev image is not a production image: for PHP it holds no
             application code at all (the source is bind-mounted) and it carries
             Xdebug. So this is a build, and the result is checked rather than
             trusted. -->
        <template v-if="shows('release')">
          <ReleasePane :name="name" />
          <!-- The generated compose cannot travel — it names paths under
               this machine's home, a network another file creates and a Traefik
               that is not in it — so this is a second rendering of the same
               manifest rather than a copy of the first. -->
          <DevcontainerPane :name="name" />
        </template>

        <!-- AI ------------------------------------------------------------- -->
        <!-- Same three commands Settings → AI rules drives, aimed at this
             project rather than at a name picked out of a dropdown. -->
        <template v-if="shows('agent')">
          <AgentPane :name="name" :runtime="project?.runtime" />
        </template>

        <!-- PHP.INI -------------------------------------------------------- -->
        <!-- Three states again, and for the same reason as Xdebug: the file on
             disk, the mount in the running container, and PHP having read it.
             They come apart in practice — the Bash CLI's `up` layers three
             compose files, not five, and recreates the container without the
             mount — so collapsing them would produce a form that saves happily
             and changes nothing. -->
        <template v-if="shows('runtime')">
          <PhpIniPane :name="name" :runtime="project?.runtime" />
          <!-- Here rather than in its own tab because it is the same kind
               of thing as the two panes above it: a setting that reaches the
               container through a compose overlay this app layers, not through
               the manifest. -->
          <PerfPane :name="name" :runtime="project?.runtime" @apply="applyToContainer" />
          <!-- The same kind of thing as the panes above:
               settings that reach the container through a compose overlay or a
               generated server config, not through the manifest. -->
          <SitePane :name="name" :runtime="project?.runtime" @apply="applyToContainer" />
        </template>

        <!-- CONTAINER ----------------------------------------------------- -->
        <template v-if="shows('container')">
          <ContainerPane :project="project" :details="details" :running="running" />
          <!-- The editor inside the container. Here rather than under Debug,
               because it is the same kind
               of thing as the three panes below it: an address that reaches
               this container. The difference is which way it points — those
               let something outside in, and this one puts the editor inside. -->
          <EditorPane :name="name" :running="running" />
        </template>
        <!-- SHARE ---------------------------------------------------------- -->
        <template v-if="shows('container')">
          <TunnelPane :name="name" :running="running" />
          <!-- Beside the tunnel, because they answer the same question with
               different costs: one publishes to the internet and needs a
               sidecar, the other reaches only this network and needs neither. -->
          <LanPane :name="name" @changed="load" />
          <!-- Third in the same section because it is the same question asked
               by a provider's console: which of these two addresses do I
               register. It needs neither the tunnel nor the container to be
               up — the answer is a string either way. -->
          <OAuthPane :name="name" />
          <!-- Stripe's own listener rather than the tunnel: a quick tunnel's
               URL changes on every start, so the endpoint has to be
               re-registered each time and the signing secret changes with
               it. `stripe listen` connects outbound instead. -->
          <StripePane :name="name" :running="running" />
        </template>

        <!-- WORKERS AND SCHEDULED JOBS -------------------------------------- -->
        <template v-if="shows('jobs')">
          <WorkersPane :name="name" :running="running" />
          <!-- Beside the workers rather than on a page of its own: the pane
               above runs Laravel's scheduler as one process, and this is the
               table of individual jobs. Reading them apart would leave the
               reader unsure which of the two ran their task. -->
          <SchedulerPane :name="name" :running="running" />
          <!-- The processes StackVo did not put there. An nginx or caddy image
               runs supervisord as its command, so php-fpm and the web server
               are under one — and until the generated config grew a socket,
               nothing could see them. -->
          <SupervisorPane :name="name" :running="running" />
        </template>

        <!-- SHELL ---------------------------------------------------------- -->
        <!-- Hidden rather than unmounted, and the only tab on this page that
             is. Every other pane reads something and can be rebuilt from the
             backend on the way back; this one holds a live PTY. Unmounting it
             would kill whatever is running in it, so glancing at the Logs tab
             while a build ran in the shell would silently cancel the build.

             Mounted only once somebody has opened the tab, so a project page
             nobody runs a shell on never pays for the pane at all. -->
        <div v-if="!loading && shellVisited" v-show="section === 'shell'">
          <TerminalPane :container-name="project?.containerName" :running="running" />
          <!-- Deliberately directly under the terminal. The open question was the
               decision to reverse `quickcmd.rs`'s refusal of an in-app REPL,
               and the refusal is answered by adjacency rather than by argument:
               a line at a time goes above, a snippet you edit goes here. -->
          <ReplPane :name="name" :running="running" />
        </div>

        <!-- MANIFEST ------------------------------------------------------ -->
        <!-- What the project needs *around* it. Beside the manifest because
             that is the file it is written into, and above it because the
             answer to "why is this list here" is one scroll away. -->
        <template v-if="shows('configuration')">
          <RequirementsPane :name="name" @apply="startRequired" />
        </template>

        <template v-if="shows('configuration')">
          <ManifestPane
            v-model="manifestText"
            :name="name"
            :dirty="manifestDirty"
            :saving="manifestSaving"
            :project="project"
            @dirty="manifestDirty = true"
            @save="saveManifest"
            @bring-up="bringUp"
          />
        </template>

        <!-- Directly below the committed manifest, because the pair is the
             point: this is what this machine does differently from it. -->
        <template v-if="shows('configuration')">
          <LocalOverridePane :name="name" @changed="load" />
        </template>

        <!-- Beside the manifest that declares them, because reading a hook is
             the only way to approve one. -->
        <template v-if="shows('configuration')">
          <HooksPane :name="name" />
          <!-- Beside the hooks, because they are the other half of the same
               question: what did this repository bring with it besides code. -->
          <SidecarsPane :name="name" />
          <!-- And beside the sidecars, because it is the third answer to that
               question and the only one that is the repository's *own* code:
               another directory, another runtime, another hostname. -->
          <ComponentsPane :name="name" />
        </template>

        <!-- WORKTREES (N) ------------------------------------------------- -->
        <!-- Below the two manifests, because that is what a worktree is made
             of: the branch's committed file, and a machine-local overlay that
             gives the checkout its own name and hostname. A project either has
             worktrees or is one, and the pane draws whichever applies. -->
        <template v-if="shows('configuration')">
          <WorktreePane :name="name" @changed="load" @removed="router.push('/projects')" />
        </template>

        <!-- LOGS ------------------------------------------------------------ -->
        <template v-if="shows('logs')">
          <LogsPane :project="project" :name="name" :active="section === 'logs'" />
        </template>

        <!-- DOCKERFILE ---------------------------------------------------- -->
        <template v-if="shows('configuration')">
          <DockerfilePane :name="name" />
        </template>
      </div>

      <!-- Section navigation ---------------------------------------------- -->
      <div class="detail-nav" :class="{ 'detail-nav--rail': railOnly }">
        <v-list nav class="bg-transparent">
          <template v-for="s in sections" :key="s.key">
            <v-divider v-if="s.divide" class="my-2" />
            <v-list-item
              :prepend-icon="s.icon"
              :title="railOnly ? undefined : t(s.label)"
              :aria-label="railOnly ? t(s.label) : undefined"
              :active="section === s.key"
              class="nav-item"
              @click="section = s.key"
            >
              <!-- The name, on hover, for as long as it is not on the row. A
                   tooltip beside a label that is already there is noise; in
                   place of one it is the only way to read the icon. -->
              <v-tooltip v-if="railOnly" activator="parent" location="left">
                {{ t(s.label) }}
              </v-tooltip>
              <!-- Enabled but not doing anything: a breakpoint that never
                   fires looks like an IDE fault, and nothing else on screen
                   would say otherwise.

                   Keyed `debug`, not `xdebug`. There has been no `xdebug`
                   section since Xdebug, the profiler and the dump catcher were
                   merged into one — so this badge could never render, and the
                   state it exists to warn about has been silent ever since. -->
              <template v-if="s.key === 'debug' && xdebugPending" #append>
                <v-icon
                  size="x-small"
                  color="warning"
                  icon="mdi-alert-circle"
                  :aria-label="t('xdebug.needsRebuild')"
                />
              </template>
            </v-list-item>
          </template>
        </v-list>
      </div>
    </div>

    <v-snackbar :model-value="!!copied" timeout="1200" color="success" location="bottom">
      {{ t('projectDetail.copied') }}
    </v-snackbar>

    <HostsDialog
      v-if="showHostsFix && project?.domain"
      v-model="showHostsFix"
      :add="[project.domain]"
      @applied="load"
    />

    <!-- Mounted only while open: the sheet reads the manifest when it opens, and
         one that lived in the DOM all along would hold whatever it read the
         first time this page was visited. -->
    <ProjectSettingsSheet
      v-if="showSettings"
      v-model="showSettings"
      :name="name"
      @saved="load"
      @apply="applyManifest"
    />

    <!-- The plan, before anything stops. The same shape MigrationGate uses and
         for the same reason: a change that showed its list first is one
         somebody can decline. -->
    <ProjectFocusDialog
      v-model="focus.open.value"
      :plan="focus.plan.value"
      :busy="focus.busy.value"
      @apply="focus.apply"
    />
  </PageLayout>
</template>

<style scoped>
.detail-body {
  flex: 1 1 auto;
  min-height: 0;
  display: flex;
  overflow: hidden;
}

.detail-content {
  flex: 1 1 auto;
  min-width: 0;
  overflow-y: auto;
  padding: 16px;
}

/* The log view fills and scrolls itself; the page must not scroll it too.
 *
 * The padding stays, unlike the first version of this rule. Running the log
 * viewport to the raw edges of the window made it the only tab that was not a
 * card on a page — the same content, framed like a different application. What
 * has to go is only the page's own scrolling: the viewer has a toolbar, a
 * search field and a live tail, and a second scrollbar around all of it is a
 * scrollbar that fights the one you want. */
.detail-content--flush {
  overflow: hidden;
  display: flex;
}

/* And the card it now sits in, which is the height of whatever is left of the
   window rather than of the log file. `min-height: 0` on both halves is what
   lets a flex child be shorter than its content — without it the viewport
   grows to the full log and the fixed frame is a frame around nothing. */
.detail-content--flush > * {
  flex: 1 1 auto;
  min-height: 0;
}

.detail-nav {
  flex: 0 0 240px;
  padding: 16px 8px;
  overflow-y: auto;
}

/* Icons only, so the width is the icon's. The class comes from `railOnly`
   rather than from a media query of its own — the labels are not hidden here,
   they were never rendered.

   Centring is the part worth saying out loud. `v-list-item` is a three-column
   grid — prepend, content, append — and the gap after the icon is not a margin
   but a `.v-list-item__spacer` element, 32px wide by default. With the label
   gone that spacer stays, holding the prepend column wider than the item, so
   the icon sits left of centre and hangs over the edge of its own highlight.
   Zero it through the variable it reads, then let the prepend span all three
   columns so "centre" means the item rather than the column the icon is in. */
.detail-nav--rail {
  flex: 0 0 64px;
  padding-inline: 4px;
}

.detail-nav--rail :deep(.v-list-item) {
  --v-list-prepend-gap: 0px;
  padding-inline: 0;
}

.detail-nav--rail :deep(.v-list-item__prepend) {
  grid-column: 1 / -1;
  justify-content: center;
}

/* The Xdebug mark, which has no row left to sit at the end of. In the corner
   of the icon instead, where a badge goes. */
.detail-nav--rail :deep(.v-list-item__append) {
  position: absolute;
  inset-block-start: 2px;
  inset-inline-end: 6px;
}

.nav-item {
  text-transform: uppercase;
  font-size: 0.78rem;
  letter-spacing: 0.05em;
}
</style>
