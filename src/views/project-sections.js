/**
 * The project page's sections: the rail's entries, in rail order, and which
 * runtimes each applies to. Static data, so it lives beside the view rather
 * than in its `<script setup>` — the same shape as `settings-sections.js`.
 *
 * `when` answers for a runtime; a section without one applies to every
 * project.
 */

const PHP_OR_NODE = (runtime) => runtime === 'php' || runtime === 'node';

export const SECTIONS = [
  { key: 'indicator', icon: 'mdi-chart-line', label: 'projectDetail.indicator' },
  // What the project *is*: its settings, the manifest they are written to, and
  // the Dockerfile they produce. Three views of one subject that were three
  // tabs, so seeing what a setting did meant leaving the page you set it on.
  { key: 'configuration', icon: 'mdi-folder-cog', label: 'projectDetail.configuration' },
  // What is running: the container's own facts and the addresses that reach
  // it. About the process, not the project.
  { key: 'container', icon: 'mdi-docker', label: 'projectDetail.container' },
  // The processes beside the web container: the long-running workers and the
  // jobs on a timer. They were panes at the bottom of Container, which is
  // where a reader scrolled past them — and "did my job run?" is a question
  // people arrive at the page already asking, not one they discover.
  { key: 'jobs', icon: 'mdi-cog-sync-outline', label: 'projectDetail.jobs' },
  // A shell, and the REPL under it. Its own entry because it is the one place
  // on this page you go to *do* something rather than to read something, and
  // it was at the bottom of a tab about the container. Opening the session is
  // still a button: arriving somewhere is not the same act as asking for a
  // shell, and one that opened itself would reopen itself on every visit.
  { key: 'shell', icon: 'mdi-console', label: 'terminal.title' },
  // A section rather than a dialog over the page: logs are something you read
  // while looking at the rest, and a modal on top of a detail page hides the
  // thing it is about.
  { key: 'logs', icon: 'mdi-text-box-outline', label: 'logs.title' },
  // Xdebug, its profiler and the dump catcher. The first two are one extension
  // in two modes and were never two decisions; the third is where the output
  // lands. PHP only.
  {
    key: 'debug',
    icon: 'mdi-bug-outline',
    label: 'projectDetail.debug',
    when: (runtime) => runtime === 'php',
  },
  // Settings that reach the container through a compose overlay this app
  // layers rather than through the manifest: php.ini for PHP, the dev server
  // for Node. A project is one or the other, so the tab is whichever applies.
  // The runtime pane holds php.ini or the dev server; a Go project has
  // neither, and an empty tab is a promise the page cannot keep.
  {
    key: 'runtime',
    icon: 'mdi-tune',
    label: 'projectDetail.runtime',
    when: PHP_OR_NODE,
  },
  // The two artefacts here that leave the machine: an image to deploy, and a
  // devcontainer to commit. Together rather than in two tabs — both answer
  // "how does this project run somewhere that is not this laptop", and they
  // differ only in whether the answer is a registry or a git tree.
  { key: 'release', icon: 'mdi-package-variant-closed', label: 'release.title' },
  // The files this app writes into the repository for an assistant. Its own
  // entry rather than a pane inside Configuration, because those panes all
  // describe what the project *is* and these two describe what something else
  // is told about it — and because the rules are per project, so the project
  // page is where somebody looking for them looks first.
  { key: 'agent', icon: 'mdi-robot-outline', label: 'projectAgent.tab' },
];

/**
 * The panes a project of this runtime actually has.
 *
 * Xdebug is a PHP extension, so a node project has nothing to switch on.
 * Showing the pane and explaining that inside it would be an entry in the rail
 * whose only content is a reason it does not apply — the navigation itself
 * should carry that.
 *
 * @param {string | undefined} runtime
 */
export const sectionsFor = (runtime) => SECTIONS.filter((s) => !s.when || s.when(runtime));
