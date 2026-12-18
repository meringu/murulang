// Runs compiled programs away from the page, so that one that never finishes can be stopped.

let exports;

const jobs = {
  load({ module }) {
    exports = new WebAssembly.Instance(module).exports;
  },

  /** Colours rows `first`, `first + every`, ... of a square picture. */
  rows({ name, before, after, size, first, every }) {
    const f = before.length ? exports[name].bind(null, ...before) : exports[name];
    const [time, mx, my] = after;
    const out = new Uint32Array(Math.ceil((size - first) / every) * size);
    let i = 0;
    for (let row = first; row < size; row += every) {
      const y = (row + 0.5) / size;
      for (let column = 0; column < size; column++) {
        const c = f((column + 0.5) / size, y, time, mx, my);
        // 0xRRGGBB, to the byte order that canvases use
        out[i++] = 0xff000000 | ((c & 255) << 16) | (c & 0xff00) | ((c >> 16) & 255);
      }
    }
    return out;
  },

  /** Moves a game forwards. */
  step({ state, keys, times }) {
    for (let i = 0; i < times; i++) state = flat(exports.step(...state, keys));
    return state;
  },

  call({ name, args }) {
    const start = performance.now();
    const value = flat(exports[name](...args));
    return { value, took: performance.now() - start };
  },

  sound({ from, count, rate }) {
    const out = new Float32Array(count);
    for (let i = 0; i < count; i++) {
      const v = exports.sound((from + i) / rate);
      out[i] = v > 1 ? 1 : v > -1 ? v : v <= -1 ? -1 : 0; // NaN becomes silence
    }
    return out;
  },
};

const flat = (v) => (Array.isArray(v) ? v : [v]);

function explain(e) {
  if (e instanceof RangeError) return 'The recursion went too deep and ran out of stack. A call that is the last thing a function does has no limit.';
  if (/divide by zero/.test(e.message)) return 'The program divided a whole number by zero.';
  if (/divide result|unrepresentable|overflow/.test(e.message)) return 'A whole-number division gave a result that doesn’t fit.';
  return `The program stopped: ${e.message}`;
}

onmessage = ({ data }) => {
  try {
    const result = jobs[data.job](data);
    postMessage({ id: data.id, result }, result?.buffer ? [result.buffer] : []);
  } catch (e) {
    postMessage({ id: data.id, error: explain(e) });
  }
};
