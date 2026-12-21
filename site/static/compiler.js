// The compiler, itself a WebAssembly module. See crates/web/src/lib.rs for its interface.

const module = WebAssembly.compileStreaming(fetch('/compiler.wasm'));
const files = fetch('/examples.json').then((r) => r.json());
let compiler;

/** Puts text in the compiler's memory, and gives it to one of its functions. */
function give(c, name, source) {
  const text = new TextEncoder().encode(source);
  const room = c.alloc(text.length);
  new Uint8Array(c.memory.buffer, room, text.length).set(text);
  return c[name](room, text.length);
}

async function ready() {
  if (!compiler) {
    const all = Object.entries(await files);
    const { exports } = await WebAssembly.instantiate(await module, {});
    for (const [name, text] of all) give(exports, 'library', `${name}.muru\0${text}`);
    compiler = exports;
  }
  return compiler;
}

async function call(name, source) {
  const c = await ready();
  let at;
  try {
    at = give(c, name, source);
  } catch (e) {
    compiler = undefined; // its memory can't be trusted after a crash
    throw e;
  }
  const length = new DataView(c.memory.buffer).getUint32(at, true);
  const bytes = new Uint8Array(c.memory.buffer, at + 4, length).slice();
  c.release(at);
  return bytes;
}

const read = (bytes) => new TextDecoder().decode(bytes);

export async function compile(source) {
  await ready();
  const start = performance.now();
  let bytes;
  try {
    bytes = await call('compile', source);
  } catch {
    const message = 'this program is too deeply nested for the compiler';
    return { ok: false, diagnostics: [{ message, help: null, warning: false, start: 0, end: 0, line: 1 }] };
  }
  const took = performance.now() - start;
  const split = 4 + new DataView(bytes.buffer).getUint32(0, true);
  return { ...JSON.parse(read(bytes.subarray(4, split))), wasm: bytes.slice(split), took };
}

export const highlight = async (source) => read(await call('highlight', source));

/** The examples, by name. Programs can import them. */
export const examples = files;

/** Every name in the program: [start, end, 'name : type', description or null]. */
export const names = (source) => call('names', source).then((b) => JSON.parse(read(b)), () => []);
