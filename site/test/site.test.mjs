// Uses the website in a browser: node --test site/test/site.test.mjs (after site/build.sh)
// SITE=https://murulang.henare.dev tests the published one instead.
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { after, before, test } from 'node:test';
import { serve } from './serve.mjs';

const { chromium } = createRequire(import.meta.url)('playwright');
let browser, server, url;

before(async () => {
  if (process.env.SITE) url = process.env.SITE;
  else ({ server, url } = await serve());
  browser = await chromium.launch({ args: ['--autoplay-policy=no-user-gesture-required'] });
});
after(async () => {
  await browser.close();
  server?.close();
});

/** Opens a page, and fails the test if the page reports an error. */
async function open(t, path, options = {}) {
  const context = await browser.newContext({ viewport: { width: 1280, height: 800 }, ...options });
  const page = await context.newPage();
  page.setDefaultTimeout(10_000);
  const errors = [];
  page.on('pageerror', (e) => errors.push(e.message));
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  t.after(async () => {
    await context.close();
    assert.deepEqual(errors, []);
  });
  await page.goto(url + path);
  return page;
}

const compiled = (page) => page.waitForFunction(() => /bytes of WebAssembly/.test(document.getElementById('status').textContent));

/** How many different colours a canvas shows, looking at a grid of points. */
const colors = (canvas) =>
  canvas.evaluate((c) => {
    const { data } = c.getContext('2d').getImageData(0, 0, c.width, c.height);
    const seen = new Set();
    for (let i = 0; i < 37 * 37; i++) {
      const at = (Math.floor(((i % 37) * c.width) / 37) + Math.floor((Math.floor(i / 37) * c.height) / 37) * c.width) * 4;
      if (data[at + 3]) seen.add((data[at] << 16) | (data[at + 1] << 8) | data[at + 2]);
    }
    return seen.size;
  });

async function until(what, check) {
  for (let i = 0; i < 100; i++) {
    if (await check()) return;
    await new Promise((r) => setTimeout(r, 100));
  }
  assert.fail(`never happened: ${what}`);
}

async function write(page, source) {
  await page.fill('#source', source);
}

const see = (page, selector, text) => until(`${selector} shows ${text}`, async () => (await page.textContent(selector)).includes(text));

test('every example works', async (t) => {
  const page = await open(t, '/');
  const ids = await page.$$eval('#example option', (all) => all.map((o) => o.value).filter(Boolean));
  assert.ok(ids.length > 35);
  for (const id of ids) {
    await page.goto(`${url}/#${id}`);
    await page.reload();
    await compiled(page);
    assert.equal(await page.inputValue('#example'), id);
    assert.equal(await page.textContent('#problems'), '', id);
    const source = await page.inputValue('#source');
    if (/import "canvas.muru"/.test(source)) await until(`${id} draws`, async () => (await colors(page.locator('#picture'))) > 1);
    else if (await page.isHidden('#sound') && !['canvas', 'game', 'color', 'noise', 'vec'].includes(id)) {
      await until(`${id} has a value`, async () => /\d/.test(await page.textContent('#output')));
    }
    assert.ok(await page.isHidden('#stopped'), id);
  }
});

test('errors are explained, and lead to their place', async (t) => {
  const page = await open(t, '/#hello');
  await compiled(page);
  await write(page, 'main = 1 + size\n');
  await see(page, '#problems', 'Line 1');
  assert.equal(await page.locator('.marks mark.error').textContent(), 'size');
  assert.ok(await page.isVisible('#stage'), 'the last picture stays');
  await page.click('#problems button');
  assert.equal(await page.evaluate(() => getSelection().toString() || source.value.slice(source.selectionStart, source.selectionEnd)), 'size');
  await write(page, 'main = 1 + 2\n');
  await see(page, '#values', '3');
  assert.ok(await page.isHidden('#stage'));
});

