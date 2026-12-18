// Draws the programs in the documentation and the gallery, while they can be seen.

import { Pool, Screen, prepare } from './runner.js';

const calm = matchMedia('(prefers-reduced-motion: reduce)');

const live = new IntersectionObserver((entries) => {
  for (const { target, isIntersecting } of entries) {
    const { screen, program } = target;
    if (isIntersecting) screen.show(program, { size: 320, keep: true, play: !calm.matches });
    else screen.pause();
  }
});

for (const canvas of document.querySelectorAll('canvas[data-live]')) {
  const source = canvas.closest('figure').querySelector('code').textContent;
  prepare(source).then((program) => {
    if (!program.purpose?.picture) return;
    const pool = new Pool(2);
    pool.load(program.module);
    Object.assign(canvas, { program, screen: new Screen(canvas, pool) });
    live.observe(canvas);
  });
}

const stills = [...document.querySelectorAll('canvas[data-example]')];
if (stills.length) {
  const examples = await (await fetch('/examples.json')).json();
  // One after the other, so that the page stays quick.
  let queue = Promise.resolve();
  const pool = new Pool(2);
  const seen = new IntersectionObserver((entries) => {
    for (const { target, isIntersecting } of entries) {
      if (!isIntersecting) continue;
      seen.unobserve(target);
      queue = queue.then(async () => {
        const program = await prepare(examples[target.dataset.example]);
        if (!program.purpose?.picture) return;
        pool.load(program.module);
        await new Screen(target, pool).show(program, { play: false, size: 240 });
      });
    }
  }, { rootMargin: '200px' });
  stills.forEach((c) => seen.observe(c));
}

// The contents list starts closed where it would push the page down.
if (matchMedia('(max-width: 56rem)').matches) document.querySelector('.contents')?.removeAttribute('open');
