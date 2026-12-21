// Draws the programs in the documentation and the gallery, while they can be seen.

import { examples } from './compiler.js';
import { Pool, Screen, prepare } from './runner.js';

const calm = matchMedia('(prefers-reduced-motion: reduce)');

const live = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    const { screen, did } = target;
    if (isIntersecting) screen.show(did, { size: 320, keep: true, play: !calm.matches });
    else screen.pause();
  }
});

for (const canvas of document.querySelectorAll('canvas[data-live]')) {
  const source = canvas.closest('figure').querySelector('code').textContent;
  prepare(source).then(async ({ module, command }) => {
    if (!command) return;
    const pool = new Pool(2);
    pool.load(module);
    const did = await pool.ask(0, { job: 'start', module, size: 640 });
    const screen = new Screen(canvas, pool, pool);
    // A drawing is finished. Pictures and films start when they can be seen.
    if (did.image) return screen.show(did);
    Object.assign(canvas, { did, screen });
    live.observe(canvas);
  });
}

const stills = [...document.querySelectorAll('canvas[data-example]')];
if (stills.length) {
  const all = await examples;
  // One after the other, so that the page stays quick.
  let queue = Promise.resolve();
  const pool = new Pool(2);
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      seen.unobserve(target);
      queue = queue.then(async () => {
        const { module, command } = await prepare(all[target.dataset.example]);
        if (!command) return;
        pool.load(module);
        const did = await pool.ask(0, { job: 'start', module, size: 480 });
        await new Screen(target, pool, pool).show(did, { play: false, size: 240 });
      });
    }
  }, { rootMargin: '200px' });
  stills.forEach((c) => seen.observe(c));
}

// The contents list starts closed where it would push the page down.
if (matchMedia('(max-width: 56rem)').matches) document.querySelector('.contents')?.removeAttribute('open');
