# Changelog

What changed in each release of `winnow-args`, `winnow-args-derive`,
`winnow-args-spec`, `winnow-args-man` and `winnow-args-markdown`, which are
released together. Versions follow [semver](https://semver.org).

## 0.6.10 (2026-12-22)

- **Added**: a `std` feature, on by default. Without it `winnow-args` is
  `no_std` on `alloc`: the lexer, parser and combinators, help and the errors
  they render, the completion scripts, `FromArg` for text, numbers,
  `Parsed`, `Signed` and `KeyValue`, the warning types and the color themes
  still build. What needs an operating system is left out: the `env` and
  `response` modules (so `with_env` and `@file` expansion), `PathBuf`,
  `OsString` and the network address values, `Depth::detect` and the
  terminal-aware styles, the process entry points (`Args::parse`,
  `try_parse`, `parse_from`, `parse_from_argv`, `program`), `report`,
  the OS-string completion callback and `unknown_env`; warnings are not
  recorded. The workspace's `winnow` no longer asks for `std` itself, so the
  rest of the workspace forwards it where it needs it. `examples/no-std`
  derives a command in a `#![no_std]` crate, checked for
  `riscv32im-unknown-none-elf`, and `just check` builds the crate for that
  target with and without the derive.
- **Changed**: `winnow-args-derive` builds on
  [winnow-syn](https://crates.io/crates/winnow-syn) 0.3.0 instead of 0.2.1.
  The generated code, the runtime API and the documentation fragments are
  unchanged: the fragments the derive writes are byte-identical to 0.6.9's
  over the spec suite, and `just perf` shows no parse-cost change beyond
  counter noise, with an identical stripped binary. The proc-macro's
  stripped dylib is 3.0 % smaller (2 188 624 to 2 122 984 bytes).
- **Fixed**: a bare value option, one missing its `= value` such as
  `#[arg(long, default)]`, words its compile error as
  `` `default` takes a value: write `default = "…"` `` — the option
  named, and the assignment to write — in every derive, where 0.6.9
  worded it generically. This mends the one known difference 0.6.9
  listed. A bad value keeps its value-type error, and an option whose
  value is optional, like `env`, is still accepted bare.

## 0.6.9 (2026-12-18)

- **Changed**: the five derives are parsed with
  [winnow-syn](https://crates.io/crates/winnow-syn) 0.2.1 instead of syn 3.
  `winnow-args-derive` drops syn and gains winnow-syn and winnow; the
  generated code, the runtime API and the documentation fragments are
  unchanged, winnow-syn compiles faster than syn, and the proc-macro's
  stripped dylib is 22–43 % smaller. One known difference: a bare value
  option, one missing its `= value`, words its compile error differently
  than 0.6.8 did; every other accept, refusal and message is the same.
- **Fixed**: an environment variable or group member whose name contains
  ", " was reported as several names, under the wrong prefixes; the report
  now reads the refused names from their list instead of splitting the
  joined display.

## 0.6.8 (2026-12-05)

- **Added**: `#[arg(unknown_env(prefix = "MOQ_", check = judge))]` judges
  each variable under the prefix that no `env`, `env_fallback`,
  `deprecated_env` or `env(…)` of the command tree reads: `judge`, given its
  name and value, returns an `env::Verdict` to ignore it, warn or refuse it,
  in the default words or its own. Without `check` each is refused; those
  refused are one `ErrorKind::UnknownEnv`. `judge` takes the name as a
  `&str` (one that is not UTF-8 is refused), and `Verdict::warn("…")` and
  `Verdict::error("…")` say it in the program's words; a warning carries
  them in the new `warn::Warning::message`. A flattened struct's runs too,
  beside the parsed struct's: a variable is judged by the policy with the
  longest prefix it starts with. On a subcommand it is a compile error. The
  default `Args::parse_words` decides at compile time whether to judge, so a
  command without a policy runs no more instructions than before; an `Args`
  written by hand that writes its own `parse_words` calls
  `Args::judge_unknown_env`.
- **Added**: an `#[arg(unknown_env)]` field, a `Vec<(String, OsString)>` or
  another collection of those pairs, holds the variables under the prefixes,
  its struct's and those it flattens, that nothing reads and `check` lets
  pass; without `check` none is refused. A struct with one cannot be
  flattened.
- **Added**: `color::Depth::detect_with` detects the color depth from
  variables the caller looks up, for a program that keeps its own, as a
  shell does: there `NO_COLOR=1 cmd` and `unset NO_COLOR` change what a
  builtin sees, which `Depth::detect`, reading the process environment,
  does not.
- **Changed**: the derive parses with `syn` 3, as `clap_derive` and
  `usage-derive` do, so a build that also uses them compiles one `syn`
  fewer. The generated code is the same.
- **Changed**: `help::Command` gains `unknown_env`, a slice of
  `help::UnknownEnv`, its own then its flattened structs', and `help::Item`
  gains `env_names`. A value written by hand that ends in `..Command::EMPTY` or
  `..Item::EMPTY` builds as before; one that lists every field needs them.
- **Documentation**: a tutorial, walked from the examples, on the site with
  an API reference page linking the rustdoc.

## 0.6.7 (2026-12-03)

- **Fixed**: an extra word before `--` is reported as an unexpected argument
  when the `double_dash = "required"` positional is hidden, instead of by the
  hidden positional's name.
- **Fixed**: help run under a `multicall` subcommand's name (`ls --help`)
  paints an example line that starts with the program's name, `busybox ls -l`,
  as the pages do: `ls` as the subcommand and `-l` as its flag.
- **New**: completion on an empty word, when no positional takes the next word
  and there is no subcommand to name, offers the command's visible flags
  instead of nothing.
- **New**: `#[arg(env("NAME", …))]` on a struct documents an environment
  variable no flag reads: listed in an Environment section of `--help` (and of
  `-h` for the ones marked `in_short_help`), in the spec data, and in the man
  (`.SH ENVIRONMENT`) and markdown (`## Environment`) pages, a flattened
  struct's included. The parse reads none of them — no default applied,
  subcommands do not inherit them — where a field's `#[arg(env = "VAR")]`
  reads the variable.
- **New**: `env_var!(Cli, "NAME")` reads a variable `Cli` documents with
  `env("NAME", …)`: a name it does not document is a compile error, a value
  outside its `choices` or refused by the type an error naming `$NAME`, as
  for a flag's variable; a deprecated one records a warning.
- **New**: `#[arg(env = "VAR", no_flag)]`, a field set by its variable only:
  parsed and checked as a flag's variable is, listed in the Environment
  section of `-h`, `--help` and the pages rather than among the options.
- **Changed**: `help::Command` and the spec's `Command` gain `env_vars`,
  `help::Item` and the spec's `Item` gain `no_flag`. A value written by hand
  that ends in `..Command::EMPTY`, `..Item::EMPTY` or `..Default::default()`
  builds as before; one that lists every field needs the new ones.

## 0.6.6 (2026-11-29)

- **New**: `#[arg(numeric)]` on a flag or positional makes `+N` and `-N` values
  instead of flags, with the sign kept by `value::Signed<T>`; a plain word on a
  numeric positional declines to the next one, a malformed `+` word is an
  invalid value, and declared digit shorts and `--` still win. Combinators get
  `Named::allow_signed_numbers` and `token::signed_number`.

- **New**: an argument group held as one enum: `#[derive(ArgGroup)]` on the
  enum (each unit variant is one switch, a tuple variant holding one value
  takes it), and a field marked `#[arg(arg_group)]` holding it as `Mode`,
  `Option<Mode>` or `Vec<Mode>`. Two different members given together
  conflict unless the field is a `Vec`, which keeps every occurrence in
  command-line order; a bare `Mode` must be given. Relations name the group
  by its field, and help lists one row per member, as do the pages a
  documentation build makes, after the other options.
- **New**: `conflicts(global("--flag"))` and `requires(global("--flag"))` on
  a subcommand name a `global` flag of an ancestor (own or of a flattened
  struct) by `--long` or `-s`, checked after the parse against the ancestors'
  given flags, `env` and defaults. A spelling naming no global anywhere is a
  runtime error; any other selector that names nothing stays a compile error.
- **Fixed**: a flag with `override_self = "first"` that is given again after an
  `overrides` winner displaced it keeps the re-given value, instead of losing
  it: a required flag is no longer reported missing, and a flattened flag no
  longer ends up with no value. `override_self = "error"` still reports the
  re-given flag as a repeat.

## 0.6.5 (2026-11-24)

- **Fixed**: a closure written as `validate` on a subcommand variant with
  fields is called, instead of being read as a call of its own result.
- **Fixed**: `` `quoted` ``, `*emphasized*` and `**strong**` spans in
  `after_help`, `after_long_help`, `before_help` and `before_long_help` are
  painted in `--help`, as they are in the rest of the page.
- **Fixed**: prose is painted before it is wrapped, so a span crossing a line
  break still pairs. Whitespace at a painted word's end stays outside the
  paint, so wrapping can trim it as before.
- **Fixed**: a glob in ordinary prose (`--include=*.rs`, `src/**/*.rs`) keeps
  its stars: a span again opens only at a boundary and closes only before one.
- **Fixed**: `help <topic>` for a heading with no paragraph shows the command's
  page, as a word naming no heading does, instead of failing to render.
- **Changed**: the marks in a line indented four spaces or a tab stay as
  written in painted help, so a command example keeps its stars. A glob in
  other prose goes in backticks. Man and Markdown pages use the same marks
  grammar as `--help`, so the same prose string is marked the same way. A
  heading title's marks are painted in the man page too.
- **Changed**: `validate` now takes an expression, so a closure can be written
  inline; a function path still works. It was already an expression on a
  subcommand variant with fields.
- **Added**: `conflicts("…")` and `requires("…")` on a struct can name a flag
  of a `#[arg(flatten)]` struct by `--long` or `-s`, at any depth. Only the
  parent declares the relation; a flattened flag from the environment counts
  as supplied, and a default satisfies `requires`. A switch from the
  environment counts only when it is true, and a computed default satisfies
  `requires` too. The other rules stay local. A missing target is named in
  the error. Generated code qualifies the runtime crate, so a local
  `winnow_args` module cannot shadow it.
- **Added**: `surface = "…"` and `available_if("…", …)` on a subcommand
  variant, carried into that subcommand's `Command` in the documentation data.
  On a variant that holds a type, its `surface` replaces the type's and its
  conditions add to them, without repeating one the type already has.
  Repeated `available_if` on a struct, field or variant adds every condition.

## 0.6.4 (2026-11-18)

- **Added**: `surface = "…"` and `available_if("…", …)` on a struct or a field,
  carried into the documentation data (`winnow_args_spec::Command` and
  `Item`). They do not affect help or parsing, and subcommand variants do not
  carry them yet.
- **Added**: `help <topic>` shows just the paragraph under that heading,
  after following subcommand names. `help::resolve_topic` finds it, and
  `Error::topic` asks for it; a word that names no heading still shows the
  command's page.
- **Added**: `Error::render_with_line(program, words, style)` renders a failure
  with the command line and a caret under the byte it points at. `report_argv`
  and `report_with_argv` print that report. `Error::render` and `report` keep
  their text, so this is opt-in for programs that want the caret.
- **Added**: `response::split(text)` splits one string with the response-file
  rules, for a value read from the environment or a configuration file. It
  borrows the words with nothing to unquote and copies only the rest. An
  unclosed quote, a trailing `\` or bytes left invalid UTF-8 by unquoting is a
  `SplitError`, with the cause in its Display; `@x` stays an ordinary word.
- **Changed**: an unreadable `@file` is kept as a word instead of failing the
  expansion, both as an argument and nested in another response file, as GNU
  ld does. A file that cannot be tokenized, or a depth or count limit, is
  still an error, and `expand` no longer returns `ResponseErrorKind::Io` for a
  file it cannot read.
- **Changed**: a `complete` candidate with a space or a shell character is
  stated to be inserted as one word by each shell's script and covered by a
  test. A tab or a newline still cannot be sent in one answer line.

## 0.6.3 (2026-11-14)

- **Added**: `short_alias('P', 'd')`, several letters in one `short_alias`,
  as `alias("a", "b")` is for long names. A repeated `short_alias` is
  flagged by clippy's `duplicated_attributes` as a repeated `short` is.
- **Added**: `#[arg(dont_delimit_trailing_values)]` on a struct: a positional's
  `delimiter` splits no word after `--`, nor those of a
  `double_dash = "automatic"` positional. Unlike clap's, it is not inherited
  by subcommands.
- **Added**: `#[arg(note = "…")]` on a flag or positional, as usage's `note`.
  The long `--help` shows `Note: …` and `Warning: …` in the order they are
  written, and either may be given again; the spec catalog (`admonitions`),
  man and Markdown pages carry them. The short page leaves them out.
- **Added**: `choices_strict = false` on a field with `choices(…)`: the choices
  are suggestions, any other value is accepted. Help, completion and the
  pages list them as `suggested values`. A field whose type has choices of
  its own (a `ValueEnum`) fails the build; the enum form waits for 0.7.
- **Changed**: `help::Item` and `winnow_args_spec::Item` have the fields
  `admonitions` and `choices_open`. A value written by hand that ends in
  `..Item::EMPTY` or `..Default::default()` is unaffected; one written out in
  full needs them.
  `warning` stays and is shown after the admonitions, but the derive now
  puts a field's warnings in `admonitions` and leaves `warning` empty.

## 0.6.2 (2026-11-13)

- **Added**: a user palette from the environment, as `GCC_COLORS`:
  `Palette::with_env("PROG_COLORS")` and `Style::with_env` repaint the roles
  a variable names (`error=01;31:flag=38;5;71`, the roles the field names of
  `Palette`). `Palette::with_spec` takes the text, and `Paint::parse_sgr`
  one paint; an entry that is not understood is skipped.
- **Added**: `short_alias = 'x'`, another letter for a flag, shown as a
  second `short` is. A second `short` still works, but clippy's
  `duplicated_attributes` flags it in a derive's attributes.
- **Added**: `#[arg(ignore_case)]` on a `ValueEnum`: a value matches whatever
  its ASCII case, as clap's `ignore_case`. The exact spelling is tried first
  and an enum without it generates the same code as before; two spellings
  that differ only in case are a compile error.
- **Added**: `ValueEnum::help()`, what a variant means: its `help`, else
  the doc comment's first paragraph, beside `name()`. It is empty for a
  hand-written implementation, which needs no change, and in a build without
  `help-text`. A trait of your own with a `help(&self)` method on the same
  enum needs `Trait::help(&x)` where `x.help()` is now ambiguous.
- **Added**: `override_self = "last" | "first" | "error"`, on a field or on
  the struct: a flag given twice keeps its last value (as before), its
  first, or fails with the new `ErrorKind::RepeatedFlag`, last in the enum,
  and `Error::repeated` (the enum is `#[non_exhaustive]`, so a `match` has an
  arm for it already). It is usage's
  `args_override_self`, which is a boolean and has no `first`. A count and a
  list collect whatever it says, and say so at compile time if it is set.
- **Added**: three command settings after clap's and usage's, each on a struct
  with a `subcommand` field: `subcommand_negates_reqs` (naming a subcommand
  leaves the struct's requirements unmet), `args_conflicts_with_subcommands`
  (its own flags and positionals exclude one, `ErrorKind::Conflict`) and
  `subcommand_precedence_over_arg` (a subcommand's name ends a `values = n..`
  flag, and wins over a filled positional). The conflict also holds when the
  default subcommand is taken for an empty line or an unknown flag. The
  derive reads a `values = n..` flag through the new `Arg::read_more_unless`.

## 0.6.1 (2026-11-07)

- **Added**: the `ValueEnum` trait, which `#[derive(ValueEnum)]` implements:
  `name()` is the spelling a variant is given on the command line,
  `names()` that and its aliases, and `variants()` every variant, as clap's
  `to_possible_value` and `value_variants`.
- **Added**: wherever an option takes a string, and in a `#[doc = …]`,
  `env!("VAR")` is the variable's value: `version = env!("GIT_VERSION")`,
  from a build script. The derive reads the variable itself, so help and
  the pages say the same; it is not rustc's `env!`, and no other macro is
  read. A `#[doc = …]` it cannot read, `include_str!` or `concat!`, is
  still left out of help and the pages, now with a warning: a crate that
  denies warnings sees it as an error.
- **Added**: `version = EXPR` and `long_version = EXPR`, any `&'static str`
  a constant can be, as `help = EXPR` takes. The man pages list `-V`
  without a VERSION section, as they cannot read the constant.
- **Added**: `about`, `long_about`, `before_help`, `after_help` and their
  `long` forms, `usage`, a field's `help`, `long_help`, `warning`,
  `default_note` and `deprecated`, and a variant's `help` and `deprecated`
  take a constant too. Help shows it; the pages say what they would without
  the option.
- **Fixed**: a field's `help = env!("VAR")` is the variable's value in the
  pages too, not the doc comment.
- **Fixed**: `version = ""` lists `-V` in the pages, as help does.

## 0.6.0 (2026-10-31)

- **Added**: a `Vec<bool>` with `plus` equal to `short` records every
  spelling in order: `true` for each `-x`, `false` for each `+x`. For a
  command where the last one does not simply win: in bash's `declare`, `+x`
  wins in either order.
- **Added**: an `Option<Option<T>>` flag, whose value may be left out:
  absent is `None`, `--color` alone `Some(None)`, `--color never` or
  `--color=never` `Some(Some(…))`. With `require_equals`, only the attached
  value. Help shows `--color [<COLOR>]`.
- **Added**: `Option<Vec<T>>`, `None` where the flag (or positional) is
  never given; `Vec<Vec<T>>`, the values of each occurrence apart, for
  `values = a..=b` or `delimiter`; `Vec<Option<T>>`, each occurrence's
  value, `None` for a bare flag. A `Vec<Vec<T>>`'s defaults are one group.
  `Vec<u8>` stays one value, its bytes: `Option<Vec<u8>>` and
  `Vec<Vec<u8>>` mean what they did.
- **Added**: `parse_with = f` on a field: its value is `f(text)`, a
  function or closure returning `Result<T, E>`, as clap's `value_parser`.
  Flags, positionals, `env`, defaults and the values rules compare against
  all go through it.
- **Added**: `-o v` and `+o v` in command-line order, as bash's `set`
  applies them: a `Vec<(bool, T)>` with `plus` equal to `short` holds
  `(true, v)` for each `-o v` and `(false, v)` for each `+o v`, a
  `delimiter`'s pieces each with their occurrence's sign; an
  `Occurrence` variant takes `plus = 'o'`, so a `sequence` keeps `+x`
  spellings in order with the rest. With `short` the same letter, one
  variant holds the sign: `Errexit(bool)`, `Named(bool, String)`.
- **Added**: `detached_only` on a flag or an `Occurrence` variant (and
  `Named::detached_only`, `ValueOptions::detached_only`): its `-x` value is
  only the next word, never the rest of its bundle, so bash's `set -oe` is
  a bare `-o` (its `default_missing`), then `-e`.
- **Added**: `author`, or `author = "…"`, on a command: the man pages'
  AUTHORS section, one author a line. With no string, the crate's
  `CARGO_PKG_AUTHORS`.
- **Added**: `Palette::usage`, the `Usage:` heading's paint, which clap
  styles apart from the other headings. `None`, as in the built-in
  palettes, paints it as `header`, so a theme looks as it did.
- **Changed**: a `Vec<bool>` with `plus` equal to `short` takes no value.
  Before, it took one each time (`-x true`), as any `Vec<bool>`.
- **Changed**: `help::Item` has the field `stop_flags`, `color::Palette`
  `usage`, `token::ValueOptions` `detached_only`, and
  `winnow_args_spec::Command` `author`. A value written by hand that ends in
  `..Item::EMPTY`, `..Palette::DEFAULT`, `..ValueOptions::DEFAULT` or
  `..Default::default()` is unaffected; one written out in full needs them.
- **Changed**: the derives mark their impls `#[automatically_derived]`, as
  std's and clap's do, so tools such as `cargo public-api` list them as
  derived.
- **Changed**: man pages as clap's: the title as the command is written,
  not in capitals; a heading's section name in capitals, as the others;
  possible values as a bulleted list; a VERSION section when the command
  has a version. An empty `Manual::manual` (or `source`, `date`) after the
  last one given is left out, so `man` shows its default manual name.
- **Changed**: a usage line written by hand (`usage = "…"`) is painted as a
  made one: the program's words, flags, placeholders, and its brackets as
  frames. Without colour it is as written.
- **Fixed**: `report` printed a blank line after the help page.
- **Fixed**: completion stops offering flags where the parser stops reading
  them: after a positional with `stop_flags` or `double_dash =
  "automatic"`, as a shell's script name, or `-c`'s command string.
- **Fixed**: a negative number with a default subcommand. It goes to the
  default subcommand when that one's first positional has
  `allow_negative_numbers`, or its own default subcommand's, at any depth;
  to the root's own positional when only the root's opts in. It was an
  unknown flag in both cases. A word that spells a declared short (`-1`),
  the struct's own, a flattened struct's or an ancestor's global, is that
  flag, where a positional opts in too.
- **Fixed**: in the man and markdown pages, a `use` inside a function no
  longer names a field's type for its whole module; a type derived in that
  function still sees it.

## 0.5.0 (2026-10-24)

- **Added**: what a choice means. A `ValueEnum` variant's doc comment or
  `help = "…"`, and `choices("fast" = "…", "slow")` on a field: the long
  help and the pages list each value with it, one a line, as clap's long
  help does; the short help keeps `[possible values: …]`. The pages show
  the text as written, the field's before the type's. Help asks
  `FromArg::choice_help(index, default)`, `default` being the field's text,
  so a `FromArg` written by hand can answer from what only the running
  program has, as another crate's enum's docs, when it sets
  `DESCRIBES_CHOICES`. `winnow_args_spec::Item::listed_choices` gives them
  to a page.
- **Added**: `hide_choices` on a field: help and the pages leave its choices
  out, which are still the only values accepted, and still completed.
- **Added**: `help = EXPR` on a field, a `&'static str` constant: what help
  shows, short and long, as a text made per target; `long_help` beside it
  is an error. The pages keep the doc comment.
- **Added**: `brief_help` on a struct: `--help`, and `help <command>` from
  the command above, print the short page, as `-h` does, and its row says
  "Print help".
- **Changed**: `help::Item` has two more fields (`choice_help`,
  `hide_choices`), `help::Command` one (`brief_help`), and
  `winnow_args_spec::Item` two and `Command` one of the same names. A value
  written by hand that ends in `..Item::EMPTY`, `..Command::EMPTY` or
  `..Default::default()` is unaffected. `choice_help` is a function, `None`
  unless something describes the choices: mise's binary is 8 KB larger,
  with 2 more relocations, and parsing takes no more instructions.
- **Added**: `deprecated`, or `deprecated = "use --new"`, on a flag, a
  positional or a subcommand variant, with `deprecated_warn_at` and
  `deprecated_remove_at`. Giving it records a `warn::Warning`: `Args::parse`
  prints those due on standard error, and `Args::warnings` returns them
  after any other entry point. One whose `deprecated_warn_at` is a later
  release than the program's `version` is quiet. Help marks a flag or a
  positional `[deprecated]`, and its long help and the pages say why and
  until when; a command is `(deprecated)` in the list, and its own page
  says why. The `warn` module has `Warning`, `WarningKind` and
  `Deprecation`; `winnow_args_spec` has `Deprecated`, and
  `Command::sub_about` gives a command's line with `(default)` and
  `(deprecated)`.
- **Added**: `env_fallback("A", "B")` on a field: more variables, read in
  order after `env`; and `deprecated_env("OLD")`, read last, whose value
  records a warning naming `env`. The pages list every name.
- **Changed**: `help::Item` and `help::Sub` have the field `deprecated`, and
  `winnow_args_spec::Item` the fields `deprecated`, `env_fallback` and
  `deprecated_env`, and `Sub` `deprecated`. mise's binary is 8 KB larger
  for it, the pointer on each item; parsing takes no more instructions.
- **Changed**: `color::Depth`, and `winnow_args_spec`'s `Effect`, `Mark` and
  `Word` are `#[non_exhaustive]`, so a later release can add to them: a
  `match` on one needs a `_` arm. `token::Arg` and `Kind` stay exhaustive,
  as every derived parser matches on them.

## 0.4.0 (2026-10-24)

- **Added**: `#[arg(external)]` on a `Subcommand` variant holding a `Vec`:
  an external subcommand, as `cargo foo` runs `cargo-foo`. A word that names
  no other variant and is not a flag, where nothing else takes it, is its
  first value, and the words after it the rest, as typed.
  `Subcommand::EXTERNAL` says an enum has one. A struct with
  `default_subcommand` cannot hold such an enum. Completion offers nothing
  after its name, and the pages say a word that names no command is an
  external one.
- **Added**: `multicall` on a struct or a `Subcommand` enum: run under the
  name of one of its subcommands, as busybox's applets are linked, the
  program is that subcommand. Its help names it by the name it was run as,
  and an error's offset counts from the first word after that name. Under
  any other name the line is read as usual. `parse`, `try_parse` and
  `parse_from_argv` do this; `parse_words` has no program name. Completion
  follows the name typed, and `completion_script` completes each command's
  name and shown aliases too, asking the program itself, so a name not
  linked to it never runs. The pages say so.
- **Added**: `complete::scripts(&[program, names…], shell)`: one script for
  a program and the names it is linked as, each asking the program.
- **Added**: a `multicall` program's commands have pages of their own name,
  `ls.1` and `ls.md` in place of `busybox-ls.1`, whose synopsis gives
  `ls` and `busybox ls`; in a man page, a shown alias is a page that sources
  its command's with `.so`. Such a page's `path` starts at the command's
  name, and its `full_path` at the program's. `Page` has the methods
  `usage` and `sub_stem`. `applet_aliases(root, &pages)` lists the shown
  aliases and the command each stands for, and is an error when one is a
  page's name.
- **Added**: `bool_value` on a `bool` flag: it also takes `--flag=true` and
  `--flag=false`, attached, and alone is true. Help shows `--flag[=<BOOL>]`
  and its two values. `Arg::switch_value` reads one.
- **Added**: `value_names("X", "Y")` on a `Vec` flag: one placeholder a word,
  `--point <X> <Y>`, and as many words each time.
- **Added**: `long_version = "…"` on a struct: what `--version` prints,
  where `-V` keeps `version`. `Error::long_version` is its request.
- **Added**: `before_help` and `before_long_help` on a struct: text before
  the description, in help and the pages.
- **Added**: `usage = "…"` on a struct: the usage lines as written, in help
  and the pages, in place of the ones made from the fields.
- **Added**: a bare `env` on a field reads the variable of the field's name
  in capitals: `jobs` reads `JOBS`.
- **Added**: `default` repeated on a `Vec`, one value each, in order. Help
  shows them all.
- **Added**: `required_if_all(…)`, written as `required_if` and repeated:
  the field is required only when every one of them holds.
- **Added**: `visible_alias` on an `Args` flag or an `Occurrence` variant:
  another long name, listed in help, suggestions and completion. `alias` and
  a second `long` stay hidden.
- **Added**: `requires` names a group. When the field is supplied, one of the
  group's members has a value. `message` works as for a field: `{0}` is this
  field and `{1}` the members. The error is `Error::one_of_required_by`, of
  the kind `MissingOneOf`, with the group's name as its token. If a field has
  the group's name, the field is meant.
- **Added**: `conflicts` and `requires` take `message = "…"` after their
  names, and `group` takes it among its options: the program's own words in
  place of the default error, `{0}` and `{1}` the two names. The error's kind
  is unchanged.
- **Added**: the `unicode` feature measures help in terminal columns, so a
  wide character takes two and a combining mark none, as clap's does.
- **Added**: `verbatim_doc_comment` keeps a doc comment's lines as written,
  on a field, a struct, a `Subcommand` enum or a variant.
- **Changed**: smaller generated parsers: a non-ASCII short letter is decoded
  out of line, and the lexer has no inlined panic paths. The bench's mise
  binary is 5 % smaller, and no slower.
- **Changed**: every required flag and positional left without a value is
  reported at once, under "the following required arguments were not
  provided", each as `--help` lists it: its spellings, value, description
  and possible values. The error's kind and token are the first one's.
- **Changed**: `winnow_args_spec::Page` is `#[non_exhaustive]`, and has the
  field `full_path`: it is no longer built by a struct literal.
- **Changed**: `help::Command` has six more fields (`before_help`,
  `before_long_help`, `usage`, `long_version`, `multicall`,
  `external_subcommands`) and
  `winnow_args_spec::Command` five (`before_help`, `before_long_help`,
  `usage`, `external_subcommands`, `multicall`). A value written by hand
  that ends in `..Command::EMPTY` or `..Command::default()` is unaffected.
- **Changed**: `help::Item` and `winnow_args_spec::Item` have two more
  fields, `visible_aliases` and `value_names`. A value written by hand that
  ends in `..Item::EMPTY` or `..Item::default()` is unaffected.
- **Fixed**: a doc comment's paragraph is wrapped to the terminal, not where
  its source lines break; an indented line is kept as written.

## 0.3.3 (2026-10-18)

- **Added**: `Args` derives for a unit struct (`struct Noop;`), which takes
  no words.
- **Fixed**: deriving `Args` on a struct with a field named with a leading
  `_`, such as `_args`, no longer raises a `non_snake_case` warning in the
  crate that derives it.

## 0.3.2 (2026-10-17)

- **Added**: `examples/gallery.rs` uses every item help renders.
- **Changed**: help paints an example's line word by word: the program, its
  subcommands, its flags, `<NAME>` placeholders and a `# comment`. The text
  is unchanged.
- **Changed**: a man page sets an example's line as a synopsis: the
  program, its subcommands and flags in bold, `<NAME>` in italic, the rest
  roman, where the whole line was bold. `winnow_args_spec::words` reads the
  line as help does.
- **Changed**: a `*emphasized*` or `**strong**` span loses its stars where
  it is rendered: in painted help, where it was painted with its stars kept;
  in a man page, now in italic or bold; and in Markdown, where it was
  escaped and is now Markdown's own. A `` `code` `` span keeps its
  backticks, in bold on a man page. Unpainted help is unchanged.
- **Changed**: with `default_subcommand_help`, the default subcommand's page
  follows a `Default command: name` line, without the sentence that
  explained it or the description its line in the list gives. `--help`
  keeps what the description says beyond that line.
- **Fixed**: a `Vec` flag with `values = 1..` is shown as `--tag <TAG>...`
  in help and the pages, not with a second `...`.
- **Fixed**: on a man or Markdown page, a sentence the page adds after a
  description (`Warning: …`, `The default.`) follows a period when the
  description ends in none, as help's descriptions often do.

## 0.3.1 (2026-10-17)

- **Added**: `validate = function` on a struct, called with the struct once
  it is built: the program's own check of what the rules do not say. A
  variant with fields takes it too, and its function is given the enum.
  `Error::invalid` is the error for a fault that is not one value's, of the
  new kind `ErrorKind::Invalid`.
- **Added**: `required_if("--flag")` and `required_if("--flag", "value")` on
  a field: required when that flag was given, or given that value; repeated,
  any one condition is enough. `required_unless_all(…)`: required unless all
  of those have a value.
- **Added**: `requires_if("x", "--other")` on a field: when its value is `x`,
  `--other` needs one. `exclusive`: no other field of the struct is given
  with it.
- **Added**: `default_from(field, …, function)` on a field: a default made
  from other fields' values by a function or a closure, after their own
  defaults. The field keeps its type, and help says what it is made from.
- **Added**: `default_subcommand_on_empty` on a struct: a line that names no
  subcommand and gives no positional and no `--`, its own flags aside, runs
  the default subcommand, as in usage.
- **Added**: `hide_default_value` and `hide_env` on a field leave its default
  or its environment variable out of help and the pages; `display_order = n`
  moves a flag in help.
- **Changed**: help paints the flag named in the help flag's own description
  (`see a summary with '-h'`) as a flag.

## 0.3.0 (2026-10-12)

- **Added**: a subcommand's help lists the global flags it inherits, under
  `Global options:`. A parse through `parse_words` and what is built on it
  knows them; a page rendered with `help::render` from one command alone
  does not.
- **Added**: help marks the default subcommand `(default)`, and
  `default_subcommand_help` has its page follow the command's own.
  Completion offers what the default subcommand takes where it is not
  named: its first word, and its flags under `default_subcommand_flags`.
- **Added**: `example = "…"` and `example("…", header = "…", help = "…")` on
  a struct: an Examples section after the lists.
- **Added**: `next_help_heading = "…"` on a struct, the heading of its fields
  that name none, and `heading("Title", help = "…")`, a paragraph `--help`
  shows under a heading.
- **Added**: `flatten_help` on a struct with subcommands: each one's usage
  line, description and arguments stand where their list would.
- **Added**: `warning = "…"` on a field, shown by `--help`.
- **Added**: a `Subcommand` variant may have named fields. They are parsed as
  a struct's are, with the variant's doc comment and options as the
  command's: `Build { #[arg(long)] release: bool }`.
- **Added**: `effect`, `output(…)` and `exit_code(…)` on a struct, and
  `effect` on a field, for the man and markdown pages, which also show the
  examples, the paragraphs under headings, the warnings and the default
  subcommand.
- **Added**: `from_str` on a field: its value is parsed with the type's
  `FromStr`, for a type of another crate that is not `FromArg`, with no
  `Parsed<T>` in the field.
- **Fixed**: after a `double_dash = "automatic"` positional stopped flags, a
  `--` before the next automatic positional has a value is a separator and
  not that value: `tool name -- -x` leaves `-x`. Only the first is: a
  second `--` is a word.
- **Fixed**: a markdown page had trailing spaces on the blank line between
  two paragraphs of a description, and backticks in a flag's spelling ended
  its code span: a span or a fence is now longer than any run it holds.
- **Changed**: `help::Command` has six more fields (`default_subcommand`,
  `default_subcommand_flags`, `default_subcommand_help`, `flatten_help`,
  `examples`, `headings`) and `help::Item` one (`warning`). Both now have a
  public `EMPTY`: a value written by hand ends in `..Command::EMPTY` or
  `..Item::EMPTY`, and later fields do not break it. What a derive writes is
  unaffected.
- **Changed**: `winnow_args_spec::Command` and `Item` have more fields; both
  have a `Default`.

## 0.2.1 (2026-10-11)

- **Added**: `default_subcommand_flags` on a struct with a
  `default_subcommand`. A flag the struct does not take selects the default
  subcommand, which reads it as its own: `em -pu @world` is
  `em emerge -pu @world`. Every later word is then that subcommand's.
- **Added**: a flattened struct may have `global` flags. They are global
  from the struct that flattens it: its subcommands take them at any depth,
  as they take its own.
- **Added**: `#[arg(run)]` and `#[arg(run_async)]` on a `Subcommand` enum,
  with the traits `run::Run` and `run::RunAsync`. Each command implements the
  trait, and the enum implements it by calling the one it holds, with
  whatever context the commands take. A parse pays nothing for it.

## 0.2.0 (2026-10-11)

- **Added**: an unknown flag or subcommand, or a value that is not one of
  its choices, is reported with what was probably meant: `tip: a similar flag
  exists: --force`. `Error::similar` has it, `Error::tip` the line, and
  `Error::suggested` looks for it for a parse that does not go through
  `parse_words`. Only an error pays for it.
- **Added**: completion of a value that is no file. `hint = "dir"`,
  `"command"` or `"none"` on a field says what the shell is asked for, and
  `complete = function` has the program answer, given what is typed. With no
  hint, the type says (`FromArg::HINT`): a `PathBuf`, a `String` or an
  `OsString` is a file. A value attached to its flag, `--dir=sr`, is
  completed too.
- **Changed**: a number, or a type that is not a path or a word, is no
  longer completed as a file. 0.1 offered files for every value with no
  choices; a type of the program that holds a path now needs
  `hint = "file"`, and a `String` that is no file can say `hint = "none"`.
- **Changed**: `help::Item` has two more fields, `hint` and `complete`, and
  `complete::Completions` has `hint` and `before` where it had `files`.
- **Added**: `*emphasized*` and `**strong**` spans of a description are
  painted in help, italic and bold by default, as `` `quoted` `` ones are. The
  command's own description is painted too, and a span of a heading is
  painted as the heading and as what its marks say.
- **Changed**: `Palette` has two more fields, `emphasis` and `strong`. A
  palette written out in full names them; one that ends in
  `..Palette::DEFAULT` is unaffected.
- **Added**: man and markdown pages for a derived command. With
  `WINNOW_ARGS_SPEC` set to an absolute directory, each derive also writes a
  TOML description of its type; `winnow-args-spec` stitches them into a
  command, `winnow-args-man` and `winnow-args-markdown` render one page per
  command. The program is only checked, so pages can describe a target that
  is installed and cannot be run. Unset, nothing is written and the generated
  parser is unchanged.
- **Added**: `spec = "Name"` on a derived type, and on a field or a variant
  that holds one: the name the documentation files the type under, for two
  types of one name that their source files do not tell apart.
- **Added**: `winnow_args::complete::Shell` as a field's type has its choices
  in the pages.
- **Added**: a hidden `SPEC` constant on `Args`, `Subcommand`, `Occurrence`
  and `FromArg`, which the derives set: a documentation build uses it to
  refuse a field that names a type other than as it is filed, or a value
  whose choices it cannot find.
- **Changed**: the MSRV is 1.88, where a derive can tell which source file a
  type is in.
- **Changed**: the examples are in `examples/` at the top of the repository,
  with a guide and two documentation generators, an xtask and a justfile.

## 0.1.2 (2026-10-07)

- **Added**: an `Option` field with `require_equals` holds `None` for a bare
  flag — getopt's `optional_argument`, without the `"\0"` sentinel a
  `default_missing` needed. Help shows the value as optional, the combinators
  gain `argument_opt` and `argument_opt_as`, the token layer
  `Arg::read_value_opt_with`. A detached `Option` field still refuses a bare
  flag, as usage's corpus has it.
- **Documentation**: a graph of the performance table.

## 0.1.1 (2026-10-03)

- **Fixed**: the crate did not build for a 32-bit target, wasm32 included. A
  compile-time assertion required `Argv` to be exactly 32 bytes, which holds
  only where pointers are 64 bits; it now requires at most 32.

## 0.1.0 (2026-10-03)

The first release.

- **Parsing**: short and long flags, bundles, values attached or in the next
  word, positionals, `--`, subcommands with global flags, `flatten`. Words are
  borrowed, never copied or re-split, and need not be UTF-8.
- **The derives**: `Args`, `Subcommand`, `ValueEnum` and `Occurrence`. The
  parser is generated at compile time; conflicts, requirements and groups are
  declared on the fields, and their flag names are checked at compile time.
- **By hand**: the lexer (`token`) and the combinators (`combinator`) the
  derive is built on, as winnow parsers.
- **Values**: `FromArg`, with `Parsed<T>` for any `FromStr` type, C-syntax
  integers, `key=value`, environment variables and defaults.
- **Shell and linker conventions**: `+x` options, unknown flags kept as
  words, long options with one dash, `-z` keywords, flags kept in
  command-line order, `@file` response files.
- **Help and completion**: help from doc comments, wrapped and coloured;
  completion scripts for bash, zsh, fish, elvish and PowerShell.
- **Cargo features**: `derive` and `help-text` (both default), and
  `terminal-size`.

The MSRV is 1.85.
