<script setup>
import { computed, onUnmounted, ref, watch } from 'vue';
import { useI18n } from 'vue-i18n';
import { useDisplay } from 'vuetify';
import { bytes, duration, percent } from '@/lib/format';
import { useDbBackup } from '@/composables/useDbBackup';
import { useMailbox } from '@/composables/useMailbox';
import { useOpener } from '@/composables/useOpener';
import { useServiceConnection, credentialIcon } from '@/composables/useServiceConnection';
import { useServiceContainer } from '@/composables/useServiceContainer';
import SideSheet from '@/components/SideSheet.vue';
import ErrorAlert from '@/components/ErrorAlert.vue';
import LogView from '@/components/LogView.vue';
import MailInbox from '@/components/MailInbox.vue';
import ServiceBackupSection from '@/components/ServiceBackupSection.vue';
/**
 * Everything the services table knows about one service, in a side sheet.
 *
 * It used to be an expansion row. Twenty columns of table and then a
 * three-column panel inside one of its cells meant the panel was always the
 * narrowest place in the window, and opening one pushed every row below it off
 * the screen. A sheet is the same content read beside the list instead of
 * inside it.
 */
const props = defineProps({
  /** The row being read, or null when the sheet is closed. */
  service: { type: Object, default: null },
  modelValue: { type: Boolean, default: false },
});
const emit = defineEmits(['update:modelValue']);

const { t } = useI18n();
const display = useDisplay();

/**
 * Sized against the window rather than in fixed pixels, unlike the other
 * sheets: this one carries absolute host paths, port tables and credential
 * rows, which wrap into unreadable ribbons in a form-width panel. Floored so a
 * narrow window still gets something readable, capped so a wide one does not
 * get a sheet that may as well be a page.
 */
const width = computed(() => Math.round(Math.min(Math.max(display.width.value * 0.55, 560), 1040)));

/** Already the whole domain — the suffix is applied at the boundary, once. */
const domain = computed(() => props.service?.url ?? null);

/**
 * The one chip at the top, and what it is allowed to claim.
 *
 * Running and healthy are different questions and this used to answer only the
 * first: twenty-four packages in the catalogue declare a healthcheck, and a
 * database refusing every connection carried the same green "Running" chip as
 * one that was answering. A container with no healthcheck keeps the old two
 * states — inventing a third for it would be the same overclaim in reverse.
 */
const HEALTH_CHIP = {
  healthy: { color: 'success', icon: 'mdi-heart-pulse' },
  unhealthy: { color: 'error', icon: 'mdi-heart-broken' },
  starting: { color: 'warning', icon: 'mdi-timer-sand' },
};

const status = computed(() => {
  if (!props.service) return null;
  if (!props.service.running) {
    return { color: 'grey-darken-1', icon: 'mdi-stop-circle', label: t('system.stopped') };
  }
  const chip = HEALTH_CHIP[props.service.health];
  if (chip) return { ...chip, label: t(`servicesView.health.${props.service.health}`) };
  return { color: 'success', icon: 'mdi-check-circle', label: t('system.running') };
});

/**
 * Which half of the sheet is showing.
 *
 * Logs are a tab rather than a button that opens a dialog over the panel: a
 * dialog on top of a sheet is two modal layers deep for one container, and it
 * covers the detail you opened the sheet to read.
 */
const tab = ref('detail');

/** Every section's refusal, on the one line the sheet shows. */
const error = ref(null);

/** Container inspection: networks, gateway, address, mounts — and live stats. */
const { details, loading, stats, inspect, loadStats, openTerminal } = useServiceContainer(error);
const { openInBrowser } = useOpener();

/**
 * Now, but only while the sheet is open.
 *
 * Uptime is the one row here that goes stale by sitting still — everything else
 * is a fact about a container that would have to change for the row to be
 * wrong. A timer that ran with the sheet closed would be a wake-up every half
 * minute for a panel nobody is looking at, so it starts and stops with it.
 */
const now = ref(Date.now());
let clock = null;

function startClock() {
  stopClock();
  now.value = Date.now();
  clock = setInterval(() => {
    now.value = Date.now();
    loadStats(props.service);
  }, 30_000);
}

function stopClock() {
  if (clock) clearInterval(clock);
  clock = null;
}

