import { examples } from './compiler.js';
import { Editor } from './editor.js';
import { decode, encode } from './link.js';
import { Pool, Screen, Speaker, cores, flatten, prepare, shown } from './runner.js';

const $ = (id) => document.getElementById(id);
const calm = matchMedia('(prefers-reduced-motion: reduce)');

const editor = new Editor($('editor'));
const pictures = new Pool(cores());
const programs = new Pool(1);
const sounds = new Pool(1);
const screen = new Screen($('picture'), pictures, programs);
const speaker = new Speaker(sounds);

let program;
/** What it asked for when it started */
let did = {};
let turn = 0;

function element(tag, text = '', attributes = {}) {
  const e = document.createElement(tag);
  e.textContent = text;
  for (const [name, value] of Object.entries(attributes)) e.setAttribute(name, value);
  return e;
}

// Results

const time = (ms) => (ms < 0.1 ? 'less than 0.1 ms' : `${ms < 10 ? ms.toFixed(1) : Math.round(ms)} ms`);

function stop(message) {
  $('stopped').hidden = !message;
  $('stopped').textContent = message;
  if (message) $('announce').textContent = message;
}

async function showMain(main) {
  const box = element('div', '', { class: 'value' });
  const out = element('output', '…');
  const took = element('small');
  box.append(element('code', 'main'), out, took);
  $('values').append(box);
  if (!shown(main.result)) {
    out.remove();
    took.textContent = `${main.type}. The playground shows numbers, bools, text and tuples of them.`;
    return;
  }
  const mine = program;
  try {
    const r = await programs.ask(0, { job: 'call', name: 'main', args: [], type: main.result });
    out.textContent = r.text;
    took.textContent = `${main.type}, ${time(r.took)}`;
    if (mine === program) $('announce').textContent = `main is ${out.textContent}`;
  } catch (e) {
    if (e.message === 'replaced' || mine !== program) return;
    out.textContent = '';
    took.textContent = e.message;
    $('announce').textContent = e.message;
  }
}

function showCall(f) {
  const form = element('form', '', { class: 'call' });
  const types = (f.params ?? []).flatMap(flatten);
  form.append(element('code', f.name));
  const inputs = types.map((type, i) => {
    const label = `${f.name}, argument ${i + 1}, ${type}`;
    if (type === 'bool') {
      const select = element('select', '', { 'aria-label': label });
      select.append(element('option', 'true'), element('option', 'false'));
      form.append(select);
      return select;
    }
    const mode = type.startsWith('i') ? 'numeric' : 'decimal';
    const input = element('input', '', { 'aria-label': label, inputmode: mode, autocomplete: 'off', value: String(i ? 1 : 10) });
    form.append(input);
    return input;
  });
  const out = element('output');
  form.append(element('button', 'Call', { 'aria-label': `Call ${f.name}` }), element('small', f.type), out);
  form.addEventListener('submit', async (e) => {
    e.preventDefault();
    const args = [];
    for (const [i, input] of inputs.entries()) {
      const text = input.value.trim().replaceAll('_', '');
      const type = types[i];
      const whole = /^-?\d+$/.test(text);
      const ok = type === 'bool' || (type.startsWith('i') ? whole : text !== '' && !Number.isNaN(Number(text)));
      if (!ok) {
        out.textContent = `“${input.value}” isn’t ${type.startsWith('i') ? 'a whole number' : 'a number'}.`;
        input.focus();
        return;
      }
      args.push(type === 'bool' ? Number(text === 'true') : type === 'i64' ? BigInt(text) : Number(text));
    }
    try {
      const r = await programs.ask(0, { job: 'call', name: f.name, args, type: f.result });
      out.textContent = `${r.text}  (${time(r.took)})`;
    } catch (error) {
      if (error.message !== 'replaced') out.textContent = error.message;
    }
    $('announce').textContent = out.textContent;
  });
  $('values').append(form);
}

// Keys for games: the playground turns them into bits.

