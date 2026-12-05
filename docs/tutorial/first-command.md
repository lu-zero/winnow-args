# A first command

[`examples/example.rs`](../../examples/example.rs) is two flags. The derive
turns a struct into that command: a field is a flag, and the field's doc
comment is its help.

```rust
/// The derive version of the same CLI.
#[derive(Args, Debug, PartialEq)]
struct Derived {
    /// Say what is going on while it goes on, one line for each step taken
    #[arg(short, long)]
    verbose: bool,
    /// Where to work: a directory that exists and that this program may write to
    #[arg(short, long)]
    path: Option<PathBuf>,
}
```

`short` and `long` name `-v` and `--verbose`, and `-p` and `--path`. With no
`short`, `long` or `plus`, a field is `--field-name`. A `bool` is a switch.
An integer field with `count` stores how many times its flag was given, as
`-vvv`; [Help and pages](help-and-pages.md) has one. The attributes are on the
[`Args`](https://docs.rs/winnow-args/latest/winnow_args/derive.Args.html)
page.

The same file writes this parser twice more, above the struct, once with
`alt` and once with `dispatch!`.

`main` runs all three. The derive call is `parse_words`:

```rust
    match Derived::parse_words(&words) {
        Ok(parsed) => println!("derive:     {parsed:?}"),
        // Help (`-h`) included, wrapped to `COLUMNS` or, with the
        // `terminal-size` feature, to the terminal.
        Err(e) => std::process::exit(report(&e, "example")),
    }
```

On the [`Args`](https://docs.rs/winnow-args/latest/winnow_args/trait.Args.html)
trait, `parse` reads the process arguments and, on help, version or a
failure, prints and exits. `parse_from` takes the arguments after the program
name and returns a `Result`. `parse_words` parses words that are already
borrowed. This program uses that, and passes a failure to `report`.

```text
cargo run -q --example example -- -v --path=/tmp
```

```text
combinator: Example { verbose: true, path: Some("/tmp") }
dispatch:   Example { verbose: true, path: Some("/tmp") }
derive:     Derived { verbose: true, path: Some("/tmp") }
```

`-h` asks for help. The other two parsers have no help flag, so each reports
an unknown flag, and the derive prints the page:

```text
cargo run -q --example example -- -h
```

```text
combinator: error: unknown flag `-h`
dispatch:   error: unknown flag `-h`
The derive version of the same CLI.

Usage: example [OPTIONS]

Options:
  -v, --verbose      Say what is going on while it goes on, one line for each
                     step taken
  -p, --path <PATH>  Where to work: a directory that exists and that this
                     program may write to
  -h, --help         Print help (see more with '--help')
```

Next: [Values and defaults](values.md).
