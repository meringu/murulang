// Runs compiled programs away from the page, so that one that never finishes can be stopped. The page starts a program
// in one of these. Others calculate the points of its picture, or its sound.

let instance;
let table;
/** What the program asked for while it ran: a picture, frames, a sound. */
let did;
let page; // the canvas that `box!` and the others draw on
let pen;
let state = [];

class Exit extends Error {
  constructor(code) {
    super(`The program ended with ${code}.`);
    this.code = code;
  }
}

// Text that the program prints goes to the page in larger parts.

const LIMIT = 1e6;
const decoders = {};
let waiting = [];
let printed = 0;
let sent = 0;

function print(stream, bytes) {
  printed += bytes.length;
  if (printed > LIMIT) throw new Error('it printed more than a million bytes, so it was stopped');
  const text = (decoders[stream] ??= new TextDecoder()).decode(bytes, { stream: true });
  if (waiting.at(-1)?.[0] === stream) waiting.at(-1)[1] += text;
  else waiting.push([stream, text]);
  if (performance.now() - sent > 50) flush();
}

function flush() {
  if (waiting.length) postMessage({ printed: waiting });
  waiting = [];
  sent = performance.now();
}

// What programs can ask for. Numbers that a WASI function gives back are its errors: 8 is a file that isn't open, 52 is
// something that isn't there.

const memory = () => new DataView(instance.exports.memory.buffer);
const bytes = (at, length) => new Uint8Array(instance.exports.memory.buffer, at, length);

const wasi = {
  fd_write(stream, parts, count, size) {
    if (stream !== 1 && stream !== 2) return 8;
    let total = 0;
    for (let i = 0; i < count; i++) {
      const [at, length] = [memory().getUint32(parts + i * 8, true), memory().getUint32(parts + i * 8 + 4, true)];
      print(stream, bytes(at, length));
      total += length;
    }
    memory().setUint32(size, total, true);
    return 0;
  },
  // There is nothing to read.
  fd_read(stream, parts, count, size) {
    if (stream !== 0) return 8;
    memory().setUint32(size, 0, true);
    return 0;
  },
  fd_close: () => 0,
  fd_fdstat_get: () => 8,
  fd_prestat_get: () => 8,
  args_sizes_get(count, size) {
    memory().setUint32(count, 1, true);
    memory().setUint32(size, 8, true);
    return 0;
  },
  args_get(places, room) {
    memory().setUint32(places, room, true);
    bytes(room, 8).set(new TextEncoder().encode('program\0'));
    return 0;
  },
  environ_sizes_get(count, size) {
    memory().setUint32(count, 0, true);
    memory().setUint32(size, 0, true);
    return 0;
  },
  environ_get: () => 0,
  clock_time_get(id, precision, at) {
    const now = id === 0 ? performance.timeOrigin + performance.now() : performance.now();
    memory().setBigUint64(at, BigInt(Math.round(now * 1e6)), true);
    return 0;
  },
  // Only for waiting until a time has passed
  poll_oneoff(questions, answers, count, size) {
    flush();
    const end = performance.now() + Number(memory().getBigUint64(questions + 24, true)) / 1e6;
    while (performance.now() < end);
    memory().setUint32(size, 1, true);
    return 0;
  },
  random_get(at, length) {
    for (let i = 0; i < length; i += 65536) crypto.getRandomValues(bytes(at + i, Math.min(65536, length - i)));
    return 0;
  },
  proc_exit(code) {
    throw new Exit(code);
  },
};

const css = (color) => `#${(color & 0xffffff).toString(16).padStart(6, '0')}`;

/** Positions are from 0 to 1 in the program, and in pixels here. */
function drawing(draw) {
  return (...args) => {
    if (!pen) return;
    did.drawn = true;
    pen.fillStyle = pen.strokeStyle = css(args.pop());
    draw(page.width, ...args);
  };
}

const hosts = {
  wasi_snapshot_preview1: wasi,
  canvas: {
    still: (index) => (did.picture = { index, moving: false }),
    moving: (index) => (did.picture = { index, moving: true }),
    frames(index) {
      did.live = 'film';
      did.index = index;
    },
    fill: drawing((size) => pen.fillRect(0, 0, size, size)),
    rect: drawing((size, x, y, width, height) => pen.fillRect(x * size, y * size, width * size, height * size)),
    circle: drawing((size, x, y, radius) => {
      pen.beginPath();
      pen.arc(x * size, y * size, Math.max(0, radius * size), 0, Math.PI * 2);
      pen.fill();
    }),
    line: drawing((size, x1, y1, x2, y2, width) => {
      pen.lineWidth = width * size;
      pen.beginPath();
      pen.moveTo(x1 * size, y1 * size);
      pen.lineTo(x2 * size, y2 * size);
      pen.stroke();
    }),
    text: drawing((size, x, y, height, at, length) => {
      pen.font = `600 ${height * size}px system-ui, sans-serif`;
      pen.fillText(new TextDecoder().decode(bytes(at, length)), x * size, y * size);
    }),
  },
  sound: { wave: (index) => (did.sound = index) },
  game: {
    run(...args) {
      did.live = 'game';
      did.index = args.pop();
      state = args;
    },
  },
};

