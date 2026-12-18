// Works out what a program is for from the types of its exports, and runs it: a picture, an animation, a game, a sound.

import { compile } from './compiler.js';

const same = (a, b) => JSON.stringify(a) === JSON.stringify(b);
const write = (t) => (Array.isArray(t) ? `(${t.map(write).join(', ')})` : t);
const COLORS = ['i32', ['f64', 'f64', 'f64']];
const LIMIT = 5000;

/** What the playground can do with these exports. */
export function plan(exports) {
  const find = (name) => exports.find((e) => e.name === name);
  const out = { advice: [] };
  const used = new Set();
  const color = (t) => COLORS.some((c) => same(c, t));

  const pixel = find('pixel');
  if (pixel) {
    const points = pixel.params?.every((p) => p === 'f64') && [2, 3, 5].includes(pixel.params.length);
    if (points && color(pixel.result)) {
      out.picture = { from: 'pixel', before: [], count: pixel.params.length, result: pixel.result };
      used.add('pixel');
    } else {
      out.advice.push('To draw a picture, pixel needs the type (f64, f64) -> (f64, f64, f64). It can also take the time, and the pointer’s x and y.');
    }
  }

  const [start, step, draw] = ['start', 'step', 'draw'].map(find);
  if (start && step && draw && !out.picture) {
    const s = start.result;
    if (!start.params && same(step.params, [s, 'i32']) && same(step.result, s) && same(draw.params, [s, 'f64', 'f64']) && color(draw.result)) {
      out.picture = { from: 'draw', before: [s], count: 2, result: draw.result };
      out.game = true;
      ['start', 'step', 'draw'].forEach((n) => used.add(n));
    } else {
      out.advice.push(`To play this as a game, with a state of type ${write(s)}, step needs the type (${write(s)}, i32) -> ${write(s)}, and draw needs (${write(s)}, f64, f64) -> (f64, f64, f64).`);
    }
  }

  const sound = find('sound');
  if (sound) {
    if (same(sound.params, ['f64']) && sound.result === 'f64') {
      out.sound = true;
      used.add('sound');
    } else {
      out.advice.push('To play a sound, sound needs the type f64 -> f64.');
    }
  }
  out.moving = Boolean(out.game || out.picture?.count > 2);
  out.main = find('main');
  out.calls = exports.filter((e) => !used.has(e.name) && e.name !== 'main');
  return out;
}

/** Compiles a program, and prepares it for running. */
export async function prepare(source) {
  const compiled = await compile(source);
  if (!compiled.ok) return compiled;
  const purpose = plan(compiled.exports);
  let { wasm } = compiled;
  let name = purpose.picture?.from;
  if (purpose.picture && purpose.picture.result !== 'i32') {
    // Three results per pixel are slow to hand to JavaScript. A few more lines of Murulang pack them into one number.
    const { from, before, count } = purpose.picture;
    const params = [...before, ...Array(count).fill('f64')];
    const args = params.map((_, i) => `p${i}`).join(', ');
    const packed = await compile(
      `${source}\nimport playground_color from "color.wasm"\n` +
        `export playground_pixel : ${write(params)} -> i32\n` +
        `playground_pixel(${args}) = playground_color.pack(${from}(${args}))\n`,
    );
    if (packed.ok) {
      wasm = packed.wasm;
      name = 'playground_pixel';
    } else {
      purpose.picture = undefined;
      purpose.advice.push('Names that start with playground_ are used by the playground.');
    }
  }
  if (purpose.picture) purpose.picture.name = name;
  return { ...compiled, purpose, module: await WebAssembly.compile(wasm) };
}

/** Workers that all hold the same program. */
export class Pool {
  #size;
  #workers = [];
  #module;
  #waiting = new Map();
  #next = 0;

  constructor(size) {
    this.#size = size;
  }

  get size() {
    return this.#size;
  }

