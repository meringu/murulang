# Language reference

Murulang is a small, pure, strict functional language. A program is a set of functions, and a compiled program is a small
WebAssembly module with no imports.

## Files and layout

A source file is UTF-8 text, usually named `something.muru`. `#` starts a comment that runs to the end of the line.

Top-level declarations start in the first column. Everything indented below a declaration belongs to it. Indentation uses
spaces; a tab is an error.

A **block** is one or more lines at the same indentation: any number of bindings, then one expression, which is the
block's value. A block can follow `=`, `then`, `else` and `->`. Each of those can also be followed by a single expression
on the same line.

```muru
export hypotenuse : (f64, f64) -> f64
hypotenuse(a, b) =
  a2 = a * a
  b2 = b * b
  sqrt(a2 + b2)
```

An expression continues onto the next line when that line is indented further, when it starts with an operator other than
`-`, or inside parentheses. `then` and `else` may also start a line.

## Names

Names start with a letter or `_` and continue with letters, digits and `_`. These words are reserved: `and`, `else`,
`export`, `false`, `if`, `import`, `match`, `not`, `or`, `then`, `true`, `type`.

A local name is given a value once. Giving it another value in the same scope, or in a scope inside it, is an error.
A local name may hide a function of the same name.

## Types

| Type | Values |
|---|---|
| `i32`, `i64` | signed whole numbers of 32 and 64 bits; arithmetic wraps around on overflow |
| `f32`, `f64` | floating-point numbers of 32 and 64 bits |
| `bool` | `true` and `false` |
| `(A, B, ...)` | a tuple of two or more values |

`type Name = ...` gives a type another name. The two are interchangeable.

```muru
type Point = (f64, f64)

export flip : Point -> Point
flip((x, y)) = (y, x)
```

Tuples are never allocated. The compiler passes each part as a separate WebAssembly value.

### Signatures

`name : type` states the type of a function.

| Signature | Meaning |
|---|---|
| `limit : i32` | a constant |
| `half : f64 -> f64` | one argument |
| `add : (i32, i32) -> i32` | two arguments |
| `flip : ((f64, f64)) -> (f64, f64)` | one argument, which is a pair |

A signature is required on exported functions and optional everywhere else. Without one, the compiler works out the type
from the body and from the calls. A function has one type: the same function can't take an `i32` in one call and an `f64`
in another.

### Number literals

`42`, `1_000_000`, `0xff8800` and `0b1010` take whichever number type the surrounding code needs, and are `i32` if
nothing decides it. `1.5` and `2.5e-3` are `f64`, or `f32` where the surrounding code needs it. Decimal literals must fit
their type. Hexadecimal and binary literals may use all of its bits, so `0xffffffff` is the `i32` value `-1`.

Nothing else converts by itself. Use `i32(x)`, `i64(x)`, `f32(x)` and `f64(x)`.

## Functions

A function is one or more equations with the same name, written together. They are tried from top to bottom, and the first
one whose patterns and guard match gives the result.

```muru = 12
main = gcd(48, 36)

gcd(a, 0) = a
gcd(a, b) = gcd(b, a % b)
```

The equations must cover every possible argument, or the program doesn't compile. A guard might be false, so an equation
with a guard never counts towards this.

A function without parameters is a constant, and is used without parentheses.

### Patterns

| Pattern | Matches |
|---|---|
| `name` | anything, and names it |
| `_` | anything |
| `0`, `-1`, `2.5`, `true` | that value |
| `0 \| 1` | either; the alternatives can't name anything |
| `(p, q)` | a tuple whose parts match |

### Guards

`if` between the parameters and the `=` adds a condition.

```muru = -1
main = sign(-12)

sign(n) if n < 0 = -1
sign(0) = 0
sign(_) = 1
```

### Recursion

Murulang has no loops. A call that is the last thing a function does is a **tail call**. A function that tail-calls itself
compiles to a loop, and functions that tail-call each other use WebAssembly's tail-call instruction. Neither grows the
stack, however long they run.

