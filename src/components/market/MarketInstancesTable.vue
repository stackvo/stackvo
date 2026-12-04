<script setup>
import { computed } from 'vue';
import { useI18n } from 'vue-i18n';
import { useInventoryStore } from '@/stores/inventory';
import { useOpener } from '@/composables/useOpener';
import SettingsGroup from '@/components/SettingsGroup.vue';

/**
 * The instances column of the Market page: every instance this workspace runs,
 * with its container's state and every act on it.
 *
 * The acts go to `useMarket`; the two that open a sheet the page owns — the
 * service detail and the instance settings — are events.
 */
defineProps({
  /** `useMarket()`, owned by the page. */
  market: { type: Object, required: true },
});
const emit = defineEmits(['detail', 'settings']);

const { t } = useI18n();
const { openInBrowser } = useOpener();

/**
 * The Services page's rows, so the detail sheet can be opened from here too.
 *
 * Not a second source of truth: in a workspace on the market model
 * `services_list` walks the same instance table `instance_list` does, and the
 * two agree on `id` because both take it from the row.
 */
const inventory = useInventoryStore();

const serviceFor = (instance) => inventory.services.find((s) => s.id === instance.id) ?? null;

/**
 * Is the container up, and what is it reached at.
 *
 * Both come from the services list rather than from the instance row, because
 * neither is a property of the instance: `enabled` says it *should* be running
 * and these say whether it *is* — the difference a restart loop lives in. The
 * row answers null while that list is still loading, which reads as "no button
 * yet" rather than as "stopped".
 */
const runningOf = (instance) => serviceFor(instance)?.running ?? false;
const domainOf = (instance) => serviceFor(instance)?.url ?? null;

/**
 * The health verdict for a running instance, or null.
 *
 * Null in three cases that are all the same thing here — the container is
 * stopped, its image declares no healthcheck, or the services list has not
 * answered yet — and the row shows nothing beside the switch in all of them.
 * A container that is up and failing its own check is the one case worth an
 * extra glyph, and until now the table said "ON" and stopped there.
 */
const HEALTH_DOT = {
  healthy: { color: 'success', icon: 'mdi-heart-pulse' },
  unhealthy: { color: 'error', icon: 'mdi-heart-broken' },
  starting: { color: 'warning', icon: 'mdi-timer-sand' },
};

/**
 * Instance id → its health dot, computed once per services reload rather than
 * per cell: the row needs the colour, the glyph and the tooltip, and three
 * lookups through `serviceFor` to draw one icon is three linear scans of the
 * services array for every row on the page.
 */
const healthDots = computed(() => {
  const out = {};
  for (const service of inventory.services) {
    const dot = service.running ? HEALTH_DOT[service.health] : null;
    if (dot) out[service.id] = { ...dot, label: t(`servicesView.health.${service.health}`) };
  }
  return out;
});
</script>

