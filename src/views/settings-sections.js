/**
 * The Settings page's sections: which panes exist, how they are grouped, and
 * what each is called. Static data, so it lives beside the view rather than in
 * its `<script setup>`.
 */

/**
 * The panes, listed once.
 *
 * A side rail rather than a tab strip: five entries with icons and full names
 * do not fit a toolbar without truncating or scrolling, and a settings page is
 * navigated by name — you come here looking for "the .env file", not for the
 * fourth tab. The list also has room to grow, which a tab strip does not.
 */
/**
 * The panes, in four groups.
 *
 * Thirteen entries in one column was a list of everything the app can be told,
 * with no signal about which of them belong together — appearance sat beside
 * the Docker engine, and the two panes that both configure the stack were
 * separated by five that do not. The grouping is the answer to "where would I
 * look for this", which is a different question from "what does this do".
 *
 * The order inside each group is deliberate: the thing you set first comes
 * first. A workspace has to exist before it has a domain, and a domain before
 * a certificate covers it.
 */
export const SECTION_GROUPS = [
  { key: 'app', label: 'settings.groups.app' },
  { key: 'workspace', label: 'settings.groups.workspace' },
  { key: 'stack', label: 'settings.groups.stack' },
  { key: 'help', label: 'settings.groups.help' },
];

export const SECTIONS = [
  {
    key: 'appearance',
    group: 'app',
    icon: 'mdi-palette-outline',
    label: 'settings.appearance',
    desc: 'settings.appearanceSectionDesc',
  },
  {
    key: 'localisation',
    group: 'app',
    icon: 'mdi-translate',
    label: 'settings.localisation',
    desc: 'settings.localisationDesc',
  },
  {
    key: 'preferences',
    group: 'app',
    icon: 'mdi-tune',
    label: 'settings.preferences',
    desc: 'settings.preferencesDesc',
  },
  {
    // The folder, the compose verbs and the preset were three panes for one
    // subject: this stack, where it lives, how it is run, and how it is handed
    // to somebody else. They were also three places to look before finding the
    // button you wanted.
    key: 'workspace',
    group: 'workspace',
    icon: 'mdi-folder-cog',
    label: 'settings.workspaceAndControl',
    desc: 'settings.workspaceAndControlDesc',
  },
  // Addressing and the certificate that covers it are one subject read twice:
  // the HTTPS switch is here, and what it needs issued is next.
  {
    key: 'domain',
    group: 'workspace',
    icon: 'mdi-web',
    label: 'settings.shape.title',
    desc: 'settings.shape.sectionDesc',
  },
  {
    key: 'certificates',
    group: 'workspace',
    icon: 'mdi-certificate-outline',
    label: 'settings.certificates',
    desc: 'settings.certificatesDesc',
  },
  {
    key: 'servers',
    group: 'stack',
    icon: 'mdi-web-box',
    label: 'settings.servers.title',
    desc: 'settings.servers.desc',
  },
  // There is no Services pane beside this one any more, and its absence is the
  // point. What a service is configured with belongs to an instance — a
  // manifest's settings, written to `instances.json` — and an instance is
  // created on the Market page, so its form opens from the row that made it.
  // The pane this replaced edited `SERVICE_<ID>_*` keys in `.env`, which names
  // a service two versions of can be running.
  {
    key: 'catalogue',
    group: 'stack',
    icon: 'mdi-storefront-outline',
    label: 'catalogueSettings.title',
    desc: 'catalogueSettings.desc',
  },
  // Runtime versions and the PHP build were two panes answering one question:
  // what does a new project start with. Split, the answer for Python lived in
  // a different place from the answer for PHP.
  {
    key: 'php',
    group: 'stack',
    icon: 'mdi-tune-vertical',
    label: 'settings.defaults.title',
    desc: 'settings.defaults.desc',
  },
  // Beside the certificate rather than under 'stack': both answer "what does
  // this workspace hold that somebody else must not have", and a credential is
  // not a setting of the stack in the way a port or a version is.
  {
    key: 'secrets',
    group: 'workspace',
    icon: 'mdi-key-chain-variant',
    label: 'settings.secrets.title',
    desc: 'settings.secrets.description',
  },
  // With the app's own settings rather than under 'help': this is a way *in*
  // to the app, like the tray and the window, not a thing to consult when
  // something is wrong.
  {
    key: 'agents',
    group: 'app',
    icon: 'mdi-robot-outline',
    label: 'settings.agents.title',
    desc: 'settings.agents.sectionDesc',
  },
  // Beside the assistants rather than under 'help', and for the same reason:
  // both are ways *in* to this app. The loopback API serves the read-only half
  // of the same tool table the MCP server does, so a person who found one
  // should find the other.
  {
    key: 'localApi',
    group: 'app',
    icon: 'mdi-lan-connect',
    label: 'settings.localApi.title',
    desc: 'settings.localApi.sectionDesc',
  },
  // The third way *in*, and the one the other two depend on: `stackvo-mcp` is
  // what the assistants pane registers and `stackvo` is what a terminal runs,
  // and until this pane existed nothing put either where anything could find
  // it. Host tools are on the same page because they are the same question
  // asked of the machine rather than of this app.
  {
    key: 'tooling',
    group: 'app',
    icon: 'mdi-toolbox-outline',
    label: 'settings.tooling.title',
    desc: 'settings.tooling.sectionDesc',
  },
  // Beside the host tools rather than in the stack group: a machine-wide
  // command file is a fact about this installation, and it applies to every
  // workspace project rather than configuring any one of them.
  {
    key: 'machineCommands',
    group: 'app',
    icon: 'mdi-console-line',
    label: 'settings.machineCommands.title',
    desc: 'settings.machineCommands.sectionDesc',
  },
  {
    key: 'doctor',
    group: 'help',
    icon: 'mdi-stethoscope',
    label: 'doctor.title',
    desc: 'doctor.sectionDesc',
  },
  {
    // Beside the doctor rather than in the stack group: both answer a question
    // about this machine rather than configuring it, and the doctor says what
    // is wrong now while this says what was done before.
    key: 'audit',
    group: 'help',
    icon: 'mdi-clipboard-text-clock-outline',
    label: 'audit.title',
    desc: 'audit.sectionDesc',
  },
  {
    key: 'about',
    group: 'help',
    icon: 'mdi-information',
    label: 'settings.about',
    desc: 'settings.aboutDesc',
  },
];