/**
 * How long this container has been up, or null.
 *
 * Null for a stopped one: Docker leaves `startedAt` at the last start, so a
 * container that exited an hour ago would otherwise report the uptime it had
 * when it died as though it were still accumulating.
 */
const uptime = computed(() => {
  if (!details.value?.running || !details.value.startedAt) return null;
  const started = Date.parse(details.value.startedAt);
  if (Number.isNaN(started)) return null;
  return duration(Math.max(0, Math.round((now.value - started) / 1000)));
});

/**
 * The runtime rows worth a line, and only the ones that are.
 *
 * Every one of these came back from `container_inspect` already and was thrown
 * away by this panel. They are built as a list rather than written out as
 * markup because most of them are absent most of the time: a healthy container
 * has no exit code, a container that has never crashed has no restart count
 * worth reading, and a row rendered with an em dash in it is a line that costs
 * height to say nothing.
 */
const runtimeRows = computed(() => {
  const d = details.value;
  if (!d) return [];
  return [
    d.image && { key: 'image', label: t('servicesView.image'), value: d.image, mono: true },
    d.imageSize && {
      key: 'imageSize',
      label: t('servicesView.imageSize'),
      value: bytes(d.imageSize),
    },
    uptime.value && { key: 'uptime', label: t('servicesView.uptime'), value: uptime.value },
    // Only once it has happened. Zero restarts is the normal state and a row
    // reading "0" invites the reader to wonder what it would mean.
    d.restartCount > 0 && {
      key: 'restarts',
      label: t('servicesView.restarts'),
      value: d.restartPolicy
        ? t('servicesView.restartsWithPolicy', { n: d.restartCount, policy: d.restartPolicy })
        : String(d.restartCount),
      colour: 'warning',
    },
    // The single most useful number about a container that is not running, and
    // it was being dropped on the floor. 137 is the out-of-memory kill.
    !d.running &&
      d.exitCode !== null &&
      d.exitCode !== undefined && {
        key: 'exit',
        label: t('servicesView.exitCode'),
        value:
          d.exitCode === 137
            ? t('servicesView.exitOutOfMemory', { code: d.exitCode })
            : String(d.exitCode),
        colour: d.exitCode === 0 ? undefined : 'error',
      },
  ].filter(Boolean);
});

// ---------------------------------------------------- connection strings

/** How a client reaches this service, and its credentials. */
const serviceConnection = useServiceConnection(() => props.service, error);
const {
  copied,
  revealed,
  isRevealed,
  toggleReveal,
  connection,
  connectionRevealed,
  loadConnection,
  dbClients,
  openInClient,
  copyUri,
  endpoints,
} = serviceConnection;

/**
 * What upstream says about this version, or null.
 *
 * Only worth a chip when it is not the ordinary answer: "Supported" beside
 * every service is a word that stops being read, and the two that matter are
 * the two that change what you should do next. It was visible only in the
 * catalogue tree — on the page you install from, which is not where somebody
 * debugging an end-of-life database is standing.
 */
const support = computed(() => {
  const status = props.service?.support;
  if (status !== 'eol' && status !== 'deprecated') return null;
  return {
    color: status === 'eol' ? 'error' : 'warning',
    label: t(`marketView.support.${status}`),
    // The date is the difference between "ended two years ago" and "ends next
    // month", and both were rendering as the same three words.
    date: props.service.eolDate ?? null,
  };
});

/**
 * Which container the logs tab is showing.
 *
 * The main one, unless a companion's log button says otherwise. A companion
 * with no way to read its output is a row that reports a problem and offers no
 * way to look into it — and Kafka's Zookeeper is exactly the container whose
 * log holds the answer when the broker will not start.
 */
const logTarget = ref(null);
const logContainer = computed(() => logTarget.value?.container ?? props.service?.containerName);

function openCompanionLogs(companion) {
  logTarget.value = { container: companion.containerName, label: companion.name };
  tab.value = 'logs';
}

const companionColour = (companion) => {
  if (!companion.built) return 'grey-darken-1';
  if (companion.health === 'unhealthy') return 'error';
  return companion.running ? 'success' : 'grey-darken-1';
};