<template>
  <SettingsGroup
    help="page-market-instances"
    icon="mdi-cube-outline"
    :title="t('marketView.instances')"
    :description="t('marketView.instancesDesc')"
  >
    <template #append>
      <v-chip v-if="market.anyInstalled.value" size="small" variant="tonal">
        {{ market.instances.value.length }}
      </v-chip>
    </template>

    <v-empty-state
      v-if="!market.anyInstalled.value"
      icon="mdi-cube-outline"
      :title="t('marketView.noInstances')"
      :text="t('marketView.noInstancesBody')"
    />

    <!-- Eight columns in half a window. Scrolling sideways inside the
       panel is the honest answer: the alternative is Vuetify's table
       shrinking every cell until the container names and the domains
       are ellipses, which loses exactly the two things somebody came
       to this row to read.

       `hover` because eight columns is a long way for an eye to
       travel and the row is the only thing tying the container name
       at one end to the Remove button at the other.

       No `fixed-header`, and that is the whole reason the heading row
       can be transparent. A sticky header needs something opaque
       behind it or the rows slide visibly under it — so it is one or
       the other, and this is the one that was asked for. -->
    <v-table v-else hover density="compact" class="instances-table">
      <thead>
        <tr>
          <th>{{ t('marketView.colInstance') }}</th>
          <th>{{ t('marketView.colContainer') }}</th>
          <th class="text-center">{{ t('marketView.colStopStart') }}</th>
          <th class="text-center">{{ t('marketView.colRestart') }}</th>
          <th class="text-center">{{ t('marketView.colOpen') }}</th>
          <th class="text-center">{{ t('marketView.colStatus') }}</th>
          <th></th>
        </tr>
      </thead>
      <tbody>
        <tr v-for="instance in market.instances.value" :key="instance.id">
          <td>
            <span class="font-mono">{{ instance.id }}</span>
            <!-- The one that answers to the pre-package name, so every
         project's DB_HOST=stackvo-mysql still reaches something. -->
            <v-chip v-if="instance.primary" size="x-small" color="primary" class="ml-2">
              {{ t('marketView.primary') }}
            </v-chip>
            <v-chip v-if="!instance.packagePresent" size="x-small" color="error" class="ml-2">
              {{ t('marketView.packageMissing') }}
            </v-chip>
          </td>
          <td class="font-mono text-caption">{{ instance.container }}</td>
          <!-- The ports are not here any more. They were the widest
             column in a table that already scrolled sideways — a
             service with two of them, RabbitMQ's broker and its
             management UI, printed `amqp: 5672 · management: 15672`
             into every row — and they are read once, when something
             is being connected to, rather than scanned down the
             column. The ⓘ at the end of the row opens the sheet that
             has them, next to the connection string they belong
             with. -->
          <!-- Stop and start the container, which is a different act
             from the On/Off beside it: this one leaves the instance
             enabled and the compose file alone. Start only offers
             itself for an enabled instance — starting a disabled one
             would bring up a container the next generate writes out
             again. -->
          <td class="text-center">
            <v-btn
              v-if="runningOf(instance)"
              block
              size="small"
              color="error"
              variant="tonal"
              :aria-label="t('marketView.stop')"
              :loading="market.working.value === instance.id"
              @click="market.stop(instance.id)"
            >
              <v-icon>mdi-stop</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.stop') }}
              </v-tooltip>
            </v-btn>
            <v-btn
              v-else-if="instance.enabled"
              block
              size="small"
              color="success"
              variant="tonal"
              :aria-label="t('marketView.start')"
              :loading="market.working.value === instance.id"
              @click="market.start(instance.id)"
            >
              <v-icon>mdi-play</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.start') }}
              </v-tooltip>
            </v-btn>
          </td>

          <td class="text-center">
            <v-btn
              v-if="runningOf(instance)"
              block
              size="small"
              color="warning"
              variant="tonal"
              :aria-label="t('marketView.restart')"
              :loading="market.working.value === instance.id"
              @click="market.restart(instance.id)"
            >
              <v-icon>mdi-restart</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.restart') }}
              </v-tooltip>
            </v-btn>
          </td>

          <!-- Only for an instance that has a domain *and* is running:
             a link to a container that is not there is a browser tab
             showing Traefik's 404. -->
          <td class="text-center">
            <v-btn
              v-if="domainOf(instance) && runningOf(instance)"
              block
              size="small"
              color="primary"
              variant="tonal"
              :aria-label="t('marketView.colOpen')"
              @click="openInBrowser(`https://${domainOf(instance)}`)"
            >
              <v-icon>mdi-open-in-new</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ domainOf(instance) }}
              </v-tooltip>
            </v-btn>
          </td>

          <!-- On and off, which is not installed and removed. Neither
             deletes anything: the volume outlives both, and the word
             on the destructive button is Remove. That is also why
             this asks nothing before switching off, where the
             Services page opens a dialog: the command it calls there
             deletes the volume and the image, and this one does not
            . -->
          <td class="text-center text-no-wrap">
            <!-- Beside the switch rather than instead of it: ON/OFF is
               a decision the user made and health is what the
               container is doing about it, and a healthy service
               somebody has switched off is a real state. Only ever
               shown for a running container — see `healthDots`.

               The tooltip hangs off the span, not off the icon.
               `v-icon` reads its `icon` prop only while its default
               slot is empty, exactly as `v-btn` does, so a tooltip
               placed inside it would render an invisible glyph with
               a working tooltip — the failure `button-icons.spec.js`
               exists for, in the one component it does not check. -->
            <span v-if="healthDots[instance.id]">
              <v-icon
                size="small"
                class="mr-1"
                :color="healthDots[instance.id].color"
                :icon="healthDots[instance.id].icon"
              />
              <v-tooltip activator="parent" location="top">
                {{ healthDots[instance.id].label }}
              </v-tooltip>
            </span>
            <!-- The word is in the tooltip, like every other button in
               this row. "ENABLED" and "DISABLED" printed into the
               cell made this the one column whose width was set by a
               translation, and the glyph and the colour already say
               which state it is in — the text was the same fact a
               third time.

               The label still says the *state*, not the action, and
               that is deliberate: this button reads "on" and turns it
               off, which is how a toggle works, and a tooltip reading
               "Disable" over a green tick would be a button that
               disagrees with itself. -->
            <v-btn
              v-if="instance.enabled"
              icon
              size="small"
              color="success"
              variant="tonal"
              :aria-label="t('marketView.enabled')"
              :loading="market.working.value === instance.id"
              @click="market.disable(instance.id)"
            >
              <v-icon>mdi-check-circle</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.enabled') }}
              </v-tooltip>
            </v-btn>
            <!-- The span carries the tooltip: a disabled button emits
               no pointer events, and a package whose files have gone
               is exactly when somebody wants to know what the greyed
               button would have done. -->
            <span v-else>
              <v-btn
                icon
                size="small"
                color="grey"
                variant="tonal"
                :disabled="!instance.packagePresent"
                :aria-label="t('marketView.disabled')"
                :loading="market.working.value === instance.id"
                @click="market.enable(instance.id)"
              >
                <v-icon>mdi-power</v-icon>
              </v-btn>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.disabled') }}
              </v-tooltip>
            </span>
          </td>
          <!-- Icons with the label in a tooltip. Four labelled buttons
             wrapped onto three lines in a five-column table; as
             glyphs they are one row. `icon` is a bare flag and the
             glyph goes in the slot — see the note on the version
             table above for why the prop form would render blank. -->
          <td class="text-right text-no-wrap">
            <!-- The same sheet the Services page opens, on the same
         row: connection string, ports, credentials, dumps and logs.
         Disabled until the services list has answered, because the
         sheet reads a row from it and there is nothing to open
         before then. -->
            <span>
              <v-btn
                icon
                size="small"
                variant="text"
                :disabled="!serviceFor(instance)"
                :aria-label="t('marketView.detail')"
                @click="emit('detail', serviceFor(instance))"
              >
                <v-icon>mdi-information-outline</v-icon>
              </v-btn>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.detail') }}
              </v-tooltip>
            </span>
            <!-- The settings are the manifest's, so the button is only
         enabled while the manifest is: a package whose files have
         gone has nothing to declare, and an empty form would read as
         a service with nothing to configure. The span carries the
         tooltip because a disabled button emits no pointer events. -->
            <span>
              <v-btn
                icon
                size="small"
                variant="text"
                :disabled="!instance.packagePresent"
                :aria-label="t('marketView.instanceSettings')"
                @click="emit('settings', instance)"
              >
                <v-icon>mdi-cog-outline</v-icon>
              </v-btn>
              <v-tooltip activator="parent" location="top">
                {{
                  instance.packagePresent
                    ? t('marketView.instanceSettings')
                    : t('marketView.packageMissing')
                }}
              </v-tooltip>
            </span>
            <v-btn
              v-if="!instance.primary"
              icon
              size="small"
              variant="text"
              :aria-label="t('marketView.makePrimary')"
              :loading="market.working.value === instance.id"
              @click="market.promote(instance.id)"
            >
              <v-icon>mdi-star-outline</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.makePrimary') }}
              </v-tooltip>
            </v-btn>
            <v-btn
              icon
              size="small"
              variant="text"
              :aria-label="t('marketView.removeInstance')"
              :loading="market.working.value === instance.id"
              @click="market.remove(instance.id)"
            >
              <v-icon>mdi-delete-outline</v-icon>
              <v-tooltip activator="parent" location="top">
                {{ t('marketView.removeInstance') }}
              </v-tooltip>
            </v-btn>
          </td>
        </tr>
      </tbody>
    </v-table>
  </SettingsGroup>
