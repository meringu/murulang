// Compiles programs, and runs them in workers: pictures, films, games, sound and text.

import { compile } from './compiler.js';

const LIMIT = 5000;
/** The parts of a type. */
export const flatten = (type) => (Array.isArray(type) ? type.flatMap(flatten) : [type]);
const plain = (type) => flatten(type).every((t) => ['i32', 'i64', 'f32', 'f64', 'bool'].includes(t));
/** Whether a result can be written out */
export const shown = (type) => flatten(type).every((t) => t === 'bytes' || plain(t));
const HOSTS = ['wasi_snapshot_preview1', 'canvas', 'sound', 'game'];

/** Compiles a program, and finds what there is to run in it. */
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

/** Workers that all hold the same program. */
export class Pool {
  #size;
  #workers = [];
  #module;
  #waiting = new Map();
  #next = 0;
  /** Called with what a program prints: pairs of a stream (1, or 2 for errors) and a text. */
  onprint = () => {};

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
        if (data.printed) return this.onprint(data.printed);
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

/** Shows on a canvas what a started program draws. */
export class Screen {
  #canvas;
  #pictures;
  #programs;
  #did;
  #run = 0;
  #going = false;
  #time = 0;
  #keys = 0;
  /** Presses since the last step, so that a quick tap isn't missed. */
  #tapped = 0;
  #pointer = [0.5, 0.5];
  #size = 512;
  onrate = () => {};
  onerror = () => {};

  /** `pictures` calculates the points of pictures. The program itself runs in `programs`. */
  constructor(canvas, pictures, programs) {
    this.#canvas = canvas;
    this.#pictures = pictures;
    this.#programs = programs;
    canvas.addEventListener('pointermove', (e) => {
      const box = canvas.getBoundingClientRect();
      this.#pointer = [(e.clientX - box.left) / box.width, (e.clientY - box.top) / box.height];
    });
  }

  get playing() {
    return this.#going;
  }

  press(bit, down) {
    if (down) {
      this.#keys |= bit;
      this.#tapped |= bit;
    } else {
      this.#keys &= ~bit;
    }
  }

  /** `did` is what the program asked for when it started. `keep` carries on from the time of the previous one. */
  async show(did, { play = true, keep = false, size } = {}) {
    const run = ++this.#run;
    const { picture, live, image } = did;
    this.#did = did;
    this.#going = play && Boolean(live || picture?.moving);
    if (!keep) this.#time = 0;
    if (picture) this.#size = size ?? (picture.moving ? 512 : 1024);
    if (image) return this.#put(image);
    try {
      await this.#draw(0);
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
    return this.show(this.#did, { keep: true });
  }

  #put(image) {
    const { width, height } = image;
    if (this.#canvas.width !== width) Object.assign(this.#canvas, { width, height });
    this.#canvas.getContext('2d').drawImage(image, 0, 0);
    image.close();
  }

  /** `times` is how many steps a game takes before it is drawn. */
  async #draw(times) {
    const run = this.#run;
    if (this.#did.live) {
      const keys = this.#keys | this.#tapped;
      if (times) this.#tapped = 0;
      const image = await this.#programs.ask(0, { job: 'frame', time: this.#time, keys, times });
      if (run === this.#run) this.#put(image);
      return;
    }
    const size = this.#size;
    const { index } = this.#did.picture;
    const every = this.#pictures.size;
    const job = { job: 'rows', index, after: [this.#time, ...this.#pointer], size, every };
    const parts = await Promise.all(Array.from({ length: every }, (_, first) => this.#pictures.ask(first, { ...job, first })));
    if (run !== this.#run) return;
    const pixels = new Uint32Array(size * size);
    parts.forEach((part, first) => {
      for (let i = 0, row = first; row < size; i += size, row += every) pixels.set(part.subarray(i, i + size), row * size);
    });
    if (this.#canvas.width !== size) this.#canvas.width = this.#canvas.height = size;
    this.#canvas.getContext('2d').putImageData(new ImageData(new Uint8ClampedArray(pixels.buffer), size), 0, 0);
  }

  async #loop(run) {
    const { live } = this.#did;
    let last = performance.now();
    let [owed, frames, since, busy] = [0, 0, last, 0];
    while (run === this.#run) {
      const now = await frame();
      if (run !== this.#run) return;
      // After a pause in another tab, carry on from where it was.
      const passed = Math.max(0, Math.min(0.1, (now - last) / 1000));
      last = now;
      this.#time += passed;
      owed += passed * 60;
      const times = Math.floor(owed);
      owed -= times;
      if (live === 'game' && !times) continue;
      const start = performance.now();
      await this.#draw(times);
      busy += performance.now() - start;
      frames++;
      if (now - since > 500) {
        this.onrate(Math.round((frames * 1000) / (now - since)), this.#canvas.width);
        // Too slow for smooth movement: draw fewer pixels.
        if (!live && busy / frames > 30 && this.#size > 128) this.#size /= 2;
        [frames, since, busy] = [0, now, 0];
      }
    }
  }
}

/** Plays a function of a started program as sound. */
export class Speaker {
  #pool;
  #audio;
  #output;
  #at = 0;
  #sample = 0;
  #timer;
  #asking = false;
  #turn = 0;
  /** The function's place in the program's table */
  index = 0;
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
      const samples = await this.#pool.ask(0, { job: 'sound', index: this.index, from: this.#sample, count, rate });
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
