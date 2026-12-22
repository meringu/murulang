// Runs programs written in Murulang on a web page. https://murulang.henare.dev/javascript.html
//
//   import { Player } from './browser.js';
//   const player = new Player(document.querySelector('canvas'));
//   await player.start(await WebAssembly.compileStreaming(fetch('game.wasm')));
//
// It provides the functions of `std/browser`, and those of WASI for printing, time and random numbers. A program runs in a
// worker, so the page stays responsive, and a program that never ends can be stopped. The worker is this same file.

const LIMIT = 5000;

/** One worker, which answers one question at a time. */
export class Lane {
  #url;
  #limit;
  #worker;
  #module;
  #waiting = new Map();
  #next = 0;
  /** Called with what the program prints: pairs of a stream (1, or 2 for errors) and a text. */
  onprint = () => {};

  constructor(url = import.meta.url, limit = LIMIT) {
    this.#url = url;
    this.#limit = limit;
  }

  /** From here on, the worker holds this program. Questions about the last one fail as `replaced`. */
  load(module) {
    if (this.#waiting.size) this.stop('replaced');
    this.#module = module;
    this.#worker?.postMessage({ job: 'load', module });
  }

  #start() {
    this.#worker = new Worker(this.#url, { type: 'module' });
    this.#worker.onmessage = ({ data }) => {
      if (data.printed) return this.onprint(data.printed);
      const job = this.#waiting.get(data.id);
      if (!job) return;
      this.#waiting.delete(data.id);
      clearTimeout(job.timer);
      if (data.error) job.reject(new Error(data.error));
      else job.resolve(data.result);
    };
    this.#worker.postMessage({ job: 'load', module: this.#module });
  }

  ask(job) {
    if (!this.#worker) this.#start();
    return new Promise((resolve, reject) => {
      const id = ++this.#next;
      const late = () => this.stop(`This took more than ${this.#limit / 1000} seconds, so it was stopped. A function may be calling itself forever.`);
      this.#waiting.set(id, { resolve, reject, timer: this.#limit && setTimeout(late, this.#limit) });
      this.#worker.postMessage({ ...job, id });
    });
  }

  /** Ends the work at once. */
  stop(reason = 'replaced') {
    this.#worker?.terminate();
    this.#worker = undefined;
    const waiting = [...this.#waiting.values()];
    this.#waiting.clear();
    for (const job of waiting) {
      clearTimeout(job.timer);
      job.reject(new Error(reason));
    }
  }
}

const FRAME = 0;
const KEY_DOWN = 1;
const KEY_UP = 2;
const MOVE = 3;
const DOWN = 4;
const UP = 5;
const CLICK = 6;
const TYPED = 7;
const ENTERED = 8;
const CHECKED = 9;
const LOADED = 10;

// The kinds of elements, as `std/browser` numbers them
const [HEADING, TEXT, LINK, BUTTON, FIELD, LINES, CHECKBOX, CHOICE, ROW] = [0, 1, 2, 3, 4, 5, 6, 7, 8];
const TAGS = ['h2', 'p', 'p', 'button', 'input', 'textarea', 'input', 'select', 'div'];

const node = (tag, set = {}) => Object.assign(document.createElement(tag), set);

/** An address that a link may have. Others, such as `javascript:`, could run code on the page. */
function address(text) {
  if (!URL.canParse(text, document.baseURI)) return undefined;
  const url = new URL(text, document.baseURI);
  return ['https:', 'http:', 'mailto:'].includes(url.protocol) ? url.href : undefined;
}

/** Shows the elements that a program asks for, and says what happens in them. */
class Page {
  static #count = 0;
  #root;
  #tell;
  #unread;

  /** `unread` says whether the program hasn't seen yet what was last typed into an element. */
  constructor(root, tell, unread) {
    this.#root = root;
    this.#tell = tell;
    this.#unread = unread;
  }

  show(items) {
    this.#fill(this.#root, items);
  }

  #fill(parent, items) {
    // Elements are used again, so that the focus and the cursor stay where they are.
    const old = new Map();
    for (const box of [...parent.children]) {
      if (old.has(box.key)) old.get(box.key).push(box);
      else old.set(box.key, [box]);
    }
    const boxes = items.map((item) => {
      const key = `${item.kind} ${item.name || (item.items?.find((i) => i.name)?.name ?? '')}`;
      const box = old.get(key)?.shift() ?? this.#make(item, key);
      this.#update(box, item);
      return box;
    });
    for (const rest of old.values()) rest.forEach((box) => box.remove());
    boxes.forEach((box, i) => {
      if (parent.children[i] !== box) parent.insertBefore(box, parent.children[i] ?? null);
    });
  }

  #make({ kind, name }, key) {
    const main = node(TAGS[kind]);
    if (kind === LINK) {
      const box = node('p', { key, main: node('a') });
      box.append(box.main);
      return box;
    }
    if (kind === ROW) main.className = 'row';
    if (kind === BUTTON) {
      main.type = 'button';
      main.addEventListener('click', () => this.#tell([CLICK, 0, 0, name]));
    }
    if (kind < FIELD || kind === ROW) return Object.assign(main, { key, main });
    // A field and its label
    const box = node('div', { key, main, className: kind === CHECKBOX ? 'field check' : 'field' });
    main.id = `muru-${++Page.#count}`;
    main.name = name;
    box.label = node('label', { htmlFor: main.id });
    box.append(...(kind === CHECKBOX ? [main, box.label] : [box.label, main]));
    if (kind === CHECKBOX) {
      main.type = 'checkbox';
      main.addEventListener('change', () => this.#tell([CHECKED, Number(main.checked), 0, name]));
    } else {
      main.addEventListener('input', () => this.#tell([TYPED, 0, 0, name, main.value]));
    }
    if (kind === FIELD) {
      main.autocomplete = 'off';
      main.addEventListener('keydown', (e) => {
        // While a word is being composed, Enter only ends that.
        if (e.key === 'Enter' && !e.isComposing) this.#tell([ENTERED, 0, 0, name]);
      });
    }
    return box;
  }

  #update(box, { kind, name, label, value, on, options, items }) {
    const { main } = box;
    if (kind === ROW) return this.#fill(main, items);
    const words = box.label ?? main;
    if (words.textContent !== label) words.textContent = label;
    if (kind === LINK) {
      const to = address(value);
      if (to) main.href = to;
      else main.removeAttribute('href');
    }
    if (kind === CHOICE && options.join('\0') !== main.shown) {
      main.replaceChildren(...options.map((text) => new Option(text, text)));
      main.shown = options.join('\0');
    }
    if (kind < FIELD || this.#unread(name)) return undefined;
    if (kind === CHECKBOX) main.checked = on;
    else if (main.value !== value) main.value = value;
    return undefined;
  }
}

/** Runs a program, shows on a canvas what it draws, and its text, buttons and fields in an element of the page. */
export class Player {
  #canvas;
  #program;
  #speaker;
  #workers;
  #info = {};
  #run = 0;
  #going = false;
  #time = 0;
  #events = [];
  #wake = () => {};
  /** Changes when another program starts, which mustn't hear what the last one loaded */
  #life = {};
  #page;
  #held = new Set();
  /** Called with what the program prints: pairs of a stream (1, or 2 for errors) and a text */
  onprint = (parts) => parts.forEach(([stream, text]) => (stream === 2 ? console.error : console.log)(text));
  /** Called with a message when the program fails */
  onerror = (message) => console.error(message);
  /** Called twice a second with the number of frames a second */
  onrate = () => {};

  /**
   * `page` is the element for text, buttons and fields. Without one, they go below the canvas. `workers` is how many
   * processor cores may work on the points of a picture.
   */
  constructor(canvas = node('canvas'), { page = node('div'), workers = Math.max(1, Math.min(8, (navigator.hardwareConcurrency || 2) - 1)), limit = LIMIT } = {}) {
    this.#canvas = canvas;
    this.#workers = workers;
    if (!page.isConnected) canvas.after(page);
    this.#page = new Page(page, (event) => this.#push(event), (name) => this.#events.some((e) => e[0] >= TYPED && e[3] === name));
    this.#program = new Lane(import.meta.url, limit);
    this.#program.onprint = (parts) => this.onprint(parts);
    this.#speaker = new Speaker(limit);
    this.#speaker.onerror = (message) => this.onerror(message);
    for (const [type, kind] of [['pointermove', MOVE], ['pointerdown', DOWN], ['pointerup', UP], ['pointercancel', UP]]) {
      canvas.addEventListener(type, (e) => this.#point(kind, e));
    }
    const typed = new Set();
    canvas.addEventListener('keydown', (e) => {
      if (!this.#info.keys || e.ctrlKey || e.metaKey || e.altKey || e.code === 'Tab') return;
      e.preventDefault();
      typed.add(e.code);
      if (!e.repeat) this.key(e.code, true);
    });
    canvas.addEventListener('keyup', (e) => {
      typed.delete(e.code);
      this.key(e.code, false);
    });
    // Keys that go up elsewhere aren't heard here.
    canvas.addEventListener('blur', () => {
      typed.forEach((code) => this.key(code, false));
      typed.clear();
    });
  }

  /**
   * Starts a compiled program from its beginning, and says what it does: `running` if it goes on after `main!`, `drawn` if
   * it drew something, `page` if it shows elements, `app` if it only waits for events, `keys` if it wants keys, `sound` if it offers one, and `code`, its exit status.
   * `play: false` shows only the first frame. `keep` carries on from the time of the program before.
   */
  async start(module, { play = true, keep = false, width = this.#canvas.width, height = this.#canvas.height } = {}) {
    const run = ++this.#run;
    this.#going = false;
    this.#life = {};
    this.#wake();
    this.#program.load(module);
    if (!keep) this.#time = 0;
    this.#events = [];
    this.#held.clear();
    let info;
    try {
      info = await this.#program.ask({ job: 'start', module, width, height, workers: this.#workers });
    } catch (e) {
      if (run === this.#run && e.message !== 'replaced') this.#fail(e);
      return undefined;
    }
    if (run !== this.#run) {
      info.image?.close();
      return undefined;
    }
    this.#info = info;
    if (info.keys && this.#canvas.tabIndex < 0) this.#canvas.tabIndex = 0;
    if (info.image) this.#put(info.image);
    this.#page.show(info.page ?? []);
    this.#load(info.loads);
    if (info.sound === undefined || !keep) this.#speaker.stop();
    if (info.sound !== undefined) this.#speaker.load(module, info.sound);
    if (info.running) {
      // One that waits for events doesn't move.
      this.#going = play || Boolean(info.app);
      try {
        if (!info.app) await this.#frame(run);
        this.#loop(run);
      } catch (e) {
        if (run === this.#run && e.message !== 'replaced') this.#fail(e);
      }
    }
    return info;
  }

  get playing() {
    return this.#going;
  }

  pause() {
    this.#going = false;
    this.#run++;
    this.#wake();
  }

  resume() {
    if (this.#going || !this.#info.running) return;
    this.#going = true;
    this.#loop(++this.#run);
  }

  /** Ends the program and its sound. */
  stop() {
    this.pause();
    this.#life = {};
    this.#info = {};
    this.#page.show([]);
    this.#program.stop();
    this.#speaker.stop();
  }

  /** Tells the program that a key went down or up, for buttons on a page. */
  key(code, down) {
    if (!this.#info.keys || this.#held.has(code) === down) return;
    if (down) this.#held.add(code);
    else this.#held.delete(code);
    this.#push([down ? KEY_DOWN : KEY_UP, 0, 0, code]);
  }

  /** Plays the sound that the program offers. Browsers allow it only after a click or a key. */
  listen() {
    return this.#speaker.start();
  }

  silence() {
    this.#speaker.stop();
  }

  get listening() {
    return this.#speaker.playing;
  }

  /** The Web Audio node that the sound goes through */
  get sound() {
    return this.#speaker.output;
  }

  #push(event) {
    this.#events.push(event);
    this.#wake();
  }

  /** Gets the files that the program asked for. */
  #load(files = []) {
    const life = this.#life;
    for (const [name, from] of files) {
      const get = async () => {
        const response = await fetch(new URL(from, document.baseURI));
        if (!response.ok) throw new Error(`${from}: ${response.status}`);
        return new Uint8Array(await response.arrayBuffer());
      };
      get().then((data) => [LOADED, 1, 0, name, data], () => [LOADED, 0, 0, name]).then((event) => {
        if (life === this.#life) this.#push(event);
      });
    }
  }

  #point(kind, e) {
    if (!this.#info.running) return;
    const box = this.#canvas.getBoundingClientRect();
    const [x, y] = [(e.clientX - box.left) / box.width, (e.clientY - box.top) / box.height];
    const event = [kind, x * this.#canvas.width, y * this.#canvas.height];
    // The last place is enough.
    if (kind === MOVE && this.#events.at(-1)?.[0] === MOVE) this.#events.pop();
    this.#push(event);
  }

  #put(image) {
    const { width, height } = image;
    if (this.#canvas.width !== width) this.#canvas.width = width;
    if (this.#canvas.height !== height) this.#canvas.height = height;
    const pen = this.#canvas.getContext('2d');
    pen.clearRect(0, 0, width, height);
    pen.drawImage(image, 0, 0);
    image.close();
  }

  #fail(e) {
    this.#going = false;
    this.onerror(e.message);
  }

  async #frame(run) {
    const events = this.#events;
    this.#events = [];
    if (!this.#info.app) events.push([FRAME, this.#time, 0]);
    const { image, page, loads } = await this.#program.ask({ job: 'turn', events });
    this.#load(loads);
    if (run !== this.#run) return image?.close();
    if (image) this.#put(image);
    if (page) this.#page.show(page);
    return undefined;
  }

  async #loop(run) {
    try {
      let last = performance.now();
      let [frames, since] = [0, last];
      while (this.#info.app && this.#going && run === this.#run) {
        if (this.#events.length) await this.#frame(run);
        else await new Promise((resolve) => (this.#wake = resolve));
      }
      while (this.#going && run === this.#run) {
        const now = await new Promise(requestAnimationFrame);
        if (run !== this.#run) return;
        // After a while in another tab, carry on from where it was.
        this.#time += Math.max(0, Math.min(0.1, (now - last) / 1000));
        last = now;
        await this.#frame(run);
        frames++;
        if (now - since > 500) {
          this.onrate(Math.round((frames * 1000) / (now - since)));
          [frames, since] = [0, now];
        }
      }
    } catch (e) {
      if (run === this.#run && e.message !== 'replaced') this.#fail(e);
    }
  }
}

/** Plays the sound of a program, a little ahead of time so that small delays can't be heard. */
class Speaker {
  #lane;
  #audio;
  #at = 0;
  #sample = 0;
  #index = 0;
  #timer;
  #asking = false;
  #turn = 0;
  output;
  onerror = () => {};

  constructor(limit) {
    this.#lane = new Lane(import.meta.url, limit);
  }

  load(module, index) {
    this.#lane.load(module);
    this.#index = index;
  }

  get playing() {
    return Boolean(this.#timer);
  }

  async start() {
    if (this.playing) return;
    this.#audio ??= new AudioContext();
    await this.#audio.resume();
    this.output = this.#audio.createAnalyser();
    this.output.fftSize = 2048;
    const volume = this.#audio.createGain();
    volume.gain.value = 0.5;
    this.output.connect(volume).connect(this.#audio.destination);
    this.#at = this.#audio.currentTime + 0.1;
    this.#sample = 0;
    this.#turn++;
    this.#timer = setInterval(() => this.#fill(), 50);
  }

  stop() {
    clearInterval(this.#timer);
    this.#timer = undefined;
    this.#turn++;
    this.output?.disconnect();
  }

  async #fill() {
    if (this.#asking || this.#at - this.#audio.currentTime > 0.4) return;
    this.#asking = true;
    const turn = this.#turn;
    const rate = this.#audio.sampleRate;
    const count = Math.round(rate * 0.15);
    try {
      const samples = await this.#lane.ask({ job: 'samples', index: this.#index, first: this.#sample, count, rate });
      if (turn === this.#turn) {
        const buffer = this.#audio.createBuffer(1, count, rate);
        buffer.copyToChannel(samples, 0);
        const source = this.#audio.createBufferSource();
        source.buffer = buffer;
        source.connect(this.output);
        this.#at = Math.max(this.#at, this.#audio.currentTime + 0.02);
        source.start(this.#at);
        this.#at += count / rate;
        this.#sample += count;
      }
    } catch (e) {
      // A new version of the program takes over where the last one stopped.
      if (e.message !== 'replaced' && turn === this.#turn) {
        this.stop();
        this.onerror(e.message);
      }
    } finally {
      this.#asking = false;
    }
  }
}

/** What went wrong in a program, in words. */
export function explain(e) {
  if (e instanceof RangeError) return 'The recursion went too deep and ran out of stack. A call that is the last thing a function does has no limit.';
  if (/divide by zero/.test(e.message)) return 'The program divided a whole number by zero.';
  if (/divide result|unrepresentable|overflow/.test(e.message)) return 'A whole-number division gave a result that doesn’t fit.';
  if (/unreachable/.test(e.message)) return 'The program looked for an item that isn’t in its list or text, or used up its memory.';
  if (e instanceof Told) return e.message;
  return `The program stopped: ${e.message}`;
}

/** Has a message that already explains itself. */
class Told extends Error {}

export const flat = (v) => (Array.isArray(v) ? v : v === undefined ? [] : [v]);

// From here on, what happens inside of the worker

class Exit extends Error {
  constructor(code) {
    super(`The program ended with ${code}.`);
    this.code = code;
  }
}

let instance;
let info;
let page; // the canvas that the program draws on
let pen;
let state = [];
/** The name that came with the event, and what was typed or loaded */
let told = [];
/** The elements to show, if they are new, and the lists that are being filled */
let shown;
let lists = [];
let loads = [];
/** What the program drew since the last frame. Pictures take time, and what comes after them has to wait. */
let drawn = [];
let helpers = [];

const memory = () => new DataView(instance.exports.memory.buffer);
const bytes = (at, length) => new Uint8Array(instance.exports.memory.buffer, at, length);
const text = (at, length) => new TextDecoder().decode(bytes(at, length));

// Text that the program prints goes to the page in larger parts.

const MOST = 1e6;
let decoders = {};
let waiting = [];
let printed = 0;
let sent = 0;

function print(stream, data) {
  printed += data.length;
  if (printed > MOST) throw new Told('The program printed more than a million bytes, so it was stopped.');
  const words = (decoders[stream] ??= new TextDecoder()).decode(data, { stream: true });
  if (waiting.at(-1)?.[0] === stream) waiting.at(-1)[1] += words;
  else waiting.push([stream, words]);
  if (performance.now() - sent > 50) flush();
}

function flush() {
  if (waiting.length) postMessage({ printed: waiting });
  waiting = [];
  sent = performance.now();
}

// The numbers that WASI functions give back are errors: 8 is a file that isn't open, 52 is something that isn't there.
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

const draw = (action) => {
  info.drawn = true;
  drawn.push(action);
};

/** Each core makes some of the rows, and the canvas shows them at its own size. */
async function picture(index, width, height, values) {
  const every = helpers.length;
  const job = { job: 'rows', index, width, height, values, every };
  const parts = await Promise.all(helpers.map((h, first) => h.ask({ ...job, first })));
  const pixels = new Uint32Array(width * height);
  parts.forEach((part, first) => {
    for (let i = 0, row = first; row < height; i += width, row += every) pixels.set(part.subarray(i, i + width), row * width);
  });
  const small = new OffscreenCanvas(width, height);
  small.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(pixels.buffer), width), 0, 0);
  pen.drawImage(small, 0, 0, page.width, page.height);
}

const side = (n) => Math.max(1, Math.min(8192, n));

// The functions of `std/browser`
const browser = {
  events(...args) {
    info.running = true;
    info.step = args.pop();
    state = args;
  },
  answers(...args) {
    info.app = true;
    browser.events(...args);
  },
  told_size: (which) => told[which].length,
  told: (which, at) => bytes(at, told[which].length).set(told[which]),
  begin_page: () => void (lists = [[]]),
  end_page: () => void ([shown] = lists),
  begin_row() {
    const items = [];
    lists.at(-1).push({ kind: ROW, items });
    lists.push(items);
  },
  end_row: () => void lists.pop(),
  element(kind, n, name, l, label, v, value, on) {
    lists.at(-1).push({ kind, name: text(n, name), label: text(l, label), value: text(v, value), on: Boolean(on), options: [] });
  },
  option: (at, length) => void lists.at(-1).at(-1).options.push(text(at, length)),
  fetch: (n, name, a, address) => void loads.push([text(n, name), text(a, address)]),
  take_keys: () => void (info.keys = true),
  canvas_width: () => info.width,
  canvas_height: () => info.height,
  set_size(width, height) {
    [info.width, info.height] = [side(width), side(height)];
    draw(() => Object.assign(page, { width: side(width), height: side(height) }));
  },
  rows: (width, height, a, b, c, index) => draw(() => picture(index, side(width), side(height), [a, b, c])),
  samples: (index) => void (info.sound = index),
  set_color(r, g, b) {
    const css = `rgb(${r * 100}% ${g * 100}% ${b * 100}%)`;
    draw(() => (pen.fillStyle = pen.strokeStyle = css));
  },
  set_alpha: (amount) => draw(() => (pen.globalAlpha = amount)),
  set_line: (width, round) => draw(() => Object.assign(pen, { lineWidth: width, lineCap: round ? 'round' : 'butt', lineJoin: round ? 'round' : 'miter' })),
  set_font(size, at, length) {
    const font = `${size}px ${text(at, length)}`;
    // Text can be measured before it is drawn.
    ruler.font = font;
    draw(() => (pen.font = font));
  },
  set_align: (across, down) =>
    draw(() => {
      pen.textAlign = across < 0.25 ? 'left' : across > 0.75 ? 'right' : 'center';
      pen.textBaseline = down < 0.25 ? 'top' : down > 0.75 ? 'bottom' : 'middle';
    }),
  clear_all: () =>
    draw(() => {
      pen.save();
      pen.resetTransform();
      pen.clearRect(0, 0, page.width, page.height);
      pen.restore();
    }),
  rect: (x, y, width, height) => draw(() => pen.fillRect(x, y, width, height)),
  begin: () => draw(() => pen.beginPath()),
  move: (x, y) => draw(() => pen.moveTo(x, y)),
  line: (x, y) => draw(() => pen.lineTo(x, y)),
  curve: (...points) => draw(() => pen.bezierCurveTo(...points)),
  arc_to: (x, y, radius, from, to) => draw(() => pen.arc(x, y, radius, from, to)),
  close: () => draw(() => pen.closePath()),
  fill_path: () => draw(() => pen.fill()),
  stroke_path: () => draw(() => pen.stroke()),
  write(x, y, at, length) {
    const words = text(at, length);
    draw(() => pen.fillText(words, x, y));
  },
  measure: (at, length) => ruler.measureText(text(at, length)).width,
  push: () => draw(() => pen.save()),
  pop: () => draw(() => pen.restore()),
  shift: (x, y) => draw(() => pen.translate(x, y)),
  turn: (angle) => draw(() => pen.rotate(angle)),
  grow: (across, down) => draw(() => pen.scale(across, down)),
};
let ruler;

const hosts = { wasi_snapshot_preview1: wasi, browser };

/** The names of the hosts that programs find here */
export const HOSTS = Object.keys(hosts);

function load(module) {
  const imports = {};
  for (const { module: host, name } of WebAssembly.Module.imports(module)) {
    (imports[host] ??= {})[name] = hosts[host]?.[name] ?? (() => 52);
  }
  info = {};
  instance = new WebAssembly.Instance(module, imports);
}

/** Draws what waits, in order, and gives what is new for the page. */
async function paint() {
  const actions = drawn;
  drawn = [];
  for (const action of actions) {
    const wait = action();
    if (wait instanceof Promise) await wait;
  }
  flush();
  const news = { page: shown, loads, image: actions.length ? await createImageBitmap(page) : undefined };
  [shown, loads] = [undefined, []];
  return news;
}

/** Where the last rows or samples were, so that the program can use the memory again. */
let block = 0;

const jobs = {
  load({ module }) {
    block = 0;
    load(module);
  },

  /** Starts a program from the beginning, and says what it wants. */
  async start({ module, width, height, workers }) {
    page = new OffscreenCanvas(width, height);
    pen = page.getContext('2d');
    ruler = new OffscreenCanvas(1, 1).getContext('2d');
    Object.assign(info, { width, height, code: 0 });
    [drawn, decoders, waiting, printed, shown, loads] = [[], {}, [], 0, undefined, []];
    while (helpers.length < workers) helpers.push(new Lane(import.meta.url, 0));
    helpers.forEach((h) => h.load(module));
    try {
      instance.exports._start();
    } catch (e) {
      if (!(e instanceof Exit)) throw e;
      info.code = e.code;
    } finally {
      flush();
    }
    const news = await paint();
    const { running, app, keys, sound, code } = info;
    return { running, app, keys, sound, code, drawn: info.drawn, ...news };
  },

  /** Tells a running program what happened, and gives what changed. */
  async turn({ events }) {
    const step = instance.exports.table.get(info.step);
    for (const [kind, a, b, ...words] of events) {
      told = words.map((w) => (typeof w === 'string' ? new TextEncoder().encode(w) : w));
      state = flat(step(...state, kind, a, b));
    }
    return paint();
  },

  /** Rows `first`, `first + every`, ... of a picture */
  rows({ index, width, height, values, first, every }) {
    const row = instance.exports.table.get(index);
    const out = new Uint8Array(Math.ceil(Math.max(0, height - first) / every) * width * 4);
    let at = 0;
    for (let i = 0, y = first; y < height; i += width * 4, y += every) {
      at = row(at, width, height, y, ...values);
      out.set(bytes(at, width * 4), i);
    }
    return new Uint32Array(out.buffer);
  },

  samples({ index, first, count, rate }) {
    block = instance.exports.table.get(index)(block, count, first, rate);
    return new Float32Array(bytes(block, count * 4).slice().buffer);
  },
};

if (typeof document === 'undefined' && typeof postMessage === 'function' && import.meta.url === self.location?.href) {
  onmessage = async ({ data }) => {
    try {
      const result = await jobs[data.job](data);
      const moved = [result?.buffer, result?.image].filter(Boolean);
      postMessage({ id: data.id, result }, moved);
    } catch (e) {
      // A helper has explained it already.
      postMessage({ id: data.id, error: e.constructor === Error ? e.message : explain(e) });
    }
  };
}