const KEYS = { ArrowLeft: 1, ArrowRight: 2, ArrowUp: 4, ArrowDown: 8, ' ': 16, a: 1, d: 2, w: 4, s: 8 };
const picture = $('picture');
let held = 0;
for (const [type, down] of [['keydown', true], ['keyup', false]]) {
  picture.addEventListener(type, (e) => {
    const bit = KEYS[e.key.length === 1 ? e.key.toLowerCase() : e.key];
    if (!bit || did.live !== 'game' || e.ctrlKey || e.metaKey || e.altKey) return;
    e.preventDefault();
    held = down ? held | bit : held & ~bit;
    if (!e.repeat) screen.press(bit, down);
  });
}
// Keys that go up elsewhere aren't heard here.
picture.addEventListener('blur', () => {
  screen.press(held, false);
  held = 0;
});
picture.addEventListener('pointerdown', () => screen.press(16, true));
for (const type of ['pointerup', 'pointercancel', 'pointerleave']) picture.addEventListener(type, () => screen.press(16, false));
for (const [label, text, bit] of [['Left', '←', 1], ['Right', '→', 2], ['Up', '↑', 4], ['Down', '↓', 8], ['Space', 'Space', 16]]) {
  const b = element('button', text, { type: 'button', 'aria-label': label });
  b.addEventListener('pointerdown', (e) => {
    b.setPointerCapture(e.pointerId);
    screen.press(bit, true);
  });
  for (const type of ['pointerup', 'pointercancel']) b.addEventListener(type, () => screen.press(bit, false));
  // From a keyboard, a button is a single press.
  b.addEventListener('click', (e) => {
    if (e.detail === 0) {
      screen.press(bit, true);
      screen.press(bit, false);
    }
  });
  b.addEventListener('contextmenu', (e) => e.preventDefault());
  $('keys').append(b);
}

// Running

function showPause() {
  $('pause').textContent = screen.playing ? 'Pause' : 'Play';
}

function draw(options) {
  const moving = Boolean(did.live || did.picture?.moving);
  $('rate').textContent = '';
  screen.show(did, { play: !calm.matches, ...options });
  $('pause').hidden = !moving;
  $('restart').hidden = !moving;
  $('keys').hidden = did.live !== 'game';
  $('hint').hidden = did.live !== 'game';
  showPause();
}

programs.onprint = (parts) => {
  $('console').hidden = false;
  $('console').append(...parts.map(([stream, text]) => (stream === 2 ? element('span', text, { class: 'error' }) : text)));
};

/** Runs `main!`, which prints, draws, or says what to do next. */
async function start({ keep, play }) {
  const mine = program;
  let next;
  try {
    next = await programs.ask(0, { job: 'start', module: mine.module, size: 1024 });
  } catch (e) {
    if (e.message !== 'replaced' && mine === program) stop(e.message);
    next = {};
  }
  if (mine !== program) return;
  const paused = keep && !screen.playing && (did.live || did.picture?.moving) && $('stopped').hidden;
  did = next;
  const drawn = Boolean(did.picture || did.live || did.image);
  $('stage').hidden = !drawn;
  if (did.picture) pictures.load(mine.module);
  if (drawn) draw({ keep, play, ...(paused && { play: false }) });
  else screen.pause();

  const heard = did.sound !== undefined;
  $('sound').hidden = !heard;
  if (heard) {
    sounds.load(mine.module);
    speaker.index = did.sound;
  }
  if ((!keep || !heard) && speaker.playing) {
    speaker.stop();
    $('listen').textContent = 'Play sound';
  }
  if (did.code) $('values').append(element('p', `The program ended with status ${did.code}.`));
  if (!$('console').hidden) $('announce').textContent = $('console').textContent.slice(0, 200);
}

screen.onrate = (rate, size) => {
  $('rate').textContent = `${rate} frames a second, ${size} × ${size}`;
};
screen.onerror = (message) => {
  stop(message);
  showPause();
};
speaker.onerror = (message) => {
  stop(message);
  $('listen').textContent = 'Play sound';
};