function companionLabel(companion) {
  if (!companion.built) return t('servicesView.notCreatedShort');
  if (!companion.running) return t('system.stopped');
  const health = HEALTH_CHIP[companion.health] ? companion.health : null;
  return health ? t(`servicesView.health.${health}`) : t('system.running');
}

/**
 * The three states a dependency row can be in, told apart in one place.
 *
 * `provider` absent and `running` false are two different failures with two
 * different fixes — install something that provides it, or start what you
 * have — and a colour that merged them would send half the readers to the
 * wrong page. An optional dependency nothing answers is not a fault at all,
 * which is why `required` is read before anything else.
 */
function dependencyState(dep) {
  if (dep.running) return t('servicesView.depRunning');
  if (!dep.provider) return t('servicesView.depNotInstalled');
  return t('servicesView.depStopped');
}

function dependencyColour(dep) {
  if (dep.running) return 'success';
  if (!dep.required) return 'grey';
  return dep.provider ? 'warning' : 'error';
}

const dependencyIcon = (dep) =>
  dep.running ? 'mdi-check-circle' : dep.provider ? 'mdi-stop-circle' : 'mdi-package-variant';

/** A mount that lands under /var/log is the one the log section is about. */
const isLogMount = (mount) => /(^|\/)log/i.test(mount.destination);

// ------------------------------------------------------------------ mail

/**
 * The inbox, for whichever catcher this checkout has. The tab is offered only
 * on the service `mail_status` names; `MailInbox` renders it.
 */
const mailbox = useMailbox(error);
const { status: mail } = mailbox;

const isMailService = computed(
  () => !!mail.value?.available && mail.value.service === props.service?.id
);

// ---------------------------------------------------------------- backup

/** Dump, restore, snapshots and moves; `ServiceBackupSection` renders them. */
const backup = useDbBackup(() => props.service, error);

// Inspected when a row is opened, not with the list: inspecting twenty
// containers to render a sheet showing one is nineteen wasted round trips.
watch(
  () => [props.modelValue, props.service?.id],
  ([open]) => {
    if (!open) {
      stopClock();
      return;
    }
    // A different service is a different panel: start it on the detail tab
    // rather than on whatever the last one was left showing.
    tab.value = 'detail';
    // A companion's logs do not follow the sheet to the next service.
    logTarget.value = null;
    mailbox.selected.value = null;
    mailbox.body.value = null;
    stats.value = null;
    startClock();
    inspect(props.service);
    loadStats(props.service);
    // A revealed password does not follow the sheet to the next service.
    serviceConnection.reload(props.service);
    mailbox.load();
    backup.reload();
  },
  { immediate: true }
);

onUnmounted(stopClock);
</script>

