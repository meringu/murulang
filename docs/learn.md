# Learn Murulang

Murulang is a small functional language that compiles to WebAssembly. You describe what a value is, as a set of
equations, and the compiler turns them into a module of a few hundred bytes that a web page can call.

This page goes through the whole language. Every program on it opens in the playground, where you can change it.

## A first program

```muru = 42
main = 6 * 7
```

`main` is a constant: a name, `=`, and its value. The playground and `muru run` show what `main` is.

A function has parameters in parentheses. Anything after `#` is a comment.

```muru = 25
main = square(3) + square(4)

# Multiplies a number by itself
square(n) = n * n
```

The order of the functions in a file doesn't matter.

## Equations

A function can have several equations. They are tried from top to bottom, and the first that fits gives the result.

```muru = 120
main = factorial(5)

factorial(0) = 1
factorial(n) = n * factorial(n - 1)
```

Read it as two facts: the factorial of 0 is 1, and the factorial of any other `n` is `n` times the factorial of the number
before it. The `0` and the `n` are **patterns**. A number matches itself, and a name matches anything.

Add `if` and a condition for cases that a pattern can't express. This is a **guard**.

```muru = 832040
main = fib(30)

fib(n) if n < 2 = n
fib(n) = fib(n - 1) + fib(n - 2)
```

The compiler checks that your equations cover everything. This one has no answer for 2, so it doesn't compile:

```muru error
main = name(1)

name(0) = 10
name(1) = 20
```

Use `_` for a value you don't need. `name(_) = 0` at the end would fix it.

## Choosing

`if` gives one of two values, so it always has an `else`.

```muru = 7
main = larger(7, 3)

larger(a, b) = if a > b then a else b
```

`match` compares a value with patterns in the middle of an expression. `|` between patterns means either of them.

```muru = 30
main = days(6)

days(month) =
  match month
    2 -> 28
    4 | 6 | 9 | 11 -> 30
    _ -> 31
```

Conditions combine with `and`, `or` and `not`.

## Naming steps

A body can be a block: indented lines that name values, then the result on the last line.

```muru = 5
main = distance(1, 2, 4, 6)

distance(x1, y1, x2, y2) =
  dx = x2 - x1
  dy = y2 - y1
  sqrt(dx * dx + dy * dy)
```

A name keeps its value. There is no way to change it later, and giving the same name a second value is an error. If you
want a different value, give it a different name.

## Going around without loops

Murulang has no `for` or `while`. A function calls itself with new arguments instead. To add up the numbers from 1 to
100:

```muru = 5050
main = sum(100, 0)

sum(0, total) = total
sum(n, total) = sum(n - 1, total + n)
```

The last thing `sum` does is call itself. That is a **tail call**, and it compiles to a loop, so it can run a billion
times without using more memory.

For whole numbers you don't need the extra parameter. The compiler turns this into the same loop:

```muru = 5050
main = sum(100)

sum(0) = 0
sum(n) = n + sum(n - 1)
```

## Types

Every value has a type: `i32` and `i64` are whole numbers, `f32` and `f64` have decimals, and `bool` is `true` or
`false`. You have seen none of them so far because the compiler works them out. In the playground, hold the mouse over a
name to see its type.

You can write the type yourself, on the line above the function:

```muru = 2.5
main = average(2, 3)

average : (f64, f64) -> f64
average(a, b) = (a + b) / 2
```

Read `(f64, f64) -> f64` as "takes two `f64` and gives an `f64`". A literal such as `2` becomes the type that is needed.
Other values don't change type by themselves, so mixing them is an error:

```muru error
main = half(3)

half : i32 -> f64
half(n) = n * 0.5
```

Convert it first, with the name of the type you want: `f64(n) * 0.5`.

## Several values at once

A tuple groups values. A function can take one and give one back, and `(a, b) = ...` takes it apart.

```muru = (3, 2)
main = divide(17, 5)

divide(a, b) = (a / b, a % b)
```

`type` gives a type a shorter name:

```muru = (4.0, 6.0)
type Point = (f64, f64)

main = add((1, 2), (3, 4))

add : (Point, Point) -> Point
add((ax, ay), (bx, by)) = (ax + bx, ay + by)
```

Tuples cost nothing. They never exist in memory; their parts travel as separate values.

## Pipes

`x |> f(y)` is another way to write `f(x, y)`. It puts steps in the order they happen.

```muru = 16
main = 3 |> add(1) |> times(4)

add(a, b) = a + b
times(a, b) = a * b
```

## Using libraries

`import` makes the functions of another module available, under a name of your choice.

```muru = 1024
import math from "math.wasm"

main = math.pow(2, 10)
```

Five [libraries](/libraries.html) come with the language: `math`, `vec`, `color`, `noise` and `solid`. They are WebAssembly
modules written in Murulang, and you can make your own the same way. The compiler reads the types of the functions from
the module, so a wrong argument is an error in your program before it ever runs.

## Pictures

A picture is a function too. Export a function called `pixel` that takes a position and gives a colour, and the playground
calls it once for every point. `x` goes from 0 at the left to 1 at the right, and `y` from 0 at the top to 1 at the
bottom. The colour is red, green and blue, each from 0 to 1.

```muru live
export pixel : (f64, f64) -> (f64, f64, f64)
pixel(x, y) = (x, y, 0.5)
```

`export` makes a function callable from outside the module. An exported function always needs its type written down.

To draw a shape, ask whether the point is inside it:

```muru live
export pixel : (f64, f64) -> (f64, f64, f64)
pixel(x, y) if inside(x - 0.5, y - 0.5, 0.3) = (1, 0.8, 0.2)
pixel(_, _) = (0.1, 0.2, 0.35)

inside(x, y, radius) = x * x + y * y < radius * radius
```

Add a third parameter and the picture moves. It is the time in seconds.

```muru live
import color from "color.wasm"
import math from "math.wasm"

export pixel : (f64, f64, f64) -> (f64, f64, f64)
pixel(x, y, time) =
  distance = math.hypot(x - 0.5, y - 0.5)
  wave = math.sin(distance * 40 - time * 4)
  color.hsv(distance + time / 10, 0.6, 0.6 + wave * 0.3)
```

Nothing is remembered between one point and the next, or between frames. The colour depends only on the arguments. That is
also what makes it quick: the playground can work on many rows at the same time.

## Where next

- Change some of the [examples](/examples.html).
- Make sounds and games with the [playground guide](/playground.html).
- Look up a rule in the [language reference](/reference.html).
- Put a program [on your own page](/javascript.html).
