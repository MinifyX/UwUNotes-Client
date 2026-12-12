// UwUSuite-Design tokens → a GPUI Kit theme file for the native app.
//
//   node scripts/native-theme.mjs <UwUSuite-Design checkout> [out]
//
// Reads docs/v2/tokens/{primitives,semantic.light,semantic.dark}.json (the
// tokens the web package is built from) and writes one ThemeSet with a light
// and a dark theme. shortcut: lives here for the first cut; moves into the
// shared uwu-gpui crate in UwUSuite-Design once that exists.

import { readFileSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';

const [designDir, out = 'apps/native/assets/uwusuite-theme.json'] = process.argv.slice(2);
if (!designDir) throw new Error('usage: native-theme.mjs <UwUSuite-Design checkout> [out]');
const load = (name) => JSON.parse(readFileSync(join(designDir, 'docs/v2/tokens', name), 'utf8'));
const primitives = load('primitives.json');

function flatten(tree, prefix = '', into = {}) {
  for (const [key, value] of Object.entries(tree)) {
    if (key.startsWith('$')) continue;
    if (value && typeof value === 'object' && '$value' in value) into[prefix + key] = value.$value;
    else if (value && typeof value === 'object') flatten(value, `${prefix}${key}.`, into);
  }
  return into;
}

/** `{color.plum.50}` → its hex; `rgb(28 20 32 / 0.35)` → `#1c142059`. */
function resolve(value, tokens, depth = 0) {
  if (depth > 8) throw new Error(`alias loop at ${value}`);
  const alias = /^\{(.+)\}$/.exec(value);
  if (alias) {
    const target = tokens[alias[1]];
    if (target === undefined) throw new Error(`unknown token ${alias[1]}`);
    return resolve(target, tokens, depth + 1);
  }
  const rgb = /^rgba?\((\d+)[ ,]+(\d+)[ ,]+(\d+)(?:\s*[/,]\s*([\d.]+))?\)$/.exec(value);
  if (rgb) {
    const hex = (n) => Number(n).toString(16).padStart(2, '0');
    const alpha = rgb[4] === undefined ? '' : hex(Math.round(Number(rgb[4]) * 255));
    return `#${hex(rgb[1])}${hex(rgb[2])}${hex(rgb[3])}${alpha}`;
  }
  if (!/^#[0-9a-f]{3,8}$/i.test(value)) throw new Error(`not a colour: ${value}`);
  return value.toLowerCase();
}

function theme(mode) {
  const tokens = { ...flatten(primitives), ...flatten(load(`semantic.${mode}.json`)) };
  const c = (name) => resolve(tokens[`color.${name}`] ?? `{color.${name}}`, tokens);
  const colors = {
    background: c('surface'),
    foreground: c('ink'),
    border: c('border'),
    'input.border': c('border'),
    ring: c('focus-ring'),
    caret: c('accent-solid'),
    'selection.background': c('accent-tint-strong'),
    'accent.background': c('accent-tint'),
    'accent.foreground': c('accent-ink'),
    'primary.background': c('accent-solid'),
    'primary.hover.background': c('accent-solid-hover'),
    'primary.active.background': c('accent-solid-hover'),
    'primary.foreground': c('on-accent'),
    'secondary.background': c('elevated'),
    'secondary.hover.background': c('hairline'),
    'secondary.active.background': c('border'),
    'secondary.foreground': c('ink'),
    'muted.background': c('canvas'),
    'muted.foreground': c('muted'),
    'popover.background': c('surface'),
    'popover.foreground': c('ink'),
    'list.background': c('surface'),
    'list.hover.background': c('accent-tint'),
    'list.active.background': c('accent-tint-strong'),
    'list.active.border': c('accent'),
    'title_bar.background': c('canvas'),
    'title_bar.border': c('hairline'),
    'status_bar.background': c('canvas'),
    'status_bar.border': c('hairline'),
    'tab_bar.background': c('canvas'),
    'tab.background': c('canvas'),
    'tab.foreground': c('muted'),
    'tab.active.background': c('surface'),
    'tab.active.foreground': c('ink'),
    'scrollbar.thumb.background': c('faint'),
    'scrollbar.thumb.hover.background': c('control'),
    'window.border': c('border'),
    overlay: c('backdrop'),
    link: c('accent-ink'),
    'link.hover': c('accent-solid'),
    'link.active': c('accent-solid'),
    'danger.background': c('danger'),
    'danger.foreground': c('on-accent'),
    'success.background': c('success'),
    'success.foreground': c('on-accent'),
    'warning.background': c('warning'),
    'warning.foreground': c('on-accent'),
    'info.background': c('info'),
    'info.foreground': c('on-accent'),
  };
  return {
    name: `UwUSuite ${mode === 'light' ? 'Hell' : 'Dunkel'}`,
    mode,
    is_default: true,
    colors,
  };
}

const set = { name: 'UwUSuite', author: 'MinifyX', themes: [theme('light'), theme('dark')] };
writeFileSync(out, `${JSON.stringify(set, null, 2)}\n`);
console.log(`wrote ${out}`);