<template>
  <SideSheet
    :model-value="modelValue"
    :title="service?.id ?? ''"
    icon="mdi-server"
    :width="width"
    :flush="tab === 'logs'"
    @update:model-value="emit('update:modelValue', $event)"
  >
    <template #header-append>
      <!-- Only when it is not the ordinary answer. A "Supported" chip on every
           service is a word that stops being read, and it would sit beside the
           two that are worth stopping for. -->
      <v-chip
        v-if="support"
        size="small"
        variant="flat"
        :color="support.color"
        prepend-icon="mdi-clock-alert-outline"
        class="mr-2"
      >
        {{ support.date ? `${support.label} · ${support.date}` : support.label }}
      </v-chip>
      <v-chip
        v-if="status"
        size="small"
        variant="flat"
        :color="status.color"
        :prepend-icon="status.icon"
      >
        {{ status.label }}
      </v-chip>
    </template>

    <!-- On the header's own colour so the two read as one block. -->
    <template #tabs>
      <!-- `color` as well as `bg-color`: the active tab and its slider default
           to the primary colour, which on a primary bar is invisible. -->
      <v-tabs v-model="tab" bg-color="primary" color="on-primary" density="comfortable" grow>
        <v-tab value="detail" prepend-icon="mdi-information-outline">
          {{ t('servicesView.colDetail') }}
        </v-tab>
        <!-- Only on the mail catcher, and only when the checkout has one. A
             tab that is present but empty on nineteen other services is
             nineteen wrong answers to "what does this do". -->
        <v-tab v-if="isMailService" value="inbox" prepend-icon="mdi-email-outline">
          {{ t('mail.inbox') }}
          <v-chip v-if="mail?.total" size="x-small" class="ml-2">{{ mail.total }}</v-chip>
        </v-tab>
        <!-- Named when it is not the container the sheet is titled after:
             opening a companion's log from the row below and landing on a tab
             that still says "Logs" leaves no way to tell whose output is on
             screen. Enabled when *either* container exists, because a
             companion can be up while the service it belongs to is not — which
             is the state you read a Zookeeper log in. -->
        <v-tab
          value="logs"
          prepend-icon="mdi-text-box-outline"
          :disabled="!service?.built && !logTarget"
        >
          {{ logTarget ? `${t('logs.title')} · ${logTarget.label}` : t('logs.title') }}
        </v-tab>
      </v-tabs>
    </template>

    <!-- Inbox ----------------------------------------------------------- -->
    <template v-if="tab === 'inbox' && service">
      <ErrorAlert :error="error" type="error" class="mb-2" />
      <MailInbox :service="service" :mailbox="mailbox" />
    </template>

    <!-- Streamed only while its tab is showing. `:key` so switching between
         the main container and a companion tears the stream down and opens a
         new one, rather than re-pointing a component that has an open handle
         to the other container's output. -->
    <LogView
      v-if="tab === 'logs' && service"
      :key="logContainer"
      :container="logContainer"
      :active="modelValue && tab === 'logs'"
    />

    <!-- Explicitly the detail tab rather than "whatever is left": the inbox
         above is its own v-if chain, so an `v-else` here would render the
         detail panel underneath it. -->
    <template v-else-if="service && tab === 'detail'">
      <ErrorAlert :error="error" type="error" class="mb-2" />

      <!-- Runtime -------------------------------------------------------- -->
      <!-- First, because it answers the question the panel is usually opened
           with. Every row here came back from `container_inspect` all along
           and was discarded — so a container killed for memory reported
           "Stopped" and nothing else, and one restarting every ten seconds
           was indistinguishable from one that had been up for a week. -->
      <template v-if="runtimeRows.length || stats">
        <div class="sheet-group">{{ t('servicesView.runtime') }}</div>
        <div v-for="row in runtimeRows" :key="row.key" class="row">
          <span class="row-key">{{ row.label }}</span>
          <span
            class="text-body-2"
            :class="[row.mono ? 'mono' : '', row.colour ? `text-${row.colour}` : '']"
          >
            {{ row.value }}
          </span>
        </div>

        <!-- What this container is costing, from a command that has been on
             the boundary since the port and that no service screen has ever
             called. One sampled figure each rather than a chart: the question
             here is "is this the thing eating the machine", and that is
             answered by a number. -->
        <div v-if="stats" class="row">
          <span class="row-key">{{ t('stats.cpu') }}</span>
          <span class="text-body-2">{{ percent(stats.cpuPercent) }}</span>
        </div>
        <div v-if="stats" class="row">
          <span class="row-key">{{ t('stats.memory') }}</span>
          <span class="text-body-2">
            {{ bytes(stats.memoryUsed) }}
            <span class="text-medium-emphasis">
              / {{ bytes(stats.memoryLimit) }} · {{ percent(stats.memoryPercent) }}
            </span>
          </span>
        </div>
      </template>

      <!-- Network ------------------------------------------------------- -->
      <div class="sheet-group">{{ t('servicesView.networkInfo') }}</div>

      <div class="row">
        <span class="row-key">{{ t('servicesView.colContainerName') }}</span>
        <v-chip size="small" variant="tonal" color="primary" class="path-chip">
          <v-icon start size="small">mdi-docker</v-icon>{{ service.containerName }}
        </v-chip>
      </div>

      <!-- The compatibility name, and it is the one that matters most on this
           panel: every project written before packages says
           `DB_HOST=stackvo-mysql`, and which instance answers to that is a
           decision made on another page by a star-shaped button. The instance's
           own name is the container row above, so only the extra ones are
           listed here — a row repeating what is directly above it is a row
           that teaches the reader to skip the section. -->
      <div v-if="service.aliases.length > 1" class="row align-start">
        <span class="row-key">{{ t('servicesView.alias') }}</span>
        <div class="d-flex flex-wrap ga-1">
          <v-chip
            v-for="alias in service.aliases.slice(1)"
            :key="alias"
            size="small"
            variant="tonal"
            color="primary"
          >
            <v-icon start size="small">mdi-tag-outline</v-icon>{{ alias }}
          </v-chip>
        </div>
      </div>

      <template v-if="details">
        <div v-if="details.ipAddress" class="row">
          <span class="row-key">{{ t('servicesView.ipAddress') }}</span>
          <v-chip size="small" variant="tonal" color="success">
            <v-icon start size="small">mdi-ip-network</v-icon>{{ details.ipAddress }}
          </v-chip>
        </div>
        <div v-for="net in details.networks" :key="net" class="row">
          <span class="row-key">{{ t('servicesView.network') }}</span>
          <v-chip size="small" variant="tonal" color="info">
            <v-icon start size="small">mdi-lan</v-icon>{{ net }}
          </v-chip>
        </div>
        <div v-if="details.gateway" class="row">
          <span class="row-key">{{ t('servicesView.gateway') }}</span>
          <v-chip size="small" variant="tonal" color="warning">
            <v-icon start size="small">mdi-router-network</v-icon>{{ details.gateway }}
          </v-chip>
        </div>
      </template>

      <div v-else-if="loading" class="text-caption text-medium-emphasis">
        {{ t('app.loading') }}
      </div>
      <div v-else-if="!service.built" class="text-caption text-medium-emphasis">
        {{ t('servicesView.notCreated') }}
      </div>

      <!-- Service ------------------------------------------------------- -->
      <div class="sheet-group">{{ t('servicesView.serviceInfo') }}</div>

      <div v-if="domain" class="row">
        <span class="row-key">{{ t('servicesView.colDomain') }}</span>
        <v-chip
          size="small"
          variant="tonal"
          color="primary"
          class="path-chip"
          @click="openInBrowser(`https://${domain}`)"
        >
          <v-icon start size="small">mdi-web</v-icon>{{ domain }}
        </v-chip>
      </div>

      <!-- The package's own ports, under the names it gives them.
           `service.ports` below is what the container publishes, which is
           nothing at all until one exists — so an installed service that had
           never been started showed no ports, and a running MinIO showed
           `9000, 9001` with nothing saying which one is the console. -->
      <div v-if="service.declaredPorts.length" class="row align-start">
        <span class="row-key">{{ t('servicesView.portMappings') }}</span>
        <div class="d-flex flex-wrap ga-1">
          <v-chip
            v-for="port in service.declaredPorts"
            :key="port.name"
            size="small"
            variant="outlined"
            :color="port.host ? 'success' : 'grey'"
          >
            <v-icon start size="small">
              {{ port.host ? 'mdi-check-network' : 'mdi-lan-disconnect' }}
            </v-icon>
            {{ port.name }}: {{ port.container }}/{{ port.protocol }}
            <template v-if="port.host"> → {{ port.host }}</template>
            <span v-else class="ml-1 text-medium-emphasis">
              {{ t('servicesView.internal') }}
            </span>
          </v-chip>
        </div>
      </div>

      <!-- Falls back to the configured port when the container is not running:
           a stopped service still has a host port, and an empty section would
           suggest it does not. -->
      <div
        v-if="!service.declaredPorts.length && !service.ports.length && service.hostPort"
        class="row"
      >
        <span class="row-key">{{ t('services.hostPort') }}</span>
        <v-chip size="small" variant="tonal" color="grey">
          <v-icon start size="small">mdi-lan-disconnect</v-icon>{{ service.hostPort }}
        </v-chip>
      </div>

      <!-- The container's own view, for a workspace that has not migrated and
           therefore has no manifest to declare anything. -->
      <div v-if="!service.declaredPorts.length && service.ports.length" class="row align-start">
        <span class="row-key">{{ t('servicesView.portMappings') }}</span>
        <div class="d-flex flex-wrap ga-1">
          <v-chip
            v-for="port in service.ports"
            :key="`${port.container}/${port.protocol}`"
            size="small"
            variant="outlined"
            :color="port.host ? 'success' : 'grey'"
          >
            <v-icon start size="small">
              {{ port.host ? 'mdi-check-network' : 'mdi-lan-disconnect' }}
            </v-icon>
            {{ port.container }}/{{ port.protocol }}
            <template v-if="port.host"> → {{ port.host }}</template>
            <span v-else class="ml-1 text-medium-emphasis">
              {{ t('servicesView.internal') }}
            </span>
          </v-chip>
        </div>
      </div>

      <!-- Connection ---------------------------------------------------- -->
      <!-- Only for the services somebody points a client at. An admin UI is
           opened at its domain, which is the row above this. -->
      <template v-if="connection">
        <div class="sheet-group">{{ t('servicesView.connection') }}</div>

        <!-- The distinction this section exists for. Without it the container
             name above is the obvious thing to paste into Compass, and it
             cannot resolve from the host. -->
        <div class="text-caption text-medium-emphasis mb-2">
          {{ t('servicesView.connectionSubtitle') }}
        </div>

        <div v-for="endpoint in endpoints" :key="endpoint.key" class="endpoint">
          <div class="endpoint-head">
            <v-icon size="small" class="mr-1">{{ endpoint.icon }}</v-icon>
            <span class="font-weight-medium">{{ endpoint.label }}</span>
            <span class="text-medium-emphasis ml-2">{{ endpoint.hint }}</span>
          </div>
          <div class="endpoint-row">
            <code class="endpoint-uri">{{ endpoint.uri }}</code>
            <!-- Copies the working string even while the screen shows bullets:
                 a masked URI on the clipboard is one that fails to connect. -->
            <v-btn
              icon
              size="x-small"
              variant="text"
              :aria-label="t('app.copy')"
              @click="copyUri(endpoint)"
            >
              <v-icon size="small">
                {{ copied === `uri-${endpoint.key}` ? 'mdi-check' : 'mdi-content-copy' }}
              </v-icon>
              <v-tooltip activator="parent">{{ t('app.copy') }}</v-tooltip>
            </v-btn>

            <!-- Only on the host row. The container address is a name on a
                 Docker network, so a client on this desktop cannot resolve it —
                 offering to open it would rebuild the exact confusion the two
                 rows exist to prevent. -->
            <v-menu v-if="endpoint.key === 'host' && dbClients.length">
              <template #activator="{ props: menu }">
                <v-btn
                  v-bind="menu"
                  icon
                  size="x-small"
                  variant="text"
                  :aria-label="t('servicesView.openInClient')"
                >
                  <v-icon size="small">mdi-open-in-app</v-icon>
                  <v-tooltip activator="parent">{{ t('servicesView.openInClient') }}</v-tooltip>
                </v-btn>
              </template>
              <v-list density="compact">
                <!-- Greyed rather than hidden, the same rule the editor picker
                     follows: an absent row reads as "this app has never heard
                     of TablePlus", which is a different statement. -->
                <v-list-item
                  v-for="client in dbClients"
                  :key="client.id || 'system'"
                  :disabled="!client.available"
                  :prepend-icon="client.icon"
                  :title="client.name"
                  @click="openInClient(client.id)"
                />
              </v-list>
            </v-menu>
          </div>
        </div>

        <!-- Offered only where a password is actually in the string. -->
        <v-btn
          v-if="connection.masked || connectionRevealed"
          size="x-small"
          variant="text"
          class="mt-1"
          :prepend-icon="connectionRevealed ? 'mdi-eye-off-outline' : 'mdi-eye-outline'"
          :aria-pressed="connectionRevealed"
          @click="loadConnection(service, !connectionRevealed)"
        >
          {{ connectionRevealed ? t('servicesView.hide') : t('servicesView.reveal') }}
        </v-btn>

        <div v-if="!connection.fromHost" class="text-caption text-warning mt-1">
          {{ t('servicesView.notPublished') }}
        </div>
      </template>

      <!-- Credentials --------------------------------------------------- -->
      <div class="sheet-group">{{ t('servicesView.credentials') }}</div>

      <div v-if="!service.credentials.length" class="text-caption text-medium-emphasis">
        {{ t('servicesView.noCredentials') }}
      </div>

      <div v-for="c in service.credentials" :key="c.envKey" class="credential">
        <v-icon size="small" :color="credentialIcon(c.key).color">
          {{ credentialIcon(c.key).icon }}
        </v-icon>
        <span class="row-key credential-key">{{ c.key }}</span>
        <span class="credential-value">{{ revealed[c.envKey] ?? c.value }}</span>

        <!-- Secrets arrive masked; this asks for the one value, and puts it
             back. -->
        <v-btn
          v-if="c.secret"
          icon
          size="x-small"
          variant="text"
          :aria-label="isRevealed(c) ? t('servicesView.hide') : t('servicesView.reveal')"
          :aria-pressed="isRevealed(c)"
          @click="toggleReveal(c)"
        >
          <v-icon size="small">
            {{ isRevealed(c) ? 'mdi-eye-off-outline' : 'mdi-eye-outline' }}
          </v-icon>
          <v-tooltip activator="parent">
            {{ isRevealed(c) ? t('servicesView.hide') : t('servicesView.reveal') }}
          </v-tooltip>
        </v-btn>
      </div>

      <!-- Backup, snapshots and moving data into another instance. Each half
           shows itself only where it applies. -->
      <ServiceBackupSection :service="service" :backup="backup" />

      <!-- Logs and mounts ----------------------------------------------- -->
      <div class="sheet-group">{{ t('servicesView.logInfo') }}</div>

      <div class="row">
        <span class="row-key">{{ t('servicesView.containerLogs') }}</span>
        <v-chip size="small" variant="tonal" color="info" class="path-chip">
          <v-icon start size="small">mdi-docker</v-icon>
          <code>docker logs {{ service.containerName }}</code>
        </v-chip>
      </div>

      <template v-if="details?.mounts?.length">
        <div v-for="mount in details.mounts" :key="mount.destination" class="row align-start">
          <span class="row-key">
            {{ isLogMount(mount) ? t('servicesView.logPath') : t('servicesView.mount') }}
          </span>
          <div class="d-flex flex-column ga-1 flex-grow-1">
            <v-chip size="small" variant="tonal" color="info" class="path-chip">
              <v-icon start size="small">mdi-docker</v-icon>
              <code>{{ mount.destination }}</code>
            </v-chip>
            <!-- A named volume has no path on the host to open. -->
            <v-chip
              v-if="mount.source"
              size="small"
              variant="tonal"
              :color="mount.kind === 'volume' ? 'grey' : 'warning'"
              class="path-chip"
            >
              <v-icon start size="small">
                {{ mount.kind === 'volume' ? 'mdi-database-outline' : 'mdi-folder' }}
              </v-icon>
              <code>{{ mount.source }}</code>
            </v-chip>
          </div>
        </div>
      </template>
      <div v-else-if="service.built && !loading" class="text-caption text-medium-emphasis">
        {{ t('servicesView.noMounts') }}
      </div>

      <!-- Companions ----------------------------------------------------- -->
      <!-- Containers that come with this instance and are not separately
           installable — Kafka's Zookeeper, the only one in the catalogue.
           They were rendered into the compose file and then invisible: no row,
           no status, no way to reach their logs. When Kafka does not come up,
           the answer is usually in one of these, and the panel about Kafka was
           the one place that did not mention it existed. -->
      <template v-if="service.companions.length">
        <div class="sheet-group">{{ t('servicesView.companions') }}</div>
        <div class="text-caption text-medium-emphasis mb-2">
          {{ t('servicesView.companionsSubtitle') }}
        </div>

        <div v-for="companion in service.companions" :key="companion.name" class="row align-start">
          <span class="row-key">{{ companion.name }}</span>
          <div class="d-flex flex-column ga-1 flex-grow-1">
            <div class="d-flex align-center ga-2 flex-wrap">
              <v-chip
                size="small"
                variant="flat"
                :color="companionColour(companion)"
                :prepend-icon="companion.running ? 'mdi-check-circle' : 'mdi-stop-circle'"
              >
                {{ companionLabel(companion) }}
              </v-chip>
              <!-- Its logs, in the same viewer as the main container's. This
                   is the row's reason for existing: a broker that cannot
                   reach its Zookeeper says so in the Zookeeper's log. -->
              <!-- Named for a reader who cannot see which row it is in: on a
                   service with two companions, "Logs" twice is two buttons
                   with the same name and different jobs. -->
              <v-btn
                size="x-small"
                variant="text"
                prepend-icon="mdi-text-box-outline"
                :aria-label="t('servicesView.companionLogs', { name: companion.name })"
                :disabled="!companion.built"
                @click="openCompanionLogs(companion)"
              >
                {{ t('logs.title') }}
              </v-btn>
            </div>
            <v-chip size="small" variant="tonal" color="primary" class="path-chip">
              <v-icon start size="small">mdi-docker</v-icon>{{ companion.containerName }}
            </v-chip>
            <span class="text-caption text-medium-emphasis mono">{{ companion.image }}</span>
          </div>
        </div>
      </template>

      <!-- Dependencies -------------------------------------------------- -->
      <div class="sheet-group">{{ t('servicesView.dependencies') }}</div>

      <!-- The web UI modelled dependencies for three of twenty services and
           referenced one that does not exist, so admin UIs could be started
           against nothing. -->
      <div
        v-if="!service.required.length && !service.optional.length"
        class="text-caption text-medium-emphasis"
      >
        {{ t('servicesView.noDependencies') }}
      </div>

      <!-- Every declared dependency, answered or not.
           The unanswered one used to be dropped before it reached this
           template, so Kibana with no Elasticsearch installed rendered "No
           dependencies" — which is the opposite of true, in exactly the state
           somebody opens this panel to diagnose. What the row says now is the
           three-way answer: nothing provides it, something does and is
           stopped, or it is running. -->
      <div
        v-for="dep in [...service.required, ...service.optional]"
        :key="`${dep.capability}:${dep.service ?? ''}`"
        class="row"
      >
        <span class="row-key">
          {{ dep.required ? t('servicesView.required') : t('servicesView.optional') }}
        </span>
        <v-chip size="small" label :color="dependencyColour(dep)">
          <v-icon start size="small">{{ dependencyIcon(dep) }}</v-icon>
          {{ dep.provider ?? dep.service ?? dep.capability }}
        </v-chip>
        <!-- The capability, when the row is not already named by it. It is
             what the manifest actually asks for, and it is the reason MariaDB
             can answer a package that names no service at all. -->
        <span v-if="dep.provider || dep.service" class="text-caption text-medium-emphasis">
          {{ dep.capability }}
        </span>
        <span class="text-caption" :class="`text-${dependencyColour(dep)}`">
          {{ dependencyState(dep) }}
        </span>
      </div>
    </template>

    <template #footer>
      <v-btn
        color="primary"
        variant="flat"
        prepend-icon="mdi-console"
        :disabled="!service?.running"
        @click="openTerminal(service)"
      >
        {{ t('detail.externalTerminal') }}
      </v-btn>
    </template>
  </SideSheet>
