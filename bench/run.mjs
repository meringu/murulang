// Compares compiled Murulang with WebAssembly from elsewhere: node bench/run.mjs (after cargo build --release -p muru)
import { execFileSync } from 'node:child_process';
import { readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = fileURLToPath(new URL('.', import.meta.url));

function muru(name) {
  const out = join(tmpdir(), `bench-${process.pid}-${name}.wasm`);
  execFileSync(join(here, '../target/release/muru'), ['build', join(here, `${name}.muru`), '-o', out]);
  return readFileSync(out);
}

// (if (result i32) (i32.lt_u (local.get 0) (i32.const 2)) (then (local.get 0))
//   (else (i32.add (call $fib (i32.sub (local.get 0) (i32.const 1))) (call $fib (i32.sub (local.get 0) (i32.const 2))))))
const fibByHand = 'AGFzbQEAAAABCgJgAX8Bf2AAAX8DAwIAAQcKAQZfc3RhcnQAAQolAhwAIABBAkkEfyAABSAAQQFrEAAgAEECaxAAagsLBgBBJhAACw==';
// function fib(n: i32): i32 { return n < 2 ? n : fib(n - 1) + fib(n - 2); }, with asc -O3
const fibAssemblyScript =
  'AGFzbQEAAAABCgJgAX8Bf2AAAX8DAwIAAQUDAQAABxMCBl9zdGFydAABBm1lbW9yeQIACiUCHAAgAEECSAR/IAAFIABBAWsQACAAQQJrEABqCwsGAEEmEAAL';
// (loop $l (if (local.get 0) (then (local.set 1 (i32.add (local.get 1) (local.get 0)))
//   (local.set 0 (i32.sub (local.get 0) (i32.const 1))) (br $l)))) (local.get 1)
const sumByHand = 'AGFzbQEAAAABCwJgAn9/AX9gAAF/AwMCAAEHCgEGX3N0YXJ0AAEKKAIcAANAIAAEQCABIABqIQEgAEEBayEADAELCyABCwkAQYgnQQAQAAs=';
const given = (s) => Buffer.from(s, 'base64');

function race(title, times, programs) {
  console.log(title);
  const runs = Object.entries(programs).map(([name, bytes]) => {
    const f = new WebAssembly.Instance(new WebAssembly.Module(bytes)).exports._start;
    return { name, bytes, f, value: f(), best: Infinity };
  });
  if (new Set(runs.map((r) => r.value)).size > 1) throw new Error('the programs disagree');
  for (let round = 0; round < 12; round++) {
    for (const r of runs) {
      const start = performance.now();
      for (let i = 0; i < times; i++) r.f();
      if (round > 1) r.best = Math.min(r.best, performance.now() - start);
    }
  }
  for (const r of runs) console.log(`  ${r.name.padEnd(24)} ${r.best.toFixed(1).padStart(7)} ms ${String(r.bytes.length).padStart(5)} bytes`);
}

race('fib(38)', 1, { Murulang: muru('fib'), 'by hand': given(fibByHand), AssemblyScript: given(fibAssemblyScript) });
race('1 + ... + 5000, 20,000 times', 20_000, { 'Murulang, plain': muru('sum'), 'Murulang, tail call': muru('sum-tail'), 'by hand': given(sumByHand) });
