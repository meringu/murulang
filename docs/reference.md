# Language reference

Murulang is a small, strict functional language. A program is a set of functions, and a compiled program is a small
WebAssembly module.

## Files and layout

A source file is UTF-8 text, usually named `something.muru`. `#` starts a comment that runs to the end of the line.

Top-level declarations start in the first column. Everything indented below a declaration belongs to it. Indentation
uses spaces; a tab is an error.

A **block** is one or more lines at the same indentation: any number of bindings and calls, then one expression, which
is the block's value. A block can follow `=`, `then`, `else`, `->` and `=>`. Each of those can also be followed by a
single expression on the same line.

```muru
export hypotenuse : (f64, f64) -> f64
hypotenuse(a, b) =
  a2 = a * a
  b2 = b * b
  sqrt(a2 + b2)
```

An expression continues onto the next line when that line is indented further, when it starts with an operator other
than `-`, or inside parentheses and brackets. `then` and `else` may also start a line.

## Names

Names start with a letter or `_` and continue with letters, digits and `_`. The name of a function that has
[effects](#effects) ends in `!`. The cases of a type start with a capital letter, and so do types by custom.

These words are reserved: `and`, `else`, `export`, `false`, `host`, `if`, `import`, `match`, `not`, `or`, `then`,
`true`, `type`.

A local name is given a value once. Giving it another value in the same scope, or in a scope inside it, is an error.
A local name may hide a function of the same name.

## Types

| Type | Values |
|---|---|
| `i32`, `i64` | signed whole numbers of 32 and 64 bits; arithmetic wraps around on overflow |
| `f32`, `f64` | floating-point numbers of 32 and 64 bits |
| `bool` | `true` and `false` |
| `bytes` | text, or any other row of bytes |
| `[A]` | a list of values of one type |
| `(A, B, ...)` | a tuple of two or more values |
| `()` | the single value `()`, for functions that have no result |
| `A -> B`, `(A, B) -> C` | a function; only for [parameters](#functions-as-arguments) |

`type Name = ...` gives a type another name. The two are interchangeable.

```muru
type Point = (f64, f64)

export flip : Point -> Point
flip((x, y)) = (y, x)
```

### Types with cases

`type` can also list cases, with `|` between them. A case can hold values, whose types are in parentheses. Using the
case's name makes a value, and in a pattern it takes the value apart.

```muru = 6
type Tree = Leaf | Node(Tree, i32, Tree)

main = total(Node(Node(Leaf, 1, Leaf), 2, Node(Leaf, 3, Leaf)))

total(Leaf) = 0
total(Node(left, n, right)) = total(left) + n + total(right)
```

A type with one case makes a new type that can't be mixed up with what it holds: `type Metres = Metres(f64)`.

A type can have parameters, written in small letters: `type Pair(a, b) = Pair(a, b)`. These two are part of the
language:

```muru part
type Option(a) = Some(a) | None
type Result(a) = Ok(a) | Error(bytes)
```

### Records

A type with one case can give its values names. They are called fields, and such a type is a record.

```muru = 5
type Point = Point(x : f64, y : f64)

main = distance(Point(x = 1, y = 2), Point(x = 4, y = 6))

distance(a, b) =
  dx = b.x - a.x
  dy = b.y - a.y
  sqrt(dx * dx + dy * dy)
```

| Written as | Meaning |
|---|---|
| `Point(x = 1, y = 2)` | a new value; the fields can be in any order |
| `Point(1, 2)` | the same, by the order of the fields in the type |
| `p.x` | one field |
| `Point(x = 5, ..p)` | a new value like `p`, but with another `x` |
| `Point(x = a, y = b)` | as a pattern: names both fields |
| `Point(x = 0, ..)` | as a pattern: `x` has to match, and the others can be anything |

A list or text in a field is changed in place if nothing else uses the old record, so
`Game(moves = game.moves ++ [move], ..game)` copies nothing.

If nothing else says what the type of `p` is, `p.x` takes it to be the only type in the file that has a field `x`, or
the only one in the files that it imports.

### Types from other files

A type and its cases from an imported file are used with the file's name, as in `file.Kind` and `file.Folder`.

### Signatures

`name : type` states the type of a function.

| Signature | Meaning |
|---|---|
| `limit : i32` | a constant |
| `half : f64 -> f64` | one argument |
| `add : (i32, i32) -> i32` | two arguments |
| `flip : ((f64, f64)) -> (f64, f64)` | one argument, which is a pair |
| `each! : ([a], a ->! ()) -> ()` | a list of anything, and a function with effects |

A signature is required on exported functions and optional everywhere else. Without one, the compiler works out the type
from the body and from the calls, and the function has that one type.

A single small letter stands for any type. A function that works on more than one type needs a signature that says so:

```muru = ("two", 2)
main = (last(["one", "two"], ""), last([1, 2], 0))

last : ([a], a) -> a
last([], other) = other
last([x, ..rest], _) = last(rest, x)
```

### Literals

`42`, `1_000_000`, `0xff8800` and `0b1010` take whichever number type the surrounding code needs, and are `i32` if
nothing decides it. `1.5` and `2.5e-3` are `f64`, or `f32` where the surrounding code needs it. Decimal literals must
fit their type. Hexadecimal and binary literals may use all of its bits, so `0xffffffff` is the `i32` value `-1`.

Nothing else converts by itself. Use `i32(x)`, `i64(x)`, `f32(x)` and `f64(x)`.

`"text"` is a `bytes` value with the UTF-8 of what is between the quotes, which has to be on one line. `'a'` is the
number of a single byte, 97 here, and takes any whole-number type that it is needed as. Both understand these escapes:

| Escape | Byte |
|---|---|
| `\n` `\t` `\r` `\0` | new line, tab, carriage return, zero |
| `\\` `\"` `\'` | the character itself |
| `\x1b` | the byte with that hexadecimal number |

`[1, 2, 3]` is a list, and `[]` an empty one. A longer one can have a line for each item. A comma after the last item is
allowed, there and in calls, and the closing bracket can be in the first column:

```muru = 3
main = len(days)

days = [
  "Friday",
  "Saturday",
  "Sunday",
]
```

## Functions

A function is one or more equations with the same name, written together. They are tried from top to bottom, and the
first one whose patterns and guard match gives the result.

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
| `0`, `-1`, `2.5`, `true`, `'a'`, `"text"` | that value |
| `0 \| 1` | either; the alternatives can't name anything |
| `(p, q)` | a tuple whose parts match |
| `Some(p)`, `None` | a value of that case, whose values match |
| `Point(x = p, ..)` | a [record](#records) whose fields match; `..` stands for the ones that aren't named |
| `[p, q]` | a list of two items that match, or two bytes |
| `[p, ..rest]` | one or more items; `rest` names the others, and may be left out |
| `"--" ++ rest` | text that starts like that, and names what follows |

### Guards

`if` between the parameters and the `=` adds a condition.

```muru = -1
main = sign(-12)

sign(n) if n < 0 = -1
sign(0) = 0
sign(_) = 1
```

### Functions as arguments

A parameter can be a function. The argument is the name of a function, one from a library, or one written on the spot:
`x => x + 1`, or `(x, y) => x + y` for two parameters. What comes before `=>` can be patterns that always match, and
what comes after it can be a block. It may use the names around it.

```muru = 12
main = twice(3, n => n * 2)

twice : (a, a -> a) -> a
twice(x, f) = f(f(x))
```

Functions are only for passing along. They can't be the result of a function, or be part of a tuple, a list or another
type. The compiler makes a copy of `twice` for each function that it is given, and the copy calls that
function directly.

### Recursion

Murulang has no loops. A call that is the last thing a function does is a **tail call**. A function that tail-calls
itself compiles to a loop, and functions that tail-call each other use WebAssembly's tail-call instruction. Neither
grows the stack, however long they run.

For whole numbers this also covers a self-call whose result is only added to, or multiplied by, something else, as in `n
* factorial(n - 1)`. Any other recursion uses the stack, which overflows after some tens of thousands of nested calls.

## Effects

Reading, printing, drawing, asking for the time or a random number: these are effects. A function that has one, or calls
one that does, has a name that ends in `!`. Other functions are pure: they give the same result for the same arguments,
and calling them changes nothing.

- Only a function whose name ends in `!` can use another one that does.
- A pure function can be used anywhere.
- The type of a parameter that is a function with effects is written with `->!`, and its name ends in `!` too. A pure
  function can be given for it.
- Each line of a block runs in order. A line that isn't the last has to give `()`, or its value has to be given a name.
  `_ =` drops it.
- A function without parameters runs each time that it is mentioned. `time.now!` can give a different time every time.

```muru prints = 1\n4\n9
import std/bytes
import std/io

main! = each!([1, 2, 3], n => io.print!(bytes.from_int(n * n) ++ "\n"))

each! : ([a], a ->! ()) -> ()
each!([], _) = ()
each!([x, ..rest], act!) =
  act!(x)
  each!(rest, act!)
```

### main

A program is run in one of two ways.

`main = ...` is a constant. `muru run` and the playground show its value.

`main! = ...` is a command, and starts when the program does. `main!(args) = ...` gets the arguments that the command
was given as a list of `bytes`, without the name of the command. If it gives an `i32`, that is the command's exit
status, where 0 says that all went well. If it gives `()`, the status is 0.

## Expressions

### Operators

From tightest to loosest:

| Operators | Meaning | Works on |
|---|---|---|
| `x[i]` | the item or byte at a position, from 0 | lists and `bytes` |
| `x.name` | a field | [records](#records) |
| `-x` | negation | numbers |
| `*` `/` `%` | multiply, divide, remainder | numbers |
| `+` `-` | add, subtract | numbers |
| `++` | join | lists and `bytes` |
| `<<` `>>` `>>>` | shift left, shift right keeping the sign, shift right filling with zeros | whole numbers |
| `&` | bitwise and | whole numbers |
| `^` | bitwise exclusive or | whole numbers |
| `\|` | bitwise or | whole numbers |
| `==` `!=` `<` `<=` `>` `>=` | comparison; gives a `bool` | everything but functions |
| `not` | logical not | `bool` |
| `and` | true if both are; skips the right side if the left is false | `bool` |
| `or` | true if either is; skips the right side if the left is true | `bool` |
| `\|>` | `x \|> f(y)` means `f(x, y)` | any call |

Comparisons don't chain: write `0 < x and x < 10`. Text, lists and tuples are compared part by part from the front, and
of two that start the same the shorter one comes first. Cases are in the order that the type lists them.

Whole-number division rounds towards zero, and `%` takes the sign of its left side. Dividing a whole number by zero
stops the program with an error, and so does `x[i]` with a position that isn't there. Dividing a floating-point number
by zero gives infinity or NaN.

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

`name = value` inside a block names a value. A pattern that always matches takes it apart.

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
| `len(x)` | how many items or bytes there are, as an `i32` | lists and `bytes` |
| `slice(x, from, to)` | the part from position `from` up to, but not including, `to` | lists and `bytes` |
| `byte(n)` | one byte, from the lowest 8 bits of `n` | `i32` |

Converting a floating-point number to a whole number drops the fraction. Values that don't fit become the nearest one
that does, and NaN becomes 0.

`slice` gives what there is: positions outside of the list or text are moved to its nearest end.

A function of your own with the same name as a built-in one replaces it.

## Modules

`export name : type` makes a function callable from outside the file. `main` and `main!` are always exported, and don't
need a signature.

| Import | Finds |
|---|---|
| `import std/math` | a [library](/libraries.html) that comes with Murulang |
| `import "parts/shape.muru"` | a source file, from the folder of the file that imports it |
| `import "shape.wasm"` | a module that `muru build` made, for when you don't have its source |

The functions are used as `math.sin(...)`: the name is the last part of the path, without its ending. `as` gives another
one, as in `import "shape.muru" as s`. Two files can't import each other.

```muru = 0.49999999999999994
import std/math

main = math.sin(math.pi / 6)
```

What you use is copied into your module, so a program is always a single file.

Import the source where you can. It has everything that the file exports: functions on any type, functions with effects,
and the types themselves.

The compiler checks calls to a `.wasm` file too. `muru build` writes the types of its exports in a custom
section named `murulang`, and a wrong argument is an error in your program. Only pure functions that work on numbers,
bools and tuples of them can be used. A module from another compiler has no such section and is refused; run it next to
your program and use it through [`host`](#functions-of-the-host).

## Functions of the host

A program can ask what runs it for functions. `host` names one, with its type and the module that WebAssembly looks for
it in:

```muru part
host beep! : (f64, i32) -> () from "speaker"
```

The host is asked for `beep` from `speaker`, without the `!`. A host function without a `!` is taken to be pure, so
calls to it may be shared or left out.

| Type | What the host gets |
|---|---|
| numbers and `bool` | a WebAssembly value; a `bool` is an `i32` of 0 or 1 |
| a tuple | a value for each part |
| `bytes` | the address and the length, in the exported `memory`; only valid during the call |
| a function | its place in the exported `table`; it can't use names from around it |
| a type that is a small letter | values that the host may keep, and give to a function from the same call |

Results can be numbers, bools, tuples of them, and values of a type that is a small letter.

Two hosts have libraries. `std/browser` uses the functions of [`browser.js`](/javascript.html#pages-drawing-games-and-sound), for
programs on a web page. The libraries for files, printing, time and random numbers use [WASI](https://wasi.dev), so that any
WASI host can run a command. [Using it from JavaScript](/javascript.html#what-a-program-asks-for) shows how to be one.

## Memory

Numbers, bools, tuples and small types with cases are never put in memory. Text, lists and larger types are, and their
memory is used again as soon as the last use is over. There is no garbage collector: the program counts how many places
use a value, and frees it at zero. A value can't contain itself, so every count reaches zero in the end.

`++` and list patterns on a value that isn't used again change it in place instead of copying it.

## What the compiler may change

The compiler is free to skip calls of pure functions whose result isn't used, compute something once instead of twice,
and change the order of work. The result is the same, with one exception: a value that is never used may never be
computed, so a division by zero or an endless recursion hidden in it may not happen.

Functions with effects run exactly when the program says, in order.
