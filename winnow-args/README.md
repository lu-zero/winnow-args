# winnow-args

[![LICENSE](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Crates.io](https://img.shields.io/crates/v/winnow-args.svg)](https://crates.io/crates/winnow-args)
[![docs.rs](https://docs.rs/winnow-args/badge.svg)](https://docs.rs/winnow-args)
[![CI](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml/badge.svg)](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml)
[![dependency status](https://deps.rs/repo/github/lu-zero/winnow-args/status.svg)](https://deps.rs/repo/github/lu-zero/winnow-args)

Command line parsing built from [winnow](https://github.com/winnow-rs/winnow)
parsers, with a derive.

winnow-args parses a program's arguments into typed values, typically a
struct with one field per flag or positional. It distinguishes:

- **flags**, long (`--verbose`) or short (`-v`), bundled (`-vq` for `-v -q`);
- **values**, the next word (`--path /tmp`, `-p /tmp`) or attached
  (`--path=/tmp`, `-p/tmp`);
- **positionals**, words by position, `a` and `b` in `cp a b`;
- **subcommands**, a word selecting a command of its own, `add` in
  `git add -p`;
- `--`, after which every word is a positional.

A failed parse returns an `Error` with its kind, the word at fault and its
offset.

## Performance

The measurements, the method and why the cost of a parse does not grow with
the number of commands are in the repository's
[benchmarks](https://github.com/lu-zero/winnow-args/tree/HEAD/benchmarks).

![Time per parse for two command lines, log scale: winnow-args against usage, clap and bpaf](https://raw.githubusercontent.com/lu-zero/winnow-args/HEAD/docs/performance.svg)

## Usage

A program says which of these it takes in one of two ways:

- `#[derive(Args)]` on a struct: a field's type says how many values it
  takes and what they convert to, its doc comment is its help. Most programs
  use the derive.
- By hand, with `winnow_args::combinator`: a flag is a winnow parser,
  combined with `alt` or `dispatch!`.

Either way the words are read where the shell left them: nothing is copied
or re-split, and bytes need not be UTF-8 until a value asks for text. Both
cover command lines older than `--long`: `+x` options as in a bash builtin,
flags whose order matters as in `ld`.

<details>
<summary>Install and an example</summary>

```sh
cargo add winnow-args
```

```rust
use std::path::PathBuf;
use winnow_args::Args;

#[derive(Args, Debug)]
struct Cli {
    /// Say more.
    #[arg(short, long)]
    verbose: bool,
    /// Where to look.
    #[arg(short, long)]
    path: Option<PathBuf>,
    #[arg(positional)]
    files: Vec<String>,
}

fn main() {
    let cli = Cli::parse(); // prints help or the error, and exits, if it must
    println!("{cli:?}");
}
```

</details>

A test calls `Cli::parse_from(["-v", "a"])`, without the program name, and
gets a `Result`. [`examples/example.rs`](https://github.com/lu-zero/winnow-args/blob/HEAD/examples/example.rs)
writes that command line by hand as well, with `alt` and with `dispatch!`.
The [crate docs](https://docs.rs/winnow-args) list the entry points, and each
derive's page lists every attribute it takes.

## Features

Of the 52 features in the full comparison, winnow-args builds in 45, offers 1
with some work and lacks 6. usage is close behind; bpaf and clap cover fewer.

![Features matched against usage, bpaf and clap](https://raw.githubusercontent.com/lu-zero/winnow-args/HEAD/docs/features.svg)

<details>
<summary>All 52 features, compared with usage, bpaf and clap</summary>

`✓` built in · `~` possible with some work, or in a companion crate · `–` not
offered. Read from the projects' documentation: usage 7.5, bpaf 0.9, clap 4.

**How the parser is made**

| | winnow-args | usage | bpaf | clap |
|---|:-:|:-:|:-:|:-:|
| Derive | ✓ | ✓ | ✓ | ✓ |
| Parser generated at compile time | ✓ | ✓ | – | – |
| Combinators, without a macro | ✓ | – | ✓ | ~ builder |
| A CLI built at runtime | – | ✓ `usage-lib`, `usage-dynamic` | ✓ | ✓ builder |
| Words borrowed, not copied | ✓ | ✓ | – | – |
| Non-UTF-8 values | ✓ Unix | ✓ | ✓ | ✓ |

**Flags and values**

| | winnow-args | usage | bpaf | clap |
|---|:-:|:-:|:-:|:-:|
| Short bundles, aliases, counts | ✓ | ✓ | ✓ | ✓ |
| Repeated and delimited values | ✓ | ✓ | ~ no delimiter | ✓ |
| Value enums, choices | ✓ | ✓ | ~ `FromStr` | ✓ |
| `env`, defaults | ✓ | ✓ | ✓ | ✓ |
| Optional value (`--color[=WHEN]`) | ✓ | ✓ | ~ | ✓ |
| `require_equals`, hyphen values, negative numbers | ✓ | ✓ | ~ | ✓ |
| Signed values (`+N` / `-N`) | ✓ `numeric` | ~ sigil `+` | ~ | ~ |
| `--no-x` negation | ✓ | ✓ | ~ | ~ |
| A flag taking several words, a fixed number or a range | ✓ | ✓ | ~ | ✓ |
| Custom value parser in the derive | ✓ `parse_with` | ~ `FromStr` type | ✓ | ✓ |
| Defaults computed, or depending on another flag | ✓ | ✓ | ~ | ✓ |

**Shell and linker conventions**

| | winnow-args | usage | bpaf | clap |
|---|:-:|:-:|:-:|:-:|
| `+x` options (shell builtins) | ✓ | – | ~ | – |
| Long options with one dash (GNU `ld`) | ✓ | – | ~ | – |
| Keyword vocabularies (`-z now`) | ✓ | – | ~ | – |
| Flags kept in command-line order | ✓ | ~ ordered group | ~ | ~ indices |
| Unknown flags kept as words, or collected | ✓ | ✓ | ~ | ~ |
| Sigil arguments, clauses | – | ✓ | ~ | – |
| Response files (`@file`) | ✓ | ✓ | – | ~ |

Unknown flags are errors here unless `unknown_flags = "value"`; usage keeps
the word. That default is a decision in
[`CHECKLIST.md`](https://github.com/lu-zero/winnow-args/blob/HEAD/docs/CHECKLIST.md).
`OsString` and `PathBuf` keep non-UTF-8 bytes on Unix only.

**Positionals and subcommands**

| | winnow-args | usage | bpaf | clap |
|---|:-:|:-:|:-:|:-:|
| Positionals, `--`, a trailing list | ✓ | ✓ | ✓ | ✓ |
| Words after `--` only, or `--` kept | ✓ | ✓ | ~ | ✓ |
| Subcommands, nested, with aliases | ✓ | ✓ | ✓ | ✓ |
| A subcommand declared as a variant with fields | ✓ | ✓ | ✓ | ✓ |
| Global flags | ✓ | ✓ | – (0.10: ✓) | ✓ |
| Shared flags (`flatten`) | ✓ | ✓ | ✓ | ✓ |
| Default subcommand | ✓ | ✓ | ~ | ~ |
| External subcommands, multicall | ✓ | ✓ | ~ | ✓ |
| Subcommands discovered at runtime | – | ✓ | ~ | ~ |

**Rules**

| | winnow-args | usage | bpaf | clap |
|---|:-:|:-:|:-:|:-:|
| Conflicts, requirements, groups | ✓ | ✓ | ~ by composition | ✓ |
| Conditional requirements (`required_if`) | ✓ | ✓ | ~ | ✓ |
| Flag constraints checked at compile time | ✓ | – | ~ types | – |
| Cross-field validation hook | ✓ `validate` | ✓ | ✓ `guard` | ~ |

**Help, errors, completion**

| | winnow-args | usage | bpaf | clap |
|---|:-:|:-:|:-:|:-:|
| Help from doc comments, wrapped, coloured | ✓ | ✓ | ✓ | ✓ |
| Help prose left out of the binary by a feature | ✓ | ~ help as a whole | – | – |
| Examples, a paragraph under a heading, a flag's note and warning | ✓ | ✓ | ~ | ~ after-help text |
| Subcommands laid out on their parent's page | ✓ | ✓ | – | ✓ |
| The default subcommand's page after the root's | ✓ | ✓ | – | – |
| "Did you mean" suggestions | ✓ | ✓ | ✓ | ✓ |
| Completion scripts | ✓ | ✓ | ✓ | ~ `clap_complete` |
| Completion of values by hint or function | ✓ | ✓ | ✓ | ~ |
| Man pages, markdown | ~ `winnow-args-man`, `-markdown` | ✓ | ✓ | ~ `clap_mangen` |
| Environment variables a command documents but no flag reads | ✓ | – | – | – |
| Deprecated flags with warnings | ✓ | ✓ | – | – |

**Around the parser**

| | winnow-args | usage | bpaf | clap |
|---|:-:|:-:|:-:|:-:|
| A portable spec of the CLI | – | ✓ | – | – |
| Config-file settings | – | ✓ | – | – |
| Generated dispatch | ✓ `run`, `run_async` | ✓ | – | – |
| Update a parsed value from another line | – | ✓ | – | ✓ |

</details>

[`docs/COMPARISON.md`](https://github.com/lu-zero/winnow-args/blob/HEAD/docs/COMPARISON.md)
has the same tables on a page of their own. Man and markdown pages come from
[`winnow-args-man`](https://crates.io/crates/winnow-args-man) and
[`winnow-args-markdown`](https://crates.io/crates/winnow-args-markdown).

## Cargo features

- `derive` (default): the derives.
- `help-text` (default): the prose of derived help. Without it, help still
  lists commands, flags, values and defaults, and the binary is smaller.
- `terminal-size`: wrap help to the terminal's width when `COLUMNS` is unset.
- `unicode`: measure help in terminal columns, so a wide character (CJK,
  emoji) takes two and a combining mark none. Without it, one a character.

## License

MIT or Apache-2.0, at your option: [`LICENSE-MIT`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-MIT),
[`LICENSE-APACHE`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-APACHE).
