# Learn Murulang

Murulang is a small functional language that compiles to WebAssembly. You write functions as
equations. The compiler turns them into a WebAssembly file, which can run as a command or in a web page.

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

Read it as two facts: the factorial of 0 is 1, and the factorial of any other `n` is `n` times the factorial of the
number before it. The `0` and the `n` are **patterns**. A number matches itself, and a name matches anything.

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

```muru = (4, 6)
type Point = (f64, f64)

main = add((1, 2), (3, 4))

add : (Point, Point) -> Point
add((ax, ay), (bx, by)) = (ax + bx, ay + by)
```

A tuple takes no memory: the compiler passes its parts as separate values.

## Records

With more than two or three values it gets hard to remember which is which. A record gives each one a name:

```muru = 31
type Player = Player(name : bytes, x : i32, score : i32)

main = total(win(Player(name = "Ana", x = 4, score = 21)), 0)

win(player) = Player(score = player.score + 10, ..player)

total(player, extra) = player.score + extra
```

`player.score` reads a field. `Player(score = ..., ..player)` makes a new player that has everything from the old one but
the score. A record takes no memory either.

## Pipes

`x |> f(y)` is another way to write `f(x, y)`. It puts steps in the order they happen.

```muru = 16
main = 3 |> add(1) |> times(4)

add(a, b) = a + b
times(a, b) = a * b
```

## Text

Text goes in double quotes. `++` joins two texts, and `len` counts the bytes.

```muru = "Kia ora, Ana!"
main = greet("Ana")

greet(name) = "Kia ora, " ++ name ++ "!"
```

The type of text is `bytes`: a row of bytes, usually in UTF-8. `text[0]` is the first
byte as a number, and `'a'` is the number of the letter a. A text can also be a pattern, with the rest of it named:

```muru = "verbose"
main = option("--verbose")

option("--" ++ name) = name
option(_) = "not an option"
```

## Lists

A list holds any number of values of one type. Its patterns take it apart from the front: `[]` is the empty list, and
`[first, ..rest]` is one with at least one item.

```muru = 10
main = sum([1, 2, 3, 4])

sum([]) = 0
sum([first, ..rest]) = first + sum(rest)
```

`++` joins lists, `len` counts their items, and `list[0]` is the first one. Lists never change either: joining gives a
new list. If the program doesn't use the old one again, the new items go into its memory and nothing is copied, so
adding items one by one is fast.

A long list can have a line for each item, with a comma after the last one too and `]` on a line of its own.

## Using libraries

`import` makes the functions of another file available. This one comes with Murulang:

```muru = 1024
import std/math

main = math.pow(2, 10)
```

There are [libraries](/libraries.html) for mathematics, text, lists, files, time and more. A file of your own goes in
quotes, as in `import "shapes.muru"`.

## Functions as arguments

A function can take another function. `list.map` calls the one you give it for every item:

```muru = "ANA, BEN"
import std/bytes
import std/list

main = bytes.join(list.map(["Ana", "Ben"], bytes.upper), ", ")
```

`x => ...` is a function without a name, for when it is only needed once. It can use the names around it.

```muru = 3
import std/list

main = above([4, 8, 15, 16], 5)

above(numbers, limit) = len(list.filter(numbers, n => n > limit))
```

## Types with cases

`type` can also list the forms that a value takes. Each case has a name with a capital letter, and can hold values.

```muru = 15
type Shape = Circle(f64) | Box(f64, f64) | Nothing

main = area(Box(3, 5))

area : Shape -> f64
area(Circle(radius)) = 3.14159 * radius * radius
area(Box(width, height)) = width * height
area(Nothing) = 0
```

Leave one out, and the compiler says which.

Two such types are always there. `Option(a)` is `Some(value)` or `None`, for a value that may be missing. `Result(a)` is
`Ok(value)` or `Error(message)`, for work that can fail. A `match` has to cover both cases:

```muru = "not a number"
import std/bytes

main = double("4x")

double(text) =
  match bytes.to_int(text)
    Some(n) -> bytes.from_int(n * 2)
    None -> "not a number"
```

