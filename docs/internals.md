# How it works

The compiler is written in Rust and has no dependencies. It runs on the command line, and in the playground it is itself
a WebAssembly module.

## From text to WebAssembly

1. **Parse.** The lexer turns indentation into blocks, and the parser builds a tree of equations.
2. **Load.** Imported files and libraries go through steps 1 and 3 first. When building a program, the functions of a
   library that nothing in the program names are dropped before this.
3. **Check.** Type inference gives every expression one type, and makes sure that only functions with a `!` have effects.
   Each name for a record becomes a name for each of its fields, so that they are counted and freed one by one.
   A second check proves that the equations of each function cover every argument, and names a missing case if they
   don't.
4. **Lower.** Equations, guards and patterns become plain `if` expressions on WebAssembly values. Tuples become separate
   values: a function that takes a pair becomes one that takes two values. Functions that work on any type, or take another
   function, get a copy for each use, and the memory of text and lists is managed from here on.
5. **Optimise.** Described below.
6. **Generate.** Expressions become instructions, and self-calls become loops.

Try it: write something in the [playground](/) and open the WebAssembly tab.

## What pure functions make possible

A function without a `!` can only compute a value. It can't print, or change a file or a variable. So the optimiser can
always make these changes, which a compiler for C or JavaScript can make only after proving that the call has no
effects:

- A call whose result isn't used can go.
- Two equal calls can become one.
- A function can be copied into its caller, and its arguments moved to where they are used.
- `n + sum(n - 1)` can be added up in another order, so that it needs no stack.

For the same reason, the playground can give each of several web workers some rows of a picture to calculate.

Calls of functions with a `!`, and everything that touches memory, stay in the order they were written.

## The optimiser

It repeats these until nothing changes:

- **Simplify**: do arithmetic on known values, remove branches that are never taken, and drop work without effect, such as
  adding 0 to a whole number. Floating-point rules are kept exactly, so `x + 0.0` stays.
- **Inline**: replace calls of small functions, and of functions used once, by their bodies.
- **Share**: compute equal expressions once.
- **Drop**: leave out functions that no export needs.

A test makes 600 random programs, compiles each with and without the optimiser, and checks that the answers are the
same. Another makes 200 that work on text, lists and trees, and works out for itself what they should print.

## Recursion without a stack

This function calls itself last:

```muru
export sum : (i32, i32) -> i32
sum(0, total) = total
sum(n, total) = sum(n - 1, total + n)
```

The call becomes new values for the parameters and a jump to the start. That works for any function.

This one doesn't call itself last, because the addition comes after the call:

```muru
export sum : i32 -> i32
sum(0) = 0
sum(n) = n + sum(n - 1)
```

Whole-number addition gives the same answer in any order, even when it overflows. So the compiler adds a hidden total,
and gets the same loop:

```
(func $sum (param i32) (result i32)
  (local i32)                 ;; the total, which starts at 0
  loop (result i32)
    local.get 0
    if (result i32)
      local.get 1
      local.get 0
      i32.add
      local.set 1             ;; total = total + n
      local.get 0
      i32.const 1
      i32.sub
      local.set 0             ;; n = n - 1
      br 1
    else
      local.get 1
    end
  end)
```

Multiplication works the same way. Floating-point addition doesn't, since its rounding depends on the order, so there
the stack is used.

Functions that tail-call each other use the `return_call` instruction.

## Text, lists and trees in memory

Text and lists are three numbers: the block of memory that holds them, the address of the first item, and how many there
are. So the rest of a list is the same block with another start, and taking a list apart copies nothing. Constant text
has no block, because it is part of the module. A type with cases stays in plain values when it is small, such as
`Option(i32)`, and otherwise becomes the address of a block.

Each block counts how many values use it. The compiler knows where each value is used for the last time, and hands it
over there instead of counting up and down. When the count reaches zero, the block goes to a list of free ones of its
size, and the next value of that size takes it. Values never change, so none can come to contain itself, and counting is
enough.

The count also shows whether anything else uses a value. `list ++ [x]`, where nothing else uses `list`, puts `x` behind
the other items in the same block. A function that builds a list one item at a time works like a loop that fills an
array, although each step gives a new list.

The functions that do this are in
[`prelude.muru`](https://github.com/meringu/murulang/blob/main/crates/murulang/std/prelude.muru), in Murulang, and a
program that needs no memory gets none of them. A test checks that programs give back every block they took.

## Functions given to functions

`list.map(names, n => n ++ "!")` doesn't pass a function while it runs. The compiler makes a copy of `list.map` that
calls the lambda directly, and what the lambda uses from around it becomes extra parameters of the copy. After that,
the optimiser treats it like any other code, and copies small ones into the loop.

This is why functions can only be passed along, and not stored: the compiler always has to know which one it is. The
exception is a function given to the host, which gets a number in the module's table.

## Types in compiled modules

WebAssembly knows `i32` and `f64`, but not that three `f64` values are a colour, or that an `i32` is a `bool`. So the
compiler adds a custom section called `murulang`, which other tools ignore:

```
mix : ((f64, f64, f64), (f64, f64, f64), f64) -> (f64, f64, f64)
pack : ((f64, f64, f64)) -> i32
```

An import of a `.wasm` file reads that section and checks your calls against it. Then the functions you use are copied
into your module, rather than being looked up when it runs. Functions without loops are turned back into expressions
first, so even a call into a compiled module can be inlined and simplified.

So two modules that use the same library each have a copy, as with a static library in C. For functions this small the
copy is usually smaller than the code that would connect them.

## Shapes

[Muru3D](https://muru3d.henare.dev) is a 3D editor whose models are Murulang functions: `shape` gives the distance from a
point to the surface. For it, the compiler makes every number in the source an input, and flattens the function into one
list of operations. That list can be run in several ways:

- on a point, or 32 points at once;
- backwards from the result, which gives how fast it changes with every number;
- on a whole region, which gives the range of values there, and a shorter list for that region;
- as GLSL, on a graphics card.

This works because a function has no effects, and because both sides of an `if` can be worked out without harm.

## Is it fast?

Two small benchmarks, run in Node 26 on the same computer. Less is better.

| `fib(38)` | Time | Size |
|---|---|---|
| Murulang | 61 ms | 114 bytes |
| WebAssembly written by hand | 104 ms | 76 bytes |
| AssemblyScript | 104 ms | 90 bytes |
| Murulang before version 0.2 | 145 ms | 303 bytes |

| Adding 1 to 5000, 20,000 times | Time | Size |
|---|---|---|
| Murulang, `n + sum(n - 1)` | 23 ms | 104 bytes |
| Murulang, with a tail call | 24 ms | 105 bytes |
| A WebAssembly loop written by hand | 24 ms | 80 bytes |
| Murulang before version 0.2 | 158 ms | 295 bytes |

`fib` is faster because of the hidden total: one of its two calls becomes a loop, so it makes half as many calls. The
hand-written version is the direct translation; by making the same change by hand you would get the same speed. The
second table is what to expect in general, which is the speed of a good hand-written loop.

Around 35 bytes of each module are the section with its types.

The programs are in the `bench` folder of the [repository](https://github.com/meringu/murulang).

## What is missing

- **Records**: tuples whose parts have names.
- **Functions that are stored**, in a list or in another type.
- **Threads.** A program does one thing at a time, although several copies of it can run at once.
- **Text and lists from JavaScript.** They can go out of a module, but not in.
