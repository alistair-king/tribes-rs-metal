# The script language

`crates/engine/src/vm` runs TorqueScript. It knows nothing about Tribes. Engine functions are registered from outside, and objects live in a host that implements the `Objects` trait. In the game the host is `Sim`. The tests use a tiny one.

| File | Does |
|---|---|
| `lexer.rs` | Text to tokens |
| `parser.rs` | Tokens to a syntax tree of `Function`, `Statement` and expressions |
| `run.rs` | Runs the tree |
| `number.rs` | Converts between text and numbers as the C library did |
| `tags.rs` | Tagged strings, `'like this'` |
| `builtins.rs`, `builtins/` | Functions without game state: strings, words and fields, math, vectors, files |

## Values

A `Value` is `Text`, `Int(u32)` or `Float(f64)`. The type depends on where an expression stands, as in Torque's compiler: `+` wants floats, `@` wants text, `&` wants integers. `Want` names what is asked for. Variables hold text and a 32-bit float. These details matter, because stock scripts rely on the results of rounding.

## `Vm`

| Method | Does |
|---|---|
| `new(host, files)` | An empty machine with the built-in functions |
| `register(...)` | Adds an engine function with its least and greatest number of arguments |
| `link(namespace, parent)` | Says where to look next for a method |
| `exec(path, no_calls)`, `exec_source(name, source, no_calls)` | Runs a file or text. False after a syntax error |
| `eval_text(source)` | Runs text and returns the result. The tests use it a lot |
| `call(name, args)`, `call_method(id, name, args)` | Calls a function, or a method of an object |
| `has_method(id, name)` | Whether a script or the engine has it |
| `global(name)`, `set_global(name, value)` | Global variables, without the `$` |
| `print(level, text)` | Writes to the console, and to the terminal when `echo` is on |
| `files` | The `Vfs` |

An engine function is `fn(&mut Vm<H>, &[Rc<str>]) -> Value`. For a method, the first argument is the object's ID.

## How a function is found

For `%player.use(Disc)` the machine starts at the object's own namespace and follows the parents. In each namespace the newest active package wins, then the plain function. Engine functions are in the same table, so a package can override them and still reach them through `Parent::`.

Lookup happens at every call. That makes `activatePackage` in the middle of a match work.

## Limits

One call from outside may run 50 million statements and nest 200 calls. After that it is stopped with an error in the console. The console keeps 10,000 lines.

## `Objects`

What a host must offer: `find`, `namespace`, `field`, `set_field`, `create` and `add`. The ones that can run scripts take the whole machine, since `onAdd` may do anything, even delete the object that is being added.
