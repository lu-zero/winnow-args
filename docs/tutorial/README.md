# Tutorial

These chapters are for someone putting a command line on a program, starting
with `#[derive(Args)]`. Each one follows a program in
[`examples/`](../../examples/) and can be run as written.

From the workspace root:

```text
cargo run --example NAME -- ARGS
```

`NAME` is the example's file name without `.rs`. The words after `--` are the
program's own arguments. The chapters run `cargo run -q`, with `NO_COLOR=1`
and `COLUMNS=80`.

Each attribute is listed on the derive's page:
[`Args`](https://docs.rs/winnow-args/latest/winnow_args/derive.Args.html),
[`Subcommand`](https://docs.rs/winnow-args/latest/winnow_args/derive.Subcommand.html),
[`ValueEnum`](https://docs.rs/winnow-args/latest/winnow_args/derive.ValueEnum.html),
[`ArgGroup`](https://docs.rs/winnow-args/latest/winnow_args/derive.ArgGroup.html)
and
[`Occurrence`](https://docs.rs/winnow-args/latest/winnow_args/derive.Occurrence.html).

## Chapters

* [A first command](first-command.md) derives flags from fields.
* [Values and defaults](values.md) fills in what the line left out.
* [Rules and errors](rules.md) refuses a line, and says why.
* [One of several flags](groups.md) keeps one choice from a set of flags.
* [Subcommands](subcommands.md) hands the rest of the line to one command.
* [Help and pages](help-and-pages.md) is the text a person reads, and the
  pages generated from the same command.
