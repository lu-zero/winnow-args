# Help and pages

[`examples/help.rs`](../../examples/help.rs) is a small tool whose help
covers a default subcommand, headings, notes, warnings and examples. The doc
comments use the marks help paints: `` `code` ``, `*emphasis*` and
`**strong**`. [`examples/just-docs/`](../../examples/just-docs/) is the same
kind of command turned into a man page and a markdown page.

```rust
/// Dev tools, env vars, and tasks in one CLI
///
/// Prepares the development environment before each command runs: installs
/// the tools a project asks for and puts them on PATH.
#[derive(Args, Debug)]
#[arg(
    name = "tool",
    version = "0.1.0",
    default_subcommand = "use",
    heading("Performance", help = "How *much* is done at once."),
    example("tool use -g node@20", header = "Install a tool for **every** project"),
    example(
        "tool use \"node@`cat .nvmrc`\"",
        header = "Install the version in `.nvmrc`",
        help = "The shell runs what is between the backticks: *not* a mark here."
    ),
    example = "tool ls --json"
)]
struct Cli {
    /// Show extra output (repeat for more)
    #[arg(short, long, count, global)]
    verbose: u8,
    // …
    /// Number of jobs to run in parallel
    ///
    /// Defaults to four; more jobs install *faster* but print **interleaved**
    /// output.
    #[arg(short, long, default = "4", help_heading = "Performance")]
    jobs: Option<u32>,
    // …
    /// Install without checking signatures
    #[arg(
        long,
        help_heading = "Performance",
        note = "A mirror that signs its packages needs no such flag.",
        warning = "Only for a mirror you trust.",
        note = "Packages it installs are not checked later either."
    )]
    unverified: bool,
    // …
}
```

The struct's first paragraph is the `-h` description. The whole comment is
the `--help` description. A field's first paragraph is the one-line help;
the rest is the long help. `count` on `verbose` is the `...` after
`--verbose`. With color off, the marks stay in the text. Where a span is
painted, the stars are dropped and the backticks stay. That rule is on the
[`Args`](https://docs.rs/winnow-args/latest/winnow_args/derive.Args.html)
page.

`-h` is one line an item. The heading's sentence, the second paragraph of
`jobs`, the notes and the warning are left off it. The `.nvmrc` example's
extra sentence is left off too.

```text
cargo run -q --example help -- -h
```

```text
Dev tools, env vars, and tasks in one CLI

Usage: tool [OPTIONS] [COMMAND]

Commands:
  use, u      Install a tool and add it to the project (default)
  ls, list    List installed tools
  remove, rm  Remove a tool

Options:
  -v, --verbose...                Show extra output (repeat for more)
  -C, --cd <DIR>                  Change to this directory before running the
                                  command [env: TOOL_CD]
      --color <COLOR>             When to use color [default: auto] [possible
                                  values: auto, always, never]
      --progress / --no-progress  Colorize progress bars [default: true]
  -h, --help                      Print help (see more with '--help')
  -V, --version                   Print version

Performance:
  -j, --jobs <JOBS>  Number of jobs to run in parallel [default: 4]
      --unverified   Install without checking signatures

Examples:
  Install a tool for **every** project:
    $ tool use -g node@20

  Install the version in `.nvmrc`:
    $ tool use "node@`cat .nvmrc`"

  $ tool ls --json
```

`--help` prints those texts.

```text
cargo run -q --example help -- --help
```

```text
Dev tools, env vars, and tasks in one CLI

Prepares the development environment before each command runs: installs the
tools a project asks for and puts them on PATH.

Usage: tool [OPTIONS] [COMMAND]

Commands:
  use, u      Install a tool and add it to the project (default)
  ls, list    List installed tools
  remove, rm  Remove a tool

Options:
  -v, --verbose...
          Show extra output (repeat for more)

  -C, --cd <DIR>
          Change to this directory before running the command
          [env: TOOL_CD]

      --color <COLOR>
          When to use color
          [default: auto]
          [possible values: auto, always, never]

      --progress / --no-progress
          Colorize progress bars
          [default: true]

  -h, --help
          Print help (see a summary with '-h')

  -V, --version
          Print version

Performance:
  How *much* is done at once.

  -j, --jobs <JOBS>
          Number of jobs to run in parallel

          Defaults to four; more jobs install *faster* but print **interleaved**
          output.
          [default: 4]

      --unverified
          Install without checking signatures
          Note: A mirror that signs its packages needs no such flag.
          Warning: Only for a mirror you trust.
          Note: Packages it installs are not checked later either.

Examples:
  Install a tool for **every** project:
    $ tool use -g node@20

  Install the version in `.nvmrc`:
    The shell runs what is between the backticks: *not* a mark here.
    $ tool use "node@`cat .nvmrc`"

  $ tool ls --json
```

## Pages

When `WINNOW_ARGS_SPEC` is the absolute path of a directory, each derive
writes one TOML file for its type. `winnow-args-spec` reads that directory.
`winnow-args-man` and `winnow-args-markdown` each render a page per command.
`cargo check` is enough: the files are written while the derive expands.

[`examples/just-docs/justfile`](../../examples/just-docs/justfile) is the
recipe. It calls `xtask-docs`, which sets the variable to a new directory,
checks the package and writes the pages:

```rust
    // Cargo compiles a crate again when WINNOW_ARGS_SPEC changes. A new
    // directory each run has every crate that derives write its fragments,
    // and none from a type that is gone.
    let spec = runs.join(
        SystemTime::now()
            .duration_since(UNIX_EPOCH)?
            .as_nanos()
            .to_string(),
    );

    // The derive writes the fragments while it expands. Nothing is linked.
    let mut check = cargo("check", &root, &target_dir);
    // …
    check.env("WINNOW_ARGS_SPEC", &spec);
```

From the workspace root:

```text
just -f examples/just-docs/justfile docs
```

```text
cargo run -q --manifest-path "/home/lu_zero/Sources/winnow-args-tutorial/examples/just-docs/../../Cargo.toml" -p xtask-docs -- gen docs --package just-docs 
    Checking just-docs v0.0.0 (/home/lu_zero/Sources/winnow-args-tutorial/examples/just-docs)
    Finished `dev` profile [unoptimized + debuginfo] target(s) in 0.03s
1 markdown, 1 man, in /home/lu_zero/Sources/winnow-args-tutorial/target/docs/just-docs
```

The markdown page is `target/docs/just-docs/md/hello.md`. The man page is
`target/docs/just-docs/man/hello.1`. The markdown, as that run left it:

````markdown
# hello

Greet someone.

## Usage

```
hello [OPTIONS] [NAME]
```

## Arguments

* `[NAME]` — Who to greet.

## Options

* `-s, --shout` — Greet loudly.
* `-h, --help` — Print help (see a summary with '-h')
````
