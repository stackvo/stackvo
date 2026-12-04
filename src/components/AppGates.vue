<script setup>
import { useAppStore } from '@/stores/app';
import RequirementsGate from '@/components/RequirementsGate.vue';
import BootstrapGate from '@/components/BootstrapGate.vue';
import WelcomeTour from '@/components/WelcomeTour.vue';
import CatalogueGate from '@/components/CatalogueGate.vue';
import MigrationGate from '@/components/MigrationGate.vue';

/**
 * The content area's one question: is a full-window screen in front of the
 * app, and which. Decided by `useShellGates`, in the shell; this renders the
 * answer, and the app itself (the default slot) when there is none.
 */
defineProps({
  gated: { type: Boolean, default: false },
  needsCatalogue: { type: Boolean, default: false },
  needsMigration: { type: Boolean, default: false },
  needsBootstrap: { type: Boolean, default: false },
  needsTour: { type: Boolean, default: false },
});

const emit = defineEmits(['finish']);

const app = useAppStore();
</script>

<template>
  <div v-if="app.booting" class="d-flex justify-center py-16">
    <v-progress-circular indeterminate color="primary" />
  </div>

  <!-- Every prerequisite, not just the desktop-only one.
       The web UI ran inside the checkout it managed and beside the daemon it
       drove, so it could assume both; a desktop app can assume neither, nor a
       compose plugin new enough for profiles, nor the network its own
       generator declares external. -->
  <RequirementsGate v-else-if="gated" />

  <!-- Nothing is embedded, so a machine that has never fetched has no
       catalogue rather than an empty one — and "no internet" and "no catalogue
       here yet" get different sentences, because only the second one has an
       offline bundle as its answer. Skippable: without services this is still
       a proxy, a CA and a project runner. -->
  <CatalogueGate
    v-else-if="needsCatalogue"
    @done="emit('finish', 'catalogue')"
    @skip="emit('finish', 'catalogue')"
  />

  <!-- The `.env` branch of the renderer is gone, so a workspace that still
       keeps its services there cannot build a stack at all — this is a wall
       where the catalogue screen is a door. Leaving it opens the app with no
       services; what it does not do is bring the old stack back. -->
  <MigrationGate
    v-else-if="needsMigration"
    @done="emit('finish', 'migration')"
    @skip="emit('finish', 'migration')"
  />

  <!-- Passing the checks is not the same as being set up. On the first launch
       the compose files have never been written and nothing is running, so the
       dashboard would open behind a proxy that is not there. This does that
       once, in front of the person waiting. -->
  <BootstrapGate v-else-if="needsBootstrap" @done="emit('finish', 'bootstrap')" />

  <WelcomeTour v-else-if="needsTour" @done="emit('finish', 'tour')" />

  <slot v-else />
</template>