async function run({ fresh = false } = {}) {
  const mine = ++turn;
  const next = await prepare(editor.text);
  if (mine !== turn) return;
  editor.mark(next.diagnostics);
  $('problems').replaceChildren(
    ...next.diagnostics.map((d) => {
      const li = element('li', '', d.warning ? { class: 'warning' } : {});
      const b = element('button', `Line ${d.line}: ${d.message}`, { type: 'button' });
      if (d.help) b.append(element('small', d.help));
      b.addEventListener('click', () => editor.select(d.start, d.end));
      li.append(b);
      return li;
    }),
  );
  if (!next.ok) {
    // The last version that worked keeps running meanwhile.
    const count = next.diagnostics.length;
    $('status').textContent = `${count} error${count === 1 ? '' : 's'}${program ? '. The result is from before.' : ''}`;
    $('announce').textContent = `Line ${next.diagnostics[0].line}: ${next.diagnostics[0].message}`;
    return;
  }
  program = next;
  $('status').textContent = `${next.wasm.length} bytes of WebAssembly, compiled in ${next.took.toFixed(1)} ms`;
  $('announce').textContent = '';
  $('wat-text').textContent = next.wat;
  $('console').hidden = true;
  $('console').replaceChildren();
  $('values').replaceChildren();
  stop('');

  if (next.missing) {
    const [host, name] = next.missing;
    $('values').append(element('p', `This program needs “${name}” from “${host}”, which the playground doesn’t have.`));
  }
  programs.load(next.module);
  if (next.command && !next.missing) {
    start({ keep: !fresh });
  } else {
    did = {};
    screen.pause();
    speaker.stop();
    $('listen').textContent = 'Play sound';
    $('sound').hidden = true;
    $('stage').hidden = true;
    if (next.main) showMain(next.main);
    else if (!next.calls.length) $('values').append(element('p', 'This file has functions for other programs to import. Add a main or a main! to see something here.'));
  }
  next.calls.forEach(showCall);
}

$('pause').addEventListener('click', () => {
  if (screen.playing) {
    screen.pause();
  } else {
    stop('');
    screen.resume();
  }
  showPause();
});
$('restart').addEventListener('click', () => {
  stop('');
  start({ keep: false, play: true });
});

$('listen').addEventListener('click', async () => {
  if (speaker.playing) {
    speaker.stop();
  } else {
    stop('');
    await speaker.start();
    const wave = () => {
      speaker.wave($('wave'), getComputedStyle($('wave')).color);
      if (speaker.playing) requestAnimationFrame(wave);
    };
    wave();
  }
  $('listen').textContent = speaker.playing ? 'Stop sound' : 'Play sound';
});

// Editing

let timer;
editor.onchange = (text) => {
  $('example').value = '';
  if (location.hash) history.replaceState(null, '', location.pathname);
  try {
    localStorage.setItem('program', text);
  } catch {
    // Private windows may not allow it.
  }
  clearTimeout(timer);
  timer = setTimeout(run, 150);
};
editor.onname = (text) => ($('here').textContent = text);

async function open() {
  const hash = location.hash.slice(1);
  const all = await examples;
  const shared = hash.startsWith('code=') ? decode(hash.slice(5)) : undefined;
  let saved;
  try {
    saved = localStorage.getItem('program');
  } catch {
    // As above.
  }
  const id = Object.hasOwn(all, hash) ? hash : shared === undefined && !saved ? 'mandelbrot' : '';
  $('example').value = id;
  clearTimeout(timer);
  editor.text = id ? all[id] : (shared ?? saved);
  await run({ fresh: true });
}

$('example').addEventListener('change', (e) => {
  location.hash = e.target.value;
});
addEventListener('hashchange', open);

async function confirm(button, text) {
  const before = (button.dataset.text ??= button.textContent);
  button.textContent = text;
  $('announce').textContent = text;
  setTimeout(() => (button.textContent = before), 2000);
}

$('share').addEventListener('click', async (e) => {
  const button = e.currentTarget;
  const id = $('example').value;
  const url = new URL(id ? `#${id}` : `#code=${encode(editor.text)}`, location.href).href;
  try {
    await navigator.clipboard.writeText(url);
    confirm(button, 'Copied');
  } catch {
    history.replaceState(null, '', url);
    confirm(button, 'Copy it from the address bar');
  }
});

$('download').addEventListener('click', (e) => {
  if (!program) return confirm(e.currentTarget, 'Fix the errors first');
  const url = URL.createObjectURL(new Blob([program.wasm], { type: 'application/wasm' }));
  element('a', '', { href: url, download: `${$('example').value || 'program'}.wasm` }).click();
  URL.revokeObjectURL(url);
});

// Tabs

const tabs = [$('tab-output'), $('tab-wat')];
const panels = [$('output'), $('wat')];
function choose(n) {
  tabs.forEach((t, i) => {
    t.setAttribute('aria-selected', i === n);
    t.tabIndex = i === n ? 0 : -1;
    panels[i].hidden = i !== n;
  });
}
tabs.forEach((t, i) => {
  t.addEventListener('click', () => choose(i));
  t.addEventListener('keydown', (e) => {
    const to = { ArrowRight: (i + 1) % 2, ArrowLeft: (i + 1) % 2, Home: 0, End: 1 }[e.key];
    if (to === undefined) return;
    e.preventDefault();
    choose(to);
    tabs[to].focus();
  });
});

open();