For whole numbers this also covers a self-call whose result is only added to, or multiplied by, something else, as in
`n * factorial(n - 1)`. Any other recursion uses the stack, which overflows after some tens of thousands of nested calls.

## Expressions

### Operators

From tightest to loosest:

| Operators | Meaning | Works on |
|---|---|---|
| `-x` | negation | numbers |
| `*` `/` `%` | multiply, divide, remainder | numbers |
| `+` `-` | add, subtract | numbers |
| `<<` `>>` `>>>` | shift left, shift right keeping the sign, shift right filling with zeros | whole numbers |
| `&` | bitwise and | whole numbers |
| `^` | bitwise exclusive or | whole numbers |
| `\|` | bitwise or | whole numbers |
| `==` `!=` `<` `<=` `>` `>=` | comparison; gives a `bool` | numbers; `==` and `!=` also on `bool` |
| `not` | logical not | `bool` |
| `and` | true if both are; skips the right side if the left is false | `bool` |
| `or` | true if either is; skips the right side if the left is true | `bool` |
| `\|>` | `x \|> f(y)` means `f(x, y)` | any call |

Comparisons don't chain: write `0 < x and x < 10`.

Whole-number division rounds towards zero, and `%` takes the sign of its left side. Dividing a whole number by zero stops
the program with an error. Dividing a floating-point number by zero gives infinity or NaN.

### if

`if condition then a else b` is an expression, so it always has an `else`, and both sides have the same type.

### match

`match` compares a value with patterns, using the same rules as equations. Each case goes on its own line, indented.

```muru = 29
main = days(2, 2024)

days(month, year) =
  match month
    2 if leap(year) -> 29
    2 -> 28
    4 | 6 | 9 | 11 -> 30
    _ -> 31

leap(y) = y % 4 == 0 and (y % 100 != 0 or y % 400 == 0)
```

### Bindings

`name = value` inside a block names a value. `(a, b) = value` takes a tuple apart.

```muru = 302
main =
  (q, r) = divide(17, 5)
  q * 100 + r

divide(a, b) = (a / b, a % b)
```

### Built-in functions

| Function | Result | Works on |
|---|---|---|
| `i32(x)` `i64(x)` `f32(x)` `f64(x)` | `x` converted to that type | numbers and `bool` |
| `abs(x)` `min(a, b)` `max(a, b)` | as named | numbers |
| `sqrt(x)` `floor(x)` `ceil(x)` `trunc(x)` `round(x)` | as named; `round` sends halves to the even neighbour | `f32`, `f64` |
| `copysign(x, s)` | `x` with the sign of `s` | `f32`, `f64` |
| `popcount(x)` `leading_zeros(x)` `trailing_zeros(x)` | bit counts | whole numbers |
| `rotate_left(x, n)` `rotate_right(x, n)` | `x` with its bits rotated | whole numbers |
| `to_bits(x)` `from_bits(n)` | the bits of an `f64` as an `i64`, and back | `f64`, `i64` |

Converting a floating-point number to a whole number drops the fraction. Values that don't fit become the nearest one
that does, and NaN becomes 0.

A function of your own with the same name as a built-in one replaces it.

## Modules

`export name : type` makes a function callable from outside. `main` is always exported, takes no arguments, and doesn't
need a signature.

`import name from "file.wasm"` uses another Murulang module. Its exports are called as `name.function(...)`.

```muru = 0.49999999999999994
import math from "math.wasm"

main = math.sin(math.pi / 6)
```

The compiler looks for the file next to the source file, then among the [libraries it comes with](/libraries.html). It
copies the functions you use into your module, so the result still has no imports.

A module compiled by Murulang carries the types of its exports in a custom section named `murulang`. That is what makes
imports type-checked. Modules from other languages don't have the section and can't be imported yet.

## What the compiler may change

A function can't do anything except return a value, so the compiler is free to skip calls whose result isn't used,
compute something once instead of twice, and change the order of work. The result is the same, with one exception: a value
that is never used may never be computed, so a division by zero or an endless recursion hidden in it may not happen.