test('programs that never end are stopped', async (t) => {
  const page = await open(t, '/#hello');
  await compiled(page);
  await write(page, 'main = forever(0)\n\nforever : i32 -> i32\nforever(n) = forever(n + 1)\n');
  await see(page, '.value', 'more than 5 seconds');
  await write(page, 'main = deep(0)\n\ndeep : f64 -> f64\ndeep(n) = 1 + deep(n + 1)\n');
  await see(page, '.value', 'ran out of stack');
  await write(page, 'main = divide(1, 0)\n\ndivide : (i32, i32) -> i32\ndivide(a, b) = a / b\n');
  await see(page, '.value', 'divided a whole number by zero');
  await write(page, 'main = 7\n');
  await until('it recovers', async () => (await page.textContent('.value output')) === '7');
});

test('programs print, and say how they ended', async (t) => {
  const page = await open(t, '/#words');
  await see(page, '#console', 'a       ### 3');
  await write(
    page,
    'import std/io\nimport std/process\nimport std/time\n\nmain! =\n  io.print!("one <b>\\n")\n  time.sleep!(100_000_000)\n  io.warn!("two")\n  process.exit!(3)\n',
  );
  await see(page, '#console', 'one <b>\ntwo\n');
  assert.equal(await page.textContent('#console .error'), 'two\n');
  await see(page, '#values', 'status 3');
  await write(page, 'import std/io\n\nmain! = forever!(0)\n\nforever! : i32 -> ()\nforever!(n) =\n  io.print!("again\\n")\n  forever!(n + 1)\n');
  await until('it is stopped', () => page.isVisible('#stopped'));
  assert.match(await page.textContent('#stopped'), /more than a million/);
  await write(page, 'import std/io\n\nmain! =\n  io.print!("first\\n")\n  _ = [1, 2][byte(0)[0] + 2]\n  ()\n');
  await see(page, '#stopped', 'isn’t in its list');
  await see(page, '#console', 'first');
  await write(page, 'main = ("kōwhai", true, [1] == [1])\n');
  await see(page, '.value output', '("kōwhai", true, true)');
  assert.ok(await page.isHidden('#console'));
  await write(page, 'host beep! : () from "speaker"\n\nmain! = beep!\n');
  await see(page, '#values', 'which the playground doesn’t have');
});

test('functions can be called', async (t) => {
  const page = await open(t, '/#hello');
  await compiled(page);
  await write(page, 'export power : (i64, i32) -> i64\npower(_, 0) = 1\npower(x, n) = x * power(x, n - 1)\n\nexport flip : (bool, (f64, f64)) -> (f64, (f64, bool))\nflip(b, (x, y)) = (y, (x, not b))\n');
  const power = page.locator('.call', { hasText: 'power' });
  await power.locator('input').nth(0).fill('3');
  await power.locator('input').nth(1).fill('39');
  await power.locator('button').click();
  await see(page, '.call output', '4052555153018976267');
  await power.locator('input').nth(0).fill('1.5');
  await power.locator('button').click();
  await see(page, '.call output', 'isn’t a whole number');
  const flip = page.locator('.call', { hasText: 'flip' });
  await flip.locator('input').nth(0).fill('2.5');
  await flip.locator('input').nth(1).fill('-4');
  await flip.locator('button').click();
  await until('flip', async () => (await flip.locator('output').textContent()).startsWith('(-4, (2.5, false))'));
});

test('games listen to keys and buttons', async (t) => {
  const page = await open(t, '/#hello');
  await compiled(page);
  await write(
    page,
    `import "canvas.muru"
import "game.muru"

main! = game.play!([0.5], step, draw!)

step(places, keys) = [places[0] + game.across(keys) * 0.01]

draw!(places) =
  canvas.clear!((0, 0, 0))
  canvas.box!(0, 0, places[0], 1, (1, 1, 1))
`,
  );
  const edge = () =>
    page.locator('#picture').evaluate((c) => {
      const { data } = c.getContext('2d').getImageData(0, 0, c.width, 1);
      let n = 0;
      while (n < c.width && data[n * 4] > 127) n++;
      return n / c.width;
    });
  await until('it starts', async () => Math.abs((await edge()) - 0.5) < 0.01);
  await page.focus('#picture');
  await page.keyboard.down('ArrowRight');
  await until('right moves it', async () => (await edge()) > 0.7);
  await page.keyboard.up('ArrowRight');
  const left = page.getByRole('button', { name: 'Left' });
  await left.hover();
  await page.mouse.down();
  await until('left moves it back', async () => (await edge()) < 0.6);
  await page.mouse.up();
  await page.click('#pause');
  assert.equal(await page.textContent('#pause'), 'Play');
  const still = await edge();
  await page.waitForTimeout(200);
  assert.equal(await edge(), still);
  await page.click('#restart');
  await until('it starts again', async () => Math.abs((await edge()) - 0.5) < 0.01);
  assert.equal(await page.textContent('#pause'), 'Pause');
});