</template>

<style scoped>
.row {
  display: flex;
  align-items: center;
  gap: 8px;
  padding: 3px 0;
  font-size: 0.8rem;
}

.row-key {
  opacity: 0.65;
  min-width: 108px;
  flex-shrink: 0;
}

.credential {
  display: flex;
  align-items: center;
  gap: 8px;
  min-height: 30px;
  font-size: 0.8rem;
}

.endpoint {
  margin-bottom: 8px;
}

.endpoint-head {
  display: flex;
  align-items: center;
  font-size: 0.75rem;
}

.endpoint-row {
  display: flex;
  align-items: center;
  gap: 4px;
}

/* A URI with a database name and a query on the end runs past the sheet in a
   narrow window; it wraps rather than scrolling sideways, because the part that
   would be cut off is the part that is easy to get wrong. */
.endpoint-uri {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
  font-weight: 600;
  word-break: break-all;
  flex: 1 1 auto;
  user-select: all;
}

.credential-key {
  min-width: 0;
}

/* `.mono` is declared in settings-panes.css under `.settings-scroll`, which
   this sheet is not inside — so the uses of it here (a snapshot name, the
   dump's progress line, and now the image reference) have been rendering in
   the body font. Declared locally rather than widened there: that file's own
   comment says `.mono` is a name any page might reuse, which is exactly why it
   is scoped and why this is a copy rather than a promotion. */
.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  overflow-wrap: anywhere;
}

.credential-value {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 12px;
  font-weight: 600;
  word-break: break-all;
}

/* A bind-mount source is an absolute host path; without this it runs out of the
   sheet. */
.path-chip {
  max-width: 100%;
  height: auto;
  min-height: 24px;
}

.path-chip :deep(.v-chip__content) {
  white-space: normal;
  word-break: break-all;
  padding: 2px 0;
}
</style>
