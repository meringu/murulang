// Compiles programs, and finds what there is to run in them.

import { HOSTS } from './browser.js';
import { compile } from './compiler.js';

/** The parts of a type. */
export const flatten = (type) => (Array.isArray(type) ? type.flatMap(flatten) : [type]);
const plain = (type) => flatten(type).every((t) => ['i32', 'i64', 'f32', 'f64', 'bool'].includes(t));
/** Whether a result can be written out */
export const shown = (type) => flatten(type).every((t) => t === 'bytes' || plain(t));

export async function prepare(source) {
  const compiled = await compile(source);
  if (!compiled.ok) return compiled;
  const { exports, needs, wasm } = compiled;
  const find = (name) => exports.find((e) => e.name === name);
  return {
    ...compiled,
    module: await WebAssembly.compile(wasm),
    command: Boolean(find('main!')),
    main: find('main'),
    calls: exports.filter((e) => e.name !== 'main' && !e.name.endsWith('!') && plain(e.params ?? []) && shown(e.result)),
    /** Something from a host that isn't here. */
    missing: needs.find(([host]) => !HOSTS.includes(host)),
  };
}
