// Draws the programs in the documentation and the gallery, while they can be seen.

import { Player } from './browser.js';
import { examples } from './compiler.js';
import { prepare } from './runner.js';

const calm = matchMedia('(prefers-reduced-motion: reduce)');

const live = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    if (isIntersecting && !calm.matches) target.player.resume();
    else target.player.pause();
  }
});

for (const canvas of document.querySelectorAll('canvas[data-live]')) {
  const source = canvas.closest('figure').querySelector('code').textContent;
  prepare(source).then(async ({ module, command }) => {
    if (!command) return;
    canvas.player = new Player(canvas, { workers: 2 });
    // The first frame, and the others when it can be seen
    const info = await canvas.player.start(module, { play: false, width: 640, height: 640 });
    if (info?.running) live.observe(canvas);
  });
}

const stills = [...document.querySelectorAll('canvas[data-example]')];
if (stills.length) {
  const all = await examples;
  // One after the other, so that the page stays quick.
  let queue = Promise.resolve();
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      seen.unobserve(target);
      queue = queue.then(async () => {
        const { module, command } = await prepare(all[target.dataset.example]);
        if (!command) return;
        const player = new Player(target, { workers: 2 });
        await player.start(module, { play: false, width: 480, height: 480 });
        player.stop();
      });
    }
  }, { rootMargin: '200px' });
  stills.forEach((c) => seen.observe(c));
}

// The contents list starts closed where it would push the page down.
if (matchMedia('(max-width: 56rem)').matches) document.querySelector('.contents')?.removeAttribute('open');