test('programs run on a page of their own', async (t) => {
  const page = await open(t, '/404.html');
  const module = await page.evaluate(async () => {
    const { compile } = await import('/compiler.js');
    const { ok, wasm } = await compile(`import std/browser
import std/bytes
import std/io

main! =
  browser.capture_keys!
  browser.resize!(40, 20)
  browser.font!(10, "monospace")
  io.print!(bytes.from_int(i64(browser.width!)) ++ (if browser.text_width!("wide") > browser.text_width!("w") then " ok" else " no"))
  browser.run!([""], next!)

next! : ([bytes], browser.Event) -> [bytes]
next!(names, browser.KeyDown(name)) = names ++ [name]
next!(names, browser.PointerDown(x, _)) = names ++ [bytes.from_int(i64(x))]
next!(names, browser.Frame(_)) =
  browser.pixels!(4, 2, (1, 0, 0), (x, _, (r, _, _)) => if x < 0.5 then (r, 0, 0) else (0, 0, 1))
  browser.save!
  browser.translate!(20, 10)
  browser.scale!(2, 2)
  browser.color!((0, 1, 0))
  browser.fill_rect!(-1, -1, 2, 2)
  browser.restore!
  if len(names) > 2 then io.print!(names[1] ++ names[2]) else ()
  if len(names) > 2 then [""] else names
next!(names, _) = names
`);
    if (!ok) throw new Error('it should compile');
    const { Player } = await import('/browser.js');
    const canvas = document.createElement('canvas');
    canvas.id = 'mine';
    document.body.prepend(canvas);
    window.printed = '';
    const player = new Player(canvas);
    player.onprint = (parts) => (window.printed += parts.map((p) => p[1]).join(''));
    const { running, keys, sound, code } = await player.start(await WebAssembly.compile(wasm));
    return { running, keys, sound, code, size: [canvas.width, canvas.height] };
  });
  assert.deepEqual(module, { running: true, keys: true, sound: undefined, code: 0, size: [40, 20] });
  const at = (x, y) => page.locator('#mine').evaluate((c, [x, y]) => [...c.getContext('2d').getImageData(x, y, 1, 1).data], [x, y]);
  assert.deepEqual([await at(2, 2), await at(37, 17), await at(20, 10)], [[255, 0, 0, 255], [0, 0, 255, 255], [0, 255, 0, 255]]);
  await page.click('#mine', { position: { x: 10, y: 5 } });
  await page.focus('#mine');
  await page.keyboard.press('ArrowUp');
  await until('it hears both', () => page.evaluate(() => /^40 ok\d+ArrowUp$/.test(window.printed)));
});

test('buttons, fields and boxes work', async (t) => {
  const page = await open(t, '/#todo');
  await compiled(page);
  const field = page.getByLabel('Something else to do');
  await field.click();
  await page.keyboard.type('Kia ora, <b>Aroha</b>', { delay: 5 });
  await page.keyboard.press('Enter');
  await page.getByLabel('Kia ora, <b>Aroha</b>').waitFor();
  assert.equal(await field.inputValue(), '');
  // The focus stays while the elements above change.
  await page.keyboard.type('Second');
  await until('it has the text', async () => (await field.inputValue()) === 'Second');
  await page.getByRole('button', { name: 'Add' }).click();
  await see(page, '#page', '3 left');
  await page.getByLabel('Second').check();
  await see(page, '#page', '2 left');
  await page.getByRole('button', { name: 'Remove what is done' }).click();
  await until('two are left', async () => (await page.locator('#page input[type=checkbox]').count()) === 2);
  assert.ok(await page.isHidden('#stage'));
  await write(page, 'main = 1\n');
  await until('it goes away', () => page.isHidden('#page'));
});