## Tables

`std/map` finds a value by its key. This program counts how often each word occurs:

```muru = "a 2, b 3, c 1"
import std/bytes
import std/list
import std/map

main =
  counts = list.fold(bytes.split("b a b c b a", ' '), map.empty, count)
  bytes.join(list.map(map.pairs(counts), line), ", ")

count(counts, word) = map.update(counts, word, 0, n => n + 1)

line((word, n)) = word ++ " " ++ bytes.from_int(n)
```

A key can be anything that `<` can compare: numbers, text, tuples and more. Finding one of a million keys takes about 20
steps.

## Doing things

So far, every function has only worked out a value. A function that does something, such as printing or reading a file,
has a name that ends in `!`. A program that does things starts at `main!`.

```muru prints = Hello!\nHow are you?
import std/io

main! =
  io.print!("Hello!\n")
  io.print!("How are you?\n")
```

The lines of the block run from top to bottom. `io.print!` has no result to give, so it gives `()`. When a
line gives something else, name it, or write `_ = ` in front to say that you don't need it.

Only a function with a `!` may use another one with a `!`. So a function without a `!` always gives the same
answer for the same arguments, and never prints or changes a file.

```muru error
import std/io

main = double(2)

double(n) =
  io.print!("doubling\n")
  n * 2
```

`main!(args)` gets what is typed after the program's name. This one prints a file, or says what went wrong:

```muru
import std/file
import std/io

main!([name]) =
  match file.read!(name)
    Ok(text) -> io.print!(text)
    Error(why) -> io.warn!(name ++ ": " ++ why)
main!(_) = io.warn!("which file?")
```

Save it as `show.muru` and run it with `muru run show.muru notes.txt`. The playground has no files, so
there it can only warn.

## Pictures

The library `std/browser` draws on a web page. The playground also has a file called `canvas.muru`, written in Murulang
with `std/browser`, which makes pictures shorter to write. You can open it and read it like the other examples.
`canvas.picture!` wants a function that takes a position and gives a colour, and calls it once for every point. `x` goes from 0 at the left to 1 at the right, and `y`
from 0 at the top to 1 at the bottom. The colour is red, green and blue, each from 0 to 1.

```muru live
import "canvas.muru"

main! = canvas.picture!((x, y) => (x, y, 0.5))
```

To draw a shape, ask whether the point is inside it:

```muru live
import "canvas.muru"

main! = canvas.picture!(sun)

sun(x, y) if inside(x - 0.5, y - 0.5, 0.3) = (1, 0.8, 0.2)
sun(_, _) = (0.1, 0.2, 0.35)

inside(x, y, radius) = x * x + y * y < radius * radius
```

`canvas.animate!` gives the function the time in seconds as well, and the picture moves.

```muru live
import "canvas.muru"
import "color.muru"
import std/math

main! = canvas.animate!(rings)

rings(x, y, time) =
  distance = math.hypot(x - 0.5, y - 0.5)
  wave = math.sin(distance * 40 - time * 4)
  color.hsv(distance + time / 10, 0.6, 0.6 + wave * 0.3)
```

`rings` has no `!`: its colour depends only on its arguments. So the playground can calculate several rows of the
picture at the same time, one on each processor core.

## Buttons and fields

A program can show a page of its own. This one counts clicks: `next!` gives the next state for each event, and `page` the
elements to show for it.

```muru
import std/browser
import std/bytes

main! = browser.app!(0, next!, page)

next!(count, browser.Click(_)) = count + 1
next!(count, _) = count

page(count) = [
  browser.Text("Clicked: " ++ bytes.from_int(count)),
  browser.Button("again", "Click here"),
]
```

[Buttons and fields](/playground.html#buttons-and-fields) lists the other elements.

## Where next

- Change some of the [examples](/examples.html).
- Make sounds and games with the [playground guide](/playground.html).
- Look up a rule in the [language reference](/reference.html).
- Run programs [on your own page or as commands](/javascript.html).
