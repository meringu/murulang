// Calls single functions of a program away from the page, so that one that never ends can be stopped.

import { explain, flat } from './browser.js';

let instance;

/** Results from WebAssembly, written as the type they belong to. */
function show(type, values) {
  if (Array.isArray(type)) return `(${type.map((t) => show(t, values)).join(', ')})`;
  if (type === 'bytes') {
    const [, at, length] = values.splice(0, 3);
    return JSON.stringify(new TextDecoder().decode(new Uint8Array(instance.exports.memory.buffer, at, length)));
  }
  const v = values.shift();
  if (type === 'bool') return v ? 'true' : 'false';
  // JavaScript drops the sign of -0.
  return Object.is(v, -0) ? '-0' : String(v);
}

const jobs = {
  load({ module }) {
    // Pure functions don't use what the rest of the program imports.
    const imports = {};
    for (const { module: host, name } of WebAssembly.Module.imports(module)) (imports[host] ??= {})[name] = () => 0;
    instance = new WebAssembly.Instance(module, imports);
  },
  call({ name, args, type }) {
    const start = performance.now();
    const values = flat(instance.exports[name](...args));
    const took = performance.now() - start;
    return { text: show(type, values), took };
  },
};

onmessage = ({ data }) => {
  try {
    postMessage({ id: data.id, result: jobs[data.job](data) });
  } catch (e) {
    postMessage({ id: data.id, error: explain(e) });
  }
};