test('a page shows every element, and loads files', async (t) => {
  const page = await open(t, '/#hello');
  await compiled(page);
  await write(page, `import std/browser
import std/bytes

main! =
  browser.app!(["-", "a"], next!, page)
  browser.load!("robots", "/examples.json")

next! : ([bytes], browser.Event) -> [bytes]
next!([_, b], browser.Loaded(_, Some(x))) = [bytes.from_int(i64(len(x))), b]
next!([_, b], browser.Loaded(_, None)) = ["failed", b]
next!([a, _], browser.Typed("letter", b)) = [a, b]
next!([a, b], browser.Click(_)) =
  browser.load!("nothing", "https://nothing.invalid/")
  [a, b]
next!(state, _) = state

page : [bytes] -> [browser.Element]
page(state) = [
  browser.Text(state[0] ++ " bytes, " ++ state[1]),
  browser.Link("good", "/learn.html"),
  browser.Link("bad", "javascript:alert(1)"),
  browser.Lines("long", "Long", "one\\ntwo"),
  browser.Choice("letter", "Letter", ["a", "b"], state[1]),
  browser.Row([browser.Button("x", "Fail")]),
]
`);
  const size = (await (await fetch(`${url}/examples.json`)).arrayBuffer()).byteLength;
  await see(page, '#page', `${size} bytes, a`);
  await page.getByLabel('Letter').selectOption('b');
  await see(page, '#page', `${size} bytes, b`);
  // Lines gives back what it had, because the program ignores it.
  await page.getByLabel('Long').fill('three');
  await until('the old text', async () => (await page.getByLabel('Long').inputValue()) === 'one\ntwo');
  assert.deepEqual(await page.locator('#page a').evaluateAll((all) => all.map((a) => a.getAttribute('href'))), [`${url}/learn.html`, null]);
});

test('sound plays, and changes while it plays', async (t) => {
  const page = await open(t, '/#melody');
  await compiled(page);
  await page.click('#listen');
  assert.equal(await page.textContent('#listen'), 'Stop sound');
  const loud = () =>
    page.locator('#wave').evaluate((c) => {
      // Anything drawn away from the middle
      const { data } = c.getContext('2d').getImageData(0, 0, c.width, c.height / 2 - 4);
      return data.some((v) => v);
    });
  await until('a wave shows', loud);
  await write(page, 'import std/browser\n\nmain! = browser.play!(_ => 0)\n');
  await until('it is silent', async () => !(await loud()));
  assert.equal(await page.textContent('#listen'), 'Stop sound');
  await write(page, 'main = 1\n');
  await until('it ends with the program', () => page.isHidden('#sound'));
});

test('the editor works from the keyboard', async (t) => {
  const page = await open(t, '/#hello');
  await compiled(page);
  await write(page, '');
  await page.focus('#source');
  await page.keyboard.type('main =');
  await page.keyboard.press('Enter');
  await page.keyboard.type('a = 20');
  await page.keyboard.press('Enter');
  await page.keyboard.type('a * 2');
  assert.equal(await page.inputValue('#source'), 'main =\n  a = 20\n  a * 2');
  await see(page, '#values', '40');
  await page.keyboard.press('Control+Home');
  await page.keyboard.press('Tab');
  assert.ok((await page.inputValue('#source')).startsWith('  main'));
  await page.keyboard.press('Shift+Tab');
  assert.ok((await page.inputValue('#source')).startsWith('main'));
  await page.keyboard.press('Escape');
  await page.keyboard.press('Tab');
  assert.notEqual(await page.evaluate(() => document.activeElement.id), 'source');

  await page.focus('#tab-output');
  await page.keyboard.press('ArrowRight');
  assert.equal(await page.getAttribute('#tab-wat', 'aria-selected'), 'true');
  assert.match(await page.textContent('#wat'), /i32\.const 40/);
});

