// A text area with coloured text behind it.

import { highlight, names } from './compiler.js';

const escape = (s) => s.replaceAll('&', '&amp;').replaceAll('<', '&lt;');

export class Editor {
  #box;
  #area;
  #colors;
  #marks;
  #numbers;
  #tip;
  #names = [];
  #turn = 0;
  #leaving = false;
  onchange = () => {};
  /** Called with the name at the cursor and its type, or ''. */
  onname = () => {};

  constructor(box) {
    this.#box = box;
    this.#area = box.querySelector('textarea');
    this.#colors = box.querySelector('.colors');
    this.#marks = box.querySelector('.marks');
    this.#numbers = box.querySelector('.numbers');
    this.#tip = box.querySelector('.tip');
    this.#area.addEventListener('input', () => {
      this.#paint();
      this.onchange(this.text);
    });
    this.#area.addEventListener('keydown', (e) => this.#key(e));
    this.#area.addEventListener('pointermove', (e) => this.#hover(e));
    this.#area.addEventListener('pointerleave', () => (this.#tip.hidden = true));
    document.addEventListener('selectionchange', () => this.#report());
  }

  get text() {
    return this.#area.value;
  }

  set text(value) {
    this.#area.value = value;
    this.#area.setSelectionRange(0, 0);
    this.#box.scrollTo(0, 0);
    this.#paint();
  }

  select(start, end) {
    this.#area.focus({ preventScroll: true });
    this.#area.setSelectionRange(start, Math.max(end, start));
    const line = this.text.slice(0, start).split('\n').length - 1;
    const { height } = this.#metrics();
    this.#box.scrollTo({ top: Math.max(0, line * height - this.#box.clientHeight / 3) });
  }

  /** Underlines the places that diagnostics are about. */
  mark(diagnostics) {
    const { text } = this;
    let out = '';
    let at = 0;
    for (const d of [...diagnostics].sort((a, b) => a.start - b.start)) {
      if (d.start < at) continue;
      const end = Math.max(d.end, d.start + 1);
      out += `${escape(text.slice(at, d.start))}<mark class="${d.warning ? 'warning' : 'error'}">${escape(text.slice(d.start, end)) || ' '}</mark>`;
      at = end;
    }
    this.#marks.innerHTML = out + escape(text.slice(at));
  }

  async #paint() {
    const { text } = this;
    const turn = ++this.#turn;
    const lines = text.split('\n').length;
    this.#numbers.textContent = Array.from({ length: lines }, (_, i) => i + 1).join('\n');
    const html = await highlight(text).catch(() => escape(text));
    if (turn !== this.#turn) return;
    // A last empty line needs something in it to take up room.
    this.#colors.innerHTML = `${html}\n`;
    this.#names = await names(text);
    if (turn === this.#turn) this.#report();
  }

  #report() {
    if (document.activeElement !== this.#area) return;
    const at = this.#area.selectionStart;
    this.onname(this.#names.find(([start, end]) => start <= at && at <= end)?.[2] ?? '');
  }

  #metrics() {
    const style = getComputedStyle(this.#area);
    const c = document.createElement('canvas').getContext('2d');
    c.font = style.font;
    return {
      width: c.measureText('0'.repeat(100)).width / 100,
      height: parseFloat(style.lineHeight),
      left: parseFloat(style.paddingLeft),
      top: parseFloat(style.paddingTop),
    };
  }

  #hover(e) {
    if (e.pointerType !== 'mouse') return;
    const { width, height, left, top } = this.#metrics();
    const line = Math.floor((e.offsetY - top) / height);
    const column = Math.floor((e.offsetX - left) / width);
    const lines = this.text.split('\n');
    const start = lines.slice(0, line).reduce((n, l) => n + l.length + 1, 0);
    const inside = line >= 0 && line < lines.length && column >= 0 && column < lines[line].length;
    const found = inside && this.#names.find(([a, b]) => a <= start + column && start + column < b);
    this.#tip.hidden = !found;
    if (!found) return;
    const code = document.createElement('code');
    code.textContent = found[2];
    this.#tip.replaceChildren(code);
    if (found[3]) {
      const p = document.createElement('p');
      p.textContent = found[3];
      this.#tip.append(p);
    }
    const area = this.#area.getBoundingClientRect();
    const box = this.#box.getBoundingClientRect();
    const x = area.left - box.left + this.#box.scrollLeft + left + (found[0] - start) * width;
    const y = area.top - box.top + this.#box.scrollTop + top + line * height;
    const room = this.#box.scrollLeft + this.#box.clientWidth - this.#tip.offsetWidth - 8;
    this.#tip.style.left = `${Math.max(8, Math.min(x, room))}px`;
    // Below the line, or above it where there is no room.
    const below = y + height + 4;
    const fits = below + this.#tip.offsetHeight < this.#box.scrollTop + this.#box.clientHeight;
    this.#tip.style.top = `${fits ? below : y - this.#tip.offsetHeight - 4}px`;
  }

  #insert(text) {
    // Unlike changing the value, this can be undone. It is deprecated, but nothing replaces it.
    if (!document.execCommand('insertText', false, text)) {
      this.#area.setRangeText(text, this.#area.selectionStart, this.#area.selectionEnd, 'end');
      this.#area.dispatchEvent(new Event('input'));
    }
  }

  #key(e) {
    if (e.isComposing || e.ctrlKey || e.metaKey || e.altKey) return;
    const { selectionStart: start, selectionEnd: end } = this.#area;
    const { text } = this;
    const line = text.lastIndexOf('\n', start - 1) + 1;
    if (e.key === 'Escape') {
      this.#leaving = true;
      return;
    }
    if (e.key === 'Tab' && !this.#leaving) {
      e.preventDefault();
      if (start !== end || e.shiftKey) {
        // Moves whole lines.
        let last = text.indexOf('\n', Math.max(start, end - 1));
        if (last < 0) last = text.length;
        const block = text.slice(line, last);
        const moved = e.shiftKey ? block.replace(/^ {1,2}/gm, '') : block.replace(/^(?=.)/gm, '  ');
        if (moved !== block) {
          this.#area.setSelectionRange(line, last);
          this.#insert(moved);
          if (start === end) this.#area.setSelectionRange(Math.max(line, start - 2), Math.max(line, start - 2));
          else this.#area.setSelectionRange(line, line + moved.length);
        }
      } else {
        this.#insert('  ');
      }
    } else if (e.key === 'Enter') {
      e.preventDefault();
      const before = text.slice(line, start);
      const code = before.replace(/#.*/, '').trimEnd();
      const opens = /(^|[^=!<>])=$|[-=]>$|\b(then|else)$|\bmatch\b(?!.*->)/.test(code);
      this.#insert(`\n${before.match(/^ */)[0]}${opens ? '  ' : ''}`);
    }
    this.#leaving = false;
  }
}
