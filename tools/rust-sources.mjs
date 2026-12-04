/**
 * The crate's modules as `[{ file, text }]`, for the checks that read Rust as
 * text — `validate-contracts.mjs` suite H and `tests/contract-fields.spec.js`.
 *
 * One entry per module under `src-tauri/src/`, named by its file. The command
 * layer is the exception that makes this a function rather than a
 * `readdirSync`: it was `commands.rs` and is now the directory `commands/`, one
 * Rust module split into files. A flat listing skips the directory without
 * failing, and every command disappears from the check while it reports a
 * clean tree. So the files of `commands/` are joined into one entry named
 * `commands.rs` — the name `contract-fields.mjs` resolves `commands::Name` and
 * a bare name inside the layer against, as it did when the layer was a file.
 */

import { readFileSync, readdirSync, existsSync, statSync } from 'node:fs';
import { join } from 'node:path';

export function rustSources(dir) {
  const read = (file) => readFileSync(join(dir, file), 'utf8');
  const sources = readdirSync(dir)
    .filter((file) => file.endsWith('.rs') && statSync(join(dir, file)).isFile())
    .sort()
    .map((file) => ({ file, text: read(file) }));

  const layer = join(dir, 'commands');
  if (existsSync(layer) && statSync(layer).isDirectory()) {
    const files = readdirSync(layer)
      .filter((file) => file.endsWith('.rs'))
      .sort((a, b) => (a === 'mod.rs' ? -1 : b === 'mod.rs' ? 1 : a.localeCompare(b)));
    const text = files.map((file) => read(join('commands', file))).join('\n');
    sources.push({ file: 'commands.rs', text });
  }
  return sources;
}