  load(module) {
    // Work for the previous program may still be going on, or never end.
    if (this.#waiting.size) this.stop('replaced');
    this.#module = module;
    if (!this.#workers.length) this.#start();
    else this.#workers.forEach((w) => w.postMessage({ job: 'load', module }));
  }

  #start() {
    this.#workers = Array.from({ length: this.#size }, () => {
      const w = new Worker('/worker.js');
      w.onmessage = ({ data }) => {
        const job = this.#waiting.get(data.id);
        if (!job) return;
        this.#waiting.delete(data.id);
        clearTimeout(job.timer);
        if (data.error) job.reject(new Error(data.error));
        else job.resolve(data.result);
      };
      w.postMessage({ job: 'load', module: this.#module });
      return w;
    });
  }

  /** Gives worker `n` a job, and waits for its answer. */
  ask(n, job) {
    if (!this.#workers.length) this.#start();
    return new Promise((resolve, reject) => {
      const id = ++this.#next;
      const late = () => this.stop('This took more than 5 seconds, so it was stopped. A function may be calling itself forever.');
      this.#waiting.set(id, { resolve, reject, timer: setTimeout(late, LIMIT) });
      this.#workers[n % this.#size].postMessage({ ...job, id });
    });
  }

  /** Ends all work at once. */
  stop(reason = 'replaced') {
    this.#workers.forEach((w) => w.terminate());
    this.#workers = [];
    const waiting = [...this.#waiting.values()];
    this.#waiting.clear();
    for (const job of waiting) {
      clearTimeout(job.timer);
      job.reject(new Error(reason));
    }
  }
}

export const cores = () => Math.max(1, Math.min(8, (navigator.hardwareConcurrency || 2) - 1));

const frame = () => new Promise(requestAnimationFrame);

/** Shows a prepared program's picture on a canvas. */
export class Screen {
  #canvas;
  #pool;
  #program;
  #run = 0;
  #state = [];
  #time = 0;
  #keys = 0;
  /** Presses since the last step, so that a quick tap isn't missed. */
  #tapped = 0;
  #pointer = [0.5, 0.5];
  #size = 512;
  onrate = () => {};
  onerror = () => {};

  constructor(canvas, pool) {
    this.#canvas = canvas;
    this.#pool = pool;
    canvas.addEventListener('pointermove', (e) => {
      const box = canvas.getBoundingClientRect();
      this.#pointer = [(e.clientX - box.left) / box.width, (e.clientY - box.top) / box.height];
    });
  }

  get playing() {
    return this.#run > 0 && this.#going;
  }
  #going = false;

  press(bit, down) {
    if (down) {
      this.#keys |= bit;
      this.#tapped |= bit;
    } else {
      this.#keys &= ~bit;
    }
  }

  /** `keep` carries the time and the game on from the previous program. */
  async show(program, { play = true, keep = false, size } = {}) {
    const before = this.#program;
    this.#program = program;
    const run = ++this.#run;
    const { picture, game, moving } = program.purpose;
    this.#size = size ?? (moving ? 512 : 1024);
    this.#going = play && moving;
    if (!keep) this.#time = 0;
    try {
      const kept = keep && before?.purpose.game && JSON.stringify(before.purpose.picture.before) === JSON.stringify(picture.before);
      if (game && !kept) this.#state = (await this.#pool.ask(0, { job: 'call', name: 'start', args: [] })).value;
      if (run !== this.#run) return;
      await this.#draw();
      if (this.#going) await this.#loop(run);
    } catch (e) {
      if (run === this.#run && e.message !== 'replaced') {
        this.#going = false;
        this.onerror(e.message);
      }
    }
  }

  pause() {
    this.#going = false;
    this.#run++;
  }

  resume() {
    return this.show(this.#program, { keep: true });
  }

  async #draw() {
    const size = this.#size;
    const { name } = this.#program.purpose.picture;
    const { game } = this.#program.purpose;
    const run = this.#run;
    const every = this.#pool.size;
    const job = { job: 'rows', name, before: game ? this.#state : [], after: [this.#time, ...this.#pointer], size, every };
    const parts = await Promise.all(Array.from({ length: every }, (_, first) => this.#pool.ask(first, { ...job, first })));
    if (run !== this.#run) return;
    const pixels = new Uint32Array(size * size);
    parts.forEach((part, first) => {
      for (let i = 0, row = first; row < size; i += size, row += every) pixels.set(part.subarray(i, i + size), row * size);
    });
    if (this.#canvas.width !== size) this.#canvas.width = this.#canvas.height = size;
    this.#canvas.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(pixels.buffer), size), 0, 0);
  }

  async #loop(run) {
    let last = performance.now();
    let [owed, frames, since, busy] = [0, 0, last, 0];
    while (run === this.#run) {
      const now = await frame();
      if (run !== this.#run) return;
      // After a pause in another tab, carry on from where it was.
      const passed = Math.max(0, Math.min(0.1, (now - last) / 1000));
      last = now;
      this.#time += passed;
      const start = performance.now();
      if (this.#program.purpose.game) {
        owed += passed * 60;
        const times = Math.floor(owed);
        owed -= times;
        if (times) {
          const keys = this.#keys | this.#tapped;
          this.#tapped = 0;
          const state = await this.#pool.ask(0, { job: 'step', state: this.#state, keys, times });
          if (run !== this.#run) return;
          this.#state = state;
        }
      }
      await this.#draw();
      busy += performance.now() - start;
      frames++;
      if (now - since > 500) {
        this.onrate(Math.round((frames * 1000) / (now - since)), this.#size);
        // Too slow for smooth movement: draw fewer pixels.
        if (busy / frames > 30 && this.#size > 128) this.#size /= 2;
        [frames, since, busy] = [0, now, 0];
      }
    }
  }
}

/** Plays a prepared program's `sound`. */
export class Speaker {
  #pool;
  #audio;
  #output;
  #at = 0;
  #sample = 0;
  #timer;
  #asking = false;
  #turn = 0;
  onerror = () => {};

  constructor(pool) {
    this.#pool = pool;
  }

  get playing() {
    return Boolean(this.#timer);
  }

  async start() {
    this.#audio ??= new AudioContext();
    await this.#audio.resume();
    this.#output = this.#audio.createAnalyser();
    this.#output.fftSize = 2048;
    const volume = this.#audio.createGain();
    volume.gain.value = 0.5;
    this.#output.connect(volume).connect(this.#audio.destination);
    this.#at = this.#audio.currentTime + 0.1;
    this.#sample = 0;
    this.#turn++;
    this.#timer = setInterval(() => this.#fill(), 50);
  }

  stop() {
    clearInterval(this.#timer);
    this.#timer = undefined;
    this.#turn++;
    this.#output?.disconnect();
  }

  /** Keeps a little sound ready, so that small delays can't be heard. */
  async #fill() {
    const ahead = this.#at - this.#audio.currentTime;
    if (this.#asking || ahead > 0.4) return;
    this.#asking = true;
    const turn = this.#turn;
    const rate = this.#audio.sampleRate;
    const count = Math.round(rate * 0.15);
    try {
      const samples = await this.#pool.ask(0, { job: 'sound', from: this.#sample, count, rate });
      if (turn === this.#turn) {
        const buffer = this.#audio.createBuffer(1, count, rate);
        buffer.copyToChannel(samples, 0);
        const source = this.#audio.createBufferSource();
        source.buffer = buffer;
        source.connect(this.#output);
        this.#at = Math.max(this.#at, this.#audio.currentTime + 0.02);
        source.start(this.#at);
        this.#at += count / rate;
        this.#sample += count;
      }
    } catch (e) {
      // A new version of the program takes over where the old one stopped.
      if (e.message !== 'replaced' && turn === this.#turn) {
        this.stop();
        this.onerror(e.message);
      }
    } finally {
      this.#asking = false;
    }
  }

  wave(canvas, color) {
    const c = canvas.getContext('2d');
    const { width, height } = canvas;
    c.clearRect(0, 0, width, height);
    const samples = new Float32Array(1024);
    if (this.playing) this.#output.getFloatTimeDomainData(samples);
    c.strokeStyle = color;
    c.lineWidth = 2;
    c.beginPath();
    samples.forEach((v, i) => c.lineTo((i / samples.length) * width, height / 2 - (v * height) / 2.1));
    c.stroke();
  }
}