function imports(module) {
  const out = {};
  for (const { module: host, name } of WebAssembly.Module.imports(module)) {
    (out[host] ??= {})[name] = hosts[host]?.[name] ?? (() => 52);
  }
  return out;
}

const flat = (v) => (Array.isArray(v) ? v : v === undefined ? [] : [v]);

/** Results from WebAssembly, written as the type they belong to. */
function show(type, values) {
  if (Array.isArray(type)) return `(${type.map((t) => show(t, values)).join(', ')})`;
  if (type === 'bytes') {
    const [, at, length] = values.splice(0, 3);
    return JSON.stringify(new TextDecoder().decode(bytes(at, length)));
  }
  const v = values.shift();
  if (type === 'bool') return v ? 'true' : 'false';
  // JavaScript drops the sign of -0.
  return Object.is(v, -0) ? '-0' : String(v);
}

const jobs = {
  load({ module }) {
    did = {};
    pen = undefined;
    instance = new WebAssembly.Instance(module, imports(module));
    table = instance.exports.table;
  },

  /** Starts a program from the beginning, and says what it wants. */
  async start({ module, size }) {
    jobs.load({ module });
    page = new OffscreenCanvas(size, size);
    pen = page.getContext('2d');
    pen.lineCap = 'round';
    pen.textAlign = 'center';
    pen.textBaseline = 'middle';
    printed = 0;
    let code = 0;
    try {
      instance.exports._start();
    } catch (e) {
      if (!(e instanceof Exit)) throw e;
      code = e.code;
    } finally {
      flush();
    }
    return { ...did, code, image: did.drawn && !did.live ? await createImageBitmap(page) : undefined };
  },

  /** The next frame of a film or a game. */
  async frame({ time, keys, times }) {
    const f = table.get(did.index);
    if (did.live === 'game') state = flat(f(...state, keys, times));
    else f(time);
    flush();
    return createImageBitmap(page);
  },

  /** Colours rows `first`, `first + every`, ... of a square picture. */
  rows({ index, after, size, first, every }) {
    const f = table.get(index);
    const [time, px, py] = after;
    const out = new Uint32Array(Math.ceil((size - first) / every) * size);
    let i = 0;
    for (let row = first; row < size; row += every) {
      const y = (row + 0.5) / size;
      for (let column = 0; column < size; column++) {
        const c = f((column + 0.5) / size, y, time, px, py);
        // 0xRRGGBB, to the byte order that canvases use
        out[i++] = 0xff000000 | ((c & 255) << 16) | (c & 0xff00) | ((c >> 16) & 255);
      }
    }
    return out;
  },

  call({ name, args, type }) {
    const start = performance.now();
    const values = flat(instance.exports[name](...args));
    const took = performance.now() - start;
    return { text: show(type, values), took };
  },

  sound({ index, from, count, rate }) {
    const f = table.get(index);
    const out = new Float32Array(count);
    for (let i = 0; i < count; i++) {
      const v = f((from + i) / rate);
      out[i] = v > 1 ? 1 : v > -1 ? v : v <= -1 ? -1 : 0; // NaN becomes silence
    }
    return out;
  },
};

function explain(e) {
  if (e instanceof RangeError) return 'The recursion went too deep and ran out of stack. A call that is the last thing a function does has no limit.';
  if (/divide by zero/.test(e.message)) return 'The program divided a whole number by zero.';
  if (/divide result|unrepresentable|overflow/.test(e.message)) return 'A whole-number division gave a result that doesn’t fit.';
  if (/unreachable/.test(e.message)) return 'The program looked for an item that isn’t in its list or text, or used up its memory.';
  return `The program stopped: ${e.message}`;
}

onmessage = async ({ data }) => {
  try {
    const result = await jobs[data.job](data);
    const moved = [result?.buffer, result?.image, result instanceof ImageBitmap && result].filter(Boolean);
    postMessage({ id: data.id, result }, moved);
  } catch (e) {
    postMessage({ id: data.id, error: explain(e) });
  }
};