test('types show on hover', async (t) => {
  const page = await open(t, '/#hello');
  await compiled(page);
  await write(page, 'import std/math\n\nmain = math.sin(1)\n');
  const box = await page.locator('#source').boundingBox();
  await until('the tip', async () => {
    const width = await page.evaluate(() => {
      const c = document.createElement('canvas').getContext('2d');
      c.font = getComputedStyle(source).font;
      return c.measureText('0').width;
    });
    await page.mouse.move(box.x + 8 + width * 13.5, box.y + 12 + 21.7 * 2.5 + Math.random());
    return (await page.locator('#tip').textContent()).includes('f64 -> f64');
  });
});

test('links hold the program, and work is kept', async (t) => {
  const page = await open(t, '/#hello', { permissions: ['clipboard-read', 'clipboard-write'] });
  await compiled(page);
  const source = '# “Tēnā koe” 🎉\nmain = 12345\n';
  await write(page, source);
  await page.click('#share');
  const link = await page.evaluate(() => navigator.clipboard.readText());
  assert.match(link, /#code=[\w-]+$/);
  await page.goto(`${url}/learn.html`);
  await page.goto(url);
  await see(page, '#values', '12345');
  assert.equal(await page.inputValue('#source'), source);
  await page.evaluate(() => localStorage.clear());
  await page.goto(`${url}/learn.html`);
  await page.goto(link);
  await see(page, '#values', '12345');
  assert.equal(await page.inputValue('#source'), source);
});

test('every link leads somewhere', async (t) => {
  const page = await open(t, '/');
  const pages = new Map();
  const links = new Set(['/']);
  for (const link of links) {
    const [path] = link.split('#');
    if (pages.has(path)) continue;
    if (path.endsWith('.js')) {
      assert.equal((await fetch(url + path)).status, 200, link);
      pages.set(path, []);
      continue;
    }
    const response = await page.goto(url + path);
    assert.equal(response.status(), 200, link);
    pages.set(path, await page.$$eval('[id]', (all) => all.map((e) => e.id)));
    for (const href of await page.$$eval('a[href]', (all) => all.map((a) => a.href))) {
      if (href.startsWith(url)) links.add(href.slice(url.length));
    }
  }
  assert.ok(pages.size >= 9);
  const examples = Object.keys(await (await fetch(`${url}/examples.json`)).json());
  for (const link of links) {
    const [path, hash] = link.split('#');
    if (!hash || (path === '/' && (hash.startsWith('code=') || examples.includes(hash)))) continue;
    assert.ok(pages.get(path).includes(hash), `nothing is called #${hash} on ${path}`);
  }
});

test('the documentation draws its pictures', async (t) => {
  for (const path of ['/learn.html', '/playground.html', '/examples.html']) {
    const page = await open(t, path);
    const canvases = await page.locator('canvas').all();
    assert.ok(canvases.length > 2);
    for (const canvas of canvases) {
      await canvas.scrollIntoViewIfNeeded();
      await until(`a picture on ${path}, ${await canvas.getAttribute('data-example')}`, async () => (await colors(canvas)) > 1);
    }
  }
});

test('the result stays in view beside a long program', async (t) => {
  const page = await open(t, '/#breakout');
  await compiled(page);
  assert.ok(await page.evaluate(() => document.documentElement.scrollHeight <= innerHeight));
});

test('nothing is too wide for a phone', async (t) => {
  const page = await open(t, '/', { viewport: { width: 360, height: 740 }, hasTouch: true, isMobile: true });
  for (const path of ['/', '/#breakout', '/#gcd', '/examples.html', '/learn.html', '/reference.html', '/libraries.html', '/playground.html', '/javascript.html', '/editors.html', '/internals.html']) {
    await page.goto(url + path);
    await page.waitForTimeout(200);
    assert.ok(await page.evaluate(() => document.documentElement.scrollWidth <= innerWidth), path);
  }
});
