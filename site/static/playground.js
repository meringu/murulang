import { Lane, Player } from './browser.js';
import { examples } from './compiler.js';
import { Editor } from './editor.js';
import { decode, encode } from './link.js';
import { flatten, prepare, shown } from './runner.js';

const $ = (id) => document.getElementById(id);
const calm = matchMedia('(prefers-reduced-motion: reduce)');

const editor = new Editor($('editor'));
const player = new Player($('picture'), { page: $('page') });
/** Calls single functions */
const calls = new Lane('/worker.js');

let program;
/** What it does, as `player.start` says */
let info = {};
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
    const r = await calls.ask({ job: 'call', name: 'main', args: [], type: main.result });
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
      const r = await calls.ask({ job: 'call', name: f.name, args, type: f.result });
      out.textContent = `${r.text}  (${time(r.took)})`;
    } catch (error) {
      if (error.message !== 'replaced') out.textContent = error.message;
    }
    $('announce').textContent = out.textContent;
  });
  $('values').append(form);
}

// Buttons for the keys, where there is no keyboard

for (const [label, text, code] of [['Left', '←', 'ArrowLeft'], ['Right', '→', 'ArrowRight'], ['Up', '↑', 'ArrowUp'], ['Down', '↓', 'ArrowDown'], ['Space', 'Space', 'Space']]) {
  const b = element('button', text, { type: 'button', 'aria-label': label });
  b.addEventListener('pointerdown', (e) => {
    b.setPointerCapture(e.pointerId);
    player.key(code, true);
  });
  for (const type of ['pointerup', 'pointercancel']) b.addEventListener(type, () => player.key(code, false));
  // From a keyboard, a button is a single press.
  b.addEventListener('click', (e) => {
    if (e.detail === 0) {
      player.key(code, true);
      player.key(code, false);
    }
  });
  b.addEventListener('contextmenu', (e) => e.preventDefault());
  $('keys').append(b);
}

// Running

const SIZE = { width: 1024, height: 1024 };

function showPause() {
  $('pause').textContent = player.playing ? 'Pause' : 'Play';
}

function showListen() {
  $('listen').textContent = player.listening ? 'Stop sound' : 'Play sound';
}

player.onprint = (parts) => {
  $('console').hidden = false;
  $('console').append(...parts.map(([stream, text]) => (stream === 2 ? element('span', text, { class: 'error' }) : text)));
};

/** Runs `main!`, which prints, draws, or goes on for as long as it is shown. */
async function start({ keep = false, play = !calm.matches } = {}) {
  const mine = program;
  const paused = keep && info.running && !player.playing && $('stopped').hidden;
  $('rate').textContent = '';
  const next = await player.start(mine.module, { keep, play: play && !paused, ...SIZE });
  if (mine !== program) return;
  info = next ?? {};
  $('stage').hidden = !info.drawn && (!info.running || Boolean(info.app));
  $('pause').hidden = $('restart').hidden = !info.running || Boolean(info.app);
  $('keys').hidden = $('hint').hidden = !info.keys;
  $('sound').hidden = info.sound === undefined;
  showPause();
  showListen();
  if (info.code) $('values').append(element('p', `The program ended with status ${info.code}.`));
  if (!$('console').hidden) $('announce').textContent = $('console').textContent.slice(0, 200);
}

player.onrate = (rate) => {
  $('rate').textContent = `${rate} frames a second`;
};
player.onerror = (message) => {
  stop(message);
  showPause();
  showListen();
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
  calls.load(next.module);
  if (next.command && !next.missing) {
    start({ keep: !fresh });
  } else {
    info = {};
    player.stop();
    showListen();
    $('sound').hidden = true;
    $('stage').hidden = true;
    if (next.main) showMain(next.main);
    else if (!next.calls.length) $('values').append(element('p', 'This file has functions for other programs to import. Add a main or a main! to see something here.'));
  }
  next.calls.forEach(showCall);
}

$('pause').addEventListener('click', () => {
  if (player.playing) {
    player.pause();
  } else {
    stop('');
    player.resume();
  }
  showPause();
});
$('restart').addEventListener('click', () => {
  stop('');
  start({ play: true });
});

/** Draws the sound that plays. */
function wave() {
  const canvas = $('wave');
  const { width, height } = canvas;
  const pen = canvas.getContext('2d');
  const samples = new Float32Array(1024);
  if (player.listening) player.sound.getFloatTimeDomainData(samples);
  pen.clearRect(0, 0, width, height);
  pen.strokeStyle = getComputedStyle(canvas).color;
  pen.lineWidth = 2;
  pen.beginPath();
  samples.forEach((v, i) => pen.lineTo((i / samples.length) * width, height / 2 - (v * height) / 2.1));
  pen.stroke();
  if (player.listening) requestAnimationFrame(wave);
}

$('listen').addEventListener('click', async () => {
  if (player.listening) {
    player.silence();
  } else {
    stop('');
    await player.listen();
    wave();
  }
  showListen();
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