</template>

<style scoped>
/* The instance table is wider than half a window, so it scrolls inside its own
   panel rather than pushing the page sideways. `min-width` on the table is what
   makes the scroll happen at all: without it the table takes the container's
   width and squeezes the cells instead. */
.instances-table {
  overflow-x: auto;
}
.instances-table :deep(table) {
  min-width: 720px;
}

/* One row, one line — the table already has somewhere for the width to go.
   `stackvo-mongo-express-1-0-2` broke across two lines, the instance beside it
   dropped its chip onto a second, and three column headings wrapped as well,
   so rows stood at three different heights and the eye lost the row it was
   reading. The panel scrolls sideways by design; making the cells take the
   width they need is what gives it something to scroll. */
.instances-table :deep(th),
.instances-table :deep(td) {
  white-space: nowrap;
}

/* The table scrolls through its own wrapper rather than through a box around
   it, so the horizontal and vertical scroll are the same box. */
.instances-table {
  display: flex;
  flex-direction: column;
  min-height: 0;
  /* Vuetify paints `.v-table` with `rgb(var(--v-theme-surface))`, which inside
     a card that has its own tint reads as a lighter panel floating in it.
     `VTable` has no `bg-color` prop — that is `VList`, which is why the tree
     beside it can ask in markup and this cannot. */
  background: transparent;
}
.instances-table :deep(.v-table__wrapper) {
  min-height: 0;
  overflow: auto;
}
/* Including the heading row. It scrolls with the rows, so there is nothing for
   it to hide and nothing it needs to be opaque for. */
.instances-table :deep(thead th) {
  background: transparent;
}

/* Side by side (see the page's own rule at the same width), the card is as
   tall as the row and this is the one thing in it that grows. */
@media (min-width: 1281px) {
  .instances-table {
    flex: 1 1 auto;
    min-height: 0;
    max-height: none;
  }
}

.font-mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  overflow-wrap: anywhere;
}
</style>
