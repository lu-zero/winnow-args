//! The derives of winnow-args: `Args`, `Subcommand`, `ArgGroup`, `Occurrence`
//! and `ValueEnum`, built on winnow-syn's native AST and emit APIs. There is
//! no syn-shaped shim in this crate.
//!
//! Each derive's page lists its attributes. `#[winnow_args(...)]` is
//! `#[arg(...)]` where another derive claims `arg`.
//!
//! `#[derive(Args)]` generates one loop:
//!
//! 1. read the next item: a flag, a word, or `--`;
//! 2. `match` its name against the struct's flags and store the value;
//! 3. give a plain word to the next positional, in order. A word that names a
//!    subcommand selects it, and that variant's `Args` parses the rest;
//! 4. apply the defaults, check the rules and build the struct.
//!
//! The names are patterns of a `match`, which rustc compiles. No list of
//! parsers is walked.
//!
//! # Documentation
//!
//! When `WINNOW_ARGS_SPEC` is the absolute path of a directory, each derive
//! writes `CRATE/FILE/Type.toml` there. `FILE` is the type's source file. The
//! file records what help knows. A flatten or a subcommand is the other type's
//! path, written as the source writes it. A binary or an example writes under
//! `CRATE-bin`.
//!
//! `winnow-args-spec` reads those files for `winnow-args-man` and
//! `winnow-args-markdown`. `cargo check` is enough. Cargo compiles the crate
//! again when the variable changes.
//!
//! The emitter is compiled in only for that build: `build.rs` sets
//! `cfg(doc_fragments)` when the variable is set, and every other build leaves
//! it out.
//!
//! Two types of one name are distinguished by the modules of the source file,
//! then by the `mod name { }` blocks around the type. The file is read for
//! those blocks. `add::Opts` is the `Opts` of a module `add`. A bare `Opts` is
//! what a `use` in the file brings in, or the `Opts` the file declares.
//!
//! Where the modules and `use` lines leave the type unnamed,
//! `#[arg(spec = "AddOpts")]` files the type under that name, and the field
//! or variant that holds it repeats it. Two types of one name in one file
//! need this. The build fails when the path does not lead to the type: an
//! alias, a module under another name, or a `spec` missing on one side.
//!
//! Set the variable for the documentation build alone. A test or a doctest
//! would write its types next to the program's. rust-analyzer's macro server
//! writes nothing.
//!
//! A value's choices are filed under its type's name. A field fails the build
//! when that type is an alias, or implements `FromArg` by hand, until it
//! states `spec = "Name"` or `choices(...)`. Choices the type does not accept
//! fail the build again.

mod arg_group;
mod args;
mod common;
mod grammar;
mod occurrence;
#[cfg(doc_fragments)]
mod spec;
mod subcommand;
mod value_enum;

use proc_macro::TokenStream;
use proc_macro2::TokenStream as TokenStream2;

/// The derive input.  Options are read by each derive's grammars; doc comments must be split.
fn parse(
    input: TokenStream,
) -> std::result::Result<winnow_syn::derive::DeriveInput, common::Error> {
    let tokens: TokenStream2 = input.into();
    winnow_syn::derive::derive_input_with_helpers(tokens, &["doc"]).map_err(common::parse_error)
}

/// Derive `Args` for a struct with named fields, or for a unit struct
/// (`struct Noop;`), which takes no words.
///
/// Attributes are `#[arg(...)]`, or `#[winnow_args(...)]` where another derive
/// claims `arg`. With no `short`, `long` or `plus`, a field is `--field-name`.
/// The doc comment is the help.
///
/// A `` `quoted` ``, `*emphasized*` or `**strong**` span in it is painted.
/// Backticks are kept, and stars are dropped where the span is painted. A line
/// indented four spaces or a tab stays as written; a glob in other prose goes
/// in backticks.
///
/// ```ignore
/// use winnow_args::Args;
///
/// /// Copy files.
/// #[derive(Args, Debug)]
/// #[arg(name = "cp", version)]
/// struct Cp {
///     /// Explain what is done; repeat for more.
///     #[arg(short, long, count)]
///     verbose: u8,
///     /// Overwrite without asking.
///     #[arg(short, long, negate)]
///     force: bool,
///     /// Attributes to keep.
///     #[arg(long, delimiter = ',')]
///     preserve: Vec<String>,
///     /// Jobs to run.
///     #[arg(short, long, env = "CP_JOBS", default = "1")]
///     jobs: usize,
///     #[arg(positional)]
///     source: String,
///     #[arg(positional)]
///     dest: Option<String>,
/// }
///
/// let cp = Cp::parse_from(["-vvf", "--preserve=mode,links", "a", "--no-force", "b"])?;
/// assert_eq!((cp.verbose, cp.force, cp.jobs), (2, false, 1));
/// assert_eq!(cp.preserve, ["mode", "links"]);
/// assert_eq!((cp.source.as_str(), cp.dest.as_deref()), ("a", Some("b")));
/// # Ok::<(), winnow_args::Error>(())
/// ```
///
/// The type says how many values a field takes. A repeated flag that takes one
/// value keeps the last. `values` and `delimiter` change a `Vec`.
///
/// | Type | Flag | Positional |
/// |---|---|---|
/// | `bool` | a switch | |
/// | an integer, with `count` | how many times the flag was given | |
/// | `T` | one value. Absent is an error without `env` or `default` | a required word |
/// | `Option<T>` | one value, or absent. With `require_equals`, a bare flag is `None` | an optional word |
/// | `Option<Option<T>>` | absent is `None`, a bare flag `Some(None)`, a value `Some(Some(v))` | |
/// | `Option<Vec<T>>` | as `Vec<T>`, but `None` where never given | as `Vec<T>`, but `None` for no word |
/// | `Vec<Vec<T>>` | one `Vec` for each time the flag is given, with its values | |
/// | `Vec<Option<T>>` | one item for each time the flag is given: `None` when bare | |
/// | `Vec<T>` | one value each time the flag is given | every word left |
/// | `Option<bool>`, `plus` equal to `short` | `-x` is `Some(true)`, `+x` is `Some(false)` | |
/// | `Vec<bool>`, `plus` equal to `short` | `true` for each `-x` and `false` for each `+x`, in order | |
/// | `Vec<(bool, T)>`, `plus` equal to `short` | `(true, v)` for each `-x v` and `(false, v)` for each `+x v`, in order | |
///
/// With `Vec<(bool, T)>`, every piece a `delimiter` splits carries the sign
/// of its occurrence.
///
/// A flag whose value may be left out (`Option<Option<T>>`, `Vec<Option<T>>`)
/// takes the next word unless it is flag-like, as clap does, even a
/// subcommand's name: `require_equals` keeps its value attached
/// (`--color=never`). A `Vec<Vec<T>>`'s defaults are one group, as is an
/// `env` value.
///
/// Wherever an option takes a string, and in a `#[doc = …]`, `env!("VAR")`
/// is the variable's value, such as one a build script sets with
/// `cargo:rustc-env`. The derive reads it itself: it is not rustc's `env!`,
/// though `env!("VAR", "message")` says the same when it is missing, and no
/// other macro is read.
///
/// Help and the pages say the same; they leave out, with a warning, a
/// `#[doc = …]` the derive cannot read, such as `include_str!`.
///
/// Text only help and the pages show may also be any `&'static str` a
/// constant can be, a `const fn` call included: `about`, `long_about`,
/// `before_help`, `after_help` and their `long` forms, `usage`, `version`,
/// `long_version`, a field's `help`, `long_help`, `warning`, `default_note`
/// and `deprecated`, and a variant's `help` and `deprecated`.
///
/// Help shows it; the pages, written without running the program, say what
/// they would without the option.
///
/// # Struct options
///
/// Name and help:
///
/// - `name = "…"`: the program name in the usage line, where an empty name
///   means `argv[0]`. A completion script needs the name set.
/// - `version`, or `version = "…"`: add `-V` and `--version`. With no string,
///   the text is the crate's `CARGO_PKG_VERSION`. `version = EXPR`, any
///   `&'static str` a constant can be, is what the program prints; the man
///   pages, which cannot read it, list `-V` without a VERSION section.
/// - `author`, or `author = "…"`: the authors, for the man pages' AUTHORS
///   section. With no string, the crate's `CARGO_PKG_AUTHORS`; a `:`
///   separates several. Help does not show it.
/// - `long_version = "…"`, or `long_version = EXPR`: what `--version` prints
///   after the program name; `-V` keeps `version`. It needs `version`.
/// - `about`: the description on `-h`. It defaults to the doc comment's first
///   paragraph.
/// - `long_about`: the description on `--help`. It defaults to the whole doc
///   comment, and `--help` shows `about` when this is empty.
/// - `after_help`: text after the lists, on `-h`.
/// - `after_long_help`: that text on `--help`. `--help` shows `after_help`
///   when this is empty.
/// - `before_help`, `before_long_help`: text before the description, as
///   `after_help` and `after_long_help` are after the lists.
/// - `usage = "…"`: the usage lines, as written, in place of the ones help
///   makes. The program name is written in them; the pages show them too.
/// - `disable_help_flag`, `disable_version_flag`, `disable_help_subcommand`:
///   leave that item out. `disable_help_short` keeps `--help` and leaves `-h` out.
/// - `brief_help`: `--help` prints the short page too, one line an item, as
///   `-h` does, and so does `help <command>` from the command above; the
///   long texts are for the pages. It is this struct's: a subcommand's
///   struct has its own.
/// - `arg_required_else_help`: an empty command line asks for help.
/// - `subcommand_negates_reqs`: naming a subcommand leaves this struct's
///   requirements unmet: `required`, `required_unless*`, `required_if*` and a
///   required group. What a given argument `requires` still holds.
///
///   A field that must have a value is then an `Option` marked `required`,
///   which a plain `T` cannot be: it is a compile error, unless it has a
///   default. A flattened struct's requirements still apply. It needs a
///   `subcommand` field.
/// - `args_conflicts_with_subcommands`: naming a subcommand after this
///   struct's own flags or positionals fails with `ErrorKind::Conflict`.
///   The default subcommand taken for an empty line or an unknown flag counts
///   as named; one taken for a word, or an external one, does not.
///
///   Global flags and those of a flattened struct do not count, and a default
///   is not an argument given. It needs a `subcommand` field.
/// - `subcommand_precedence_over_arg`: a word that names a subcommand ends a
///   flag that takes `values = n..` after its first value, and is the
///   subcommand even after a positional is filled, which would take it as a
///   value; `help` is still a value then. A fixed `values = n`, and a global
///   flag, take it as before. It needs a `subcommand` field.
/// - `dont_delimit_trailing_values`: a positional's `delimiter` splits no word
///   after `--`, and none of a `double_dash = "automatic"` positional's, whose
///   words all follow the point flags stop. A word before the `--` is split as
///   before. Unlike clap's, it is this struct's: a subcommand's struct says it
///   too. It needs a positional with a `delimiter`.
/// - `override_self = "last"`, `"first"` or `"error"`: what a flag of this
///   struct given twice does, unless the field says. The last one is kept by
///   default. It is this struct's: a subcommand's struct has its own.
/// - `example = "tool build --release"`: one line in an Examples section after
///   the lists, shown as written. Help paints its subcommands, flags,
///   `<NAME>` placeholders and `# comment`; a man page sets the program,
///   subcommands and flags in bold and placeholders in italic.
///
///   Repeat it for another line. `example("…", header = "…", help = "…")` sets
///   a heading above the line and the sentence `--help` shows for it. Either
///   key may be left out.
/// - `next_help_heading = "…"`: the heading for fields that set no
///   `help_heading`. On a flattened struct, that heading is a section of the
///   page that takes its flags.
/// - `heading("Title", help = "…")`: the paragraph `--help` shows under that
///   heading, before the entries. A flattened struct's paragraph is used for
///   a title unless the parent gives one.
/// - `surface = "…"` and `available_if("…", …)`: who the command is for and
///   the conditions it is available under. They are carried into the
///   documentation data; help and parsing do not use them.
/// - `flatten_help`: each subcommand's usage line, description and arguments
///   replace the subcommand list. It needs a `subcommand` field.
/// - `default_subcommand_help`: the default subcommand's page follows this
///   one. It needs `default_subcommand`. The list marks that subcommand
///   `(default)` whenever one is set.
///
/// For the pages `winnow-args-spec` builds. Parsing ignores them:
///
/// - `effect = "read"`, `"write"` or `"destructive"`: what the command does.
/// - `output("json", default, framing = "json", help = "…")`: one form of the
///   output. Repeat it for another. A flattened struct's forms are included.
/// - `exit_code(2, "invalid atom")`: what an exit status means. Repeat it.
///   A flattened struct's codes are included.
/// - `env("VAR", help = "…", long_help = "…", default_note = "…",
///   deprecated = "…", choices("a" = "…", "b"), hide, in_short_help,
///   hide_choices)`: one environment variable the command documents but no
///   flag reads — the program's own code reads it.
///
///   Nothing is read or defaulted by the parse, unlike a field's
///   `env = "VAR"`; the entry is listed in an Environment section of `--help`,
///   of the man and markdown pages, and in the spec data. `in_short_help`
///   lists it on `-h` too, which otherwise leaves the section out.
///
///   The parse never enforces `choices`; `winnow_args::env_var!(Cli, "VAR")`
///   reads the variable on demand, checking the name at compile time and the
///   value against `choices` and its type. Repeat it for another variable. A
///   flattened struct's variables are included; a subcommand's struct
///   documents its own, and none is inherited.
///
/// The command line:
///
/// - `unknown_flags = "value"`: a flag-like word that names no flag is a
///   positional value. `"error"` is the default.
/// - `long_only`: a long name may be written with one dash (`getopt_long_only`).
/// - `plus_options`: `+abc` is a bundle of `+` options, for fields with `plus`.
/// - `restart_token = "…"`: that word starts the positionals again. Flags
///   resume and keep their values.
/// - `default_subcommand = "…"`: the subcommand used when the first word names
///   none. It needs a `subcommand` field.
/// - `default_subcommand_on_empty`: a line that names no subcommand and gives
///   no positional and no `--` runs the default subcommand too, with no words
///   of its own: `tool` and `tool -v` both run it. Not beside
///   `arg_required_else_help`.
/// - `default_subcommand_flags`: with `default_subcommand`, a flag this struct
///   does not take selects it, and it reads that flag (`tool -p pkg` is
///   `tool run -p pkg`). The words and flags after that one are the
///   subcommand's, and a word that names another subcommand is one of those
///   words. A flag of this struct without `global` comes first (`tool -qp pkg`).
/// - `multicall`: run under the name of one of its subcommands, as busybox's
///   applets are linked, the program is that subcommand: `ls -l` is
///   `tool ls -l`, and its help and version name `ls`. Under any other name
///   it reads the line as usual. It needs a `subcommand` field. Only
///   `parse`, `try_parse` and `parse_from_argv` see the program's name.
/// - `unknown_env(prefix = "MOQ_", check = judge)`: a variable under the
///   prefix that no `env`, `env_fallback`, `deprecated_env` or `env(…)` of the
///   whole command tree reads is judged by `check`, a function or closure
///   `fn(&str, &OsStr) -> env::Verdict` given its name and value: ignore it,
///   warn, or fail the parse, in the default words or its own.
///
///   Without `check`, each fails the parse; all that do are one
///   `ErrorKind::UnknownEnv`. An `unknown_env` field holds those that pass,
///   and then, without `check`, none fails.
///
///   A flattened struct's runs too, beside the parsed struct's: a variable is
///   judged by the policy with the longest prefix it starts with, the parsed
///   struct's first of two alike. On a subcommand it is a compile error.
/// - `group("name", required, multiple, message = "…")`: a group. A field
///   joins it with `group = "name"`. `required` means at least one member is
///   present. Without `multiple`, a second member conflicts with the first.
///   `message` is said in place of either error, `{0}` and `{1}` the two
///   members given, or the group's name and its members when none was.
/// - `arg_group`: the field holds an enum deriving [`ArgGroup`](macro@ArgGroup),
///   and the enum's variants are the group's member flags, so the code matches
///   on a variant rather than on which of several fields is set.
///
///   The field is `Mode`, `Option<Mode>` or `Vec<Mode>`: a bare `Mode` must be
///   given (a missing group is `ErrorKind::MissingOneOf` naming its members),
///   `Option<Mode>` may be left alone, `Vec<Mode>` keeps every occurrence in
///   command-line order. Two different members given together conflict, unless
///   the field is a `Vec`.
///
///   The field names no flag of its own and takes no other `arg` option. A
///   struct with an `arg_group` field can be `flatten`ed; its members are
///   read as their own flags and inside short bundles (`-abc`).
/// - `validate = expression`: a function or closure such as
///   `fn check(cli: &Cli) -> Result<(), winnow_args::Error>`, called with the
///   struct once it is built and its rules hold. It returns
///   `Error::invalid` for a fault of several fields, or `Error::invalid_value`
///   for one value. A flattened struct's runs when that struct is built.
/// - `spec = "…"`: the name the pages file this type under, instead of its own.
///   A field or a variant that holds the type states the same name. See
///   [Documentation](crate#documentation).
///
/// # Field roles
///
/// A field is a flag unless it has one of these roles. `flatten`, `sequence`,
/// `unknown` and `skip` take no other option. `sequence` may add `unknown`.
/// `flatten` and `sequence` may add `spec`.
///
/// - `positional`: a plain word. The fields run required `T`, then `Option<T>`,
///   then one `Vec<T>` last. Another order is a compile error.
/// - `subcommand`: an enum that derives `Subcommand`, as `E` or `Option<E>`.
///   It takes no other option.
/// - `flatten`: another `Args` struct's flags, parsed in this loop, including
///   a struct it flattens. A shared spelling is a compile error. A `global`
///   flag there is global here. That struct is flags only: no positional,
///   subcommand, `sequence`, `unknown`, `keywords`, generic or
///   `unknown_flags = "value"`. This struct has no generic either.
/// - `sequence`: a `Vec` of an `Occurrence` enum. Its flags and words stay in
///   order, and its flags appear in this help. One per struct. A spelling
///   shared with this struct is a compile error.
/// - `sequence, unknown`: as `sequence`, and an unknown flag goes to the
///   enum's `unknown` variant.
/// - `unknown`: a `Vec<T>` of the flag-like words no flag takes, each word
///   whole. One per struct.
/// - `unknown_env`: a `Vec<(String, OsString)>`, or another collection of
///   those pairs, of the variables under the `unknown_env` prefixes of the
///   struct and those it flattens that nothing reads and their `check` lets
///   pass, sorted by name. One per struct, which needs `unknown_env(prefix =
///   "…")` on it or on a struct it flattens, and is not itself flattened.
/// - `skip`: holds `Default::default()`. The command line does not set it.
///
/// # Flag names
///
/// - `short`, or `short = 'x'`: `-x`. With no letter, the field name's first
///   character. `short_alias = 'x'`, `short_alias('x', 'y')` or a second
///   `short` is another letter beside it, and help lists them (clap's
///   `visible_short_alias`).
/// - `long`, or `long = "name"`: `--name`, matched in full. With no string,
///   `_` in the field name is written `-`. Help lists the first `long` only.
/// - `alias = "…"`, or `alias("…", …)`: further long names. Help leaves them out.
/// - `visible_alias = "…"`, or `visible_alias("…", …)`: further long names,
///   listed after the first `long` in help, suggestions and completion.
/// - `negate`, or `negate = "no-name"`: `--no-name` sets the `bool` false.
///   With no string, the name is `no-` plus the long name. A leading `--` on
///   the string is dropped.
/// - `two_dashes`: with `long_only`, this long name keeps both dashes (`--omagic`).
/// - `prefix`: an ASCII `short` takes the rest of its word (`-lfoo`). The flag
///   takes a value.
/// - `plus = 'c'`: also `+c`, on a struct with `plus_options`. On `Option<bool>`
///   whose `short` is the same letter, `-c` is `Some(true)` and `+c` is
///   `Some(false)`; on `Vec<bool>`, each pushes `true` or `false`; on
///   `Vec<(bool, T)>`, each pushes its sign and its value.
/// - `global`: accepted after a subcommand word, at any depth.
///
/// # Values
///
/// A value is any `T: FromArg`. The table says how many the type takes.
///
/// - `from_str`: parse with `FromStr` instead of `FromArg`, for a type from
///   another crate (`camino::Utf8PathBuf`, `url::Url`). The error text is that
///   parse error. The type brings no choices and no completion hint: set
///   `choices` or `hint`.
/// - `parse_with = f`: parse with `f`, a function or closure of the value's
///   text, `Fn(&str) -> Result<T, E>` (`E` an error type or a `String`), as
///   clap's `value_parser`. A value that is not UTF-8 is refused first. As
///   with `from_str`, the type brings no choices and no completion hint.
/// - `count`: an integer. Each time the flag is given adds one.
/// - `bool_value`: a `bool` flag also takes `--flag=true` and `--flag=false`,
///   attached; alone it is true. Help shows `--flag[=<BOOL>]`.
/// - `value_name = "…"`: the placeholder in help. With none, the field name
///   in capitals.
/// - `delimiter = ','`: split one value of a `Vec` on this ASCII character.
/// - `values = N`: each time a `Vec` flag is given, it takes `N` words,
///   whatever they look like.
/// - `value_names("X", "Y")`: a placeholder for each word, `--point <X> <Y>`,
///   in place of `value_name` repeated. It sets `values` to their count.
/// - `values = 1..`, or `values = 2..=3`: at least, and at most, that many
///   words each time. After the first, a word is taken while it does not look
///   like a flag. A positional after this flag needs a flag, or `--`, before it.
/// - `value_terminator = ";"`: the word that ends a `values` range. The word
///   is dropped.
/// - `choices("a", "b")`: the only values accepted (see `choices_strict`).
///   `choices("fast" = "…", "slow")` says what a value means: the long help
///   and the pages list each value with it, one a line, as for a `ValueEnum`
///   whose variants say.
///
///   Help asks the value's type, which answers this text unless its `FromArg`
///   says otherwise (see `FromArg::choice_help`); the pages show it as
///   written.
/// - `choices_strict = false`: the choices are suggestions. Help, the pages
///   and completion list them, and any other value is accepted: the value's
///   type decides what it takes, as for a `String`. Help and the pages call
///   them `suggested values`; completion also offers the type's hint.
///
///   A type with choices of its own is refused where the derive can see it,
///   which is not a type naming a generic parameter. With `from_str` or
///   `parse_with` the parser must accept the other values.
/// - `hide_choices`: help and the pages leave the choices out; they are
///   still the only values accepted, still completed, and still listed by
///   the error for a value that is none of them.
/// - `env = "VAR"`: used when the command line left the field unset. On
///   `Option<T>` the field is then `Some`. A bare `env` is the field's name
///   in capitals: `jobs` reads `JOBS`. A switch is true unless the
///   variable is empty, `0`, `false`, `no` or `off`. A `count` variable that
///   does not parse is left unset.
/// - `env_fallback("A", "B")` or `env_fallback = "A"`: more variables, read
///   in order when `env` is unset. Without `env`, the first is `env`. The
///   pages list them all; help shows `env`.
/// - `deprecated_env("OLD")`: old names of `env`, read last. A value from one
///   records a `winnow_args::warn::Warning` naming `env` as the one to use.
/// - `no_flag`, with `env`: no word sets the field, only its variable, read
///   and checked as `env` reads a flag's. Help and the pages list it in the
///   Environment section under the variable's name, on `-h` too, rather than
///   among the options; an error names it `$VAR`.
///
///   It takes no name, no `count`, no `global`, `negate`, `plus` or
///   `hide_env`, and nothing about how a word is read.
/// - `default = "…"`: parsed as the field's value when the command line, `env`
///   and `default_if` left it unset. On `Option<T>` the field is then `Some`.
///   A `Vec` takes it repeated, one value each, in order.
/// - `default_fn = path`: a function returning the field's value, or the whole
///   list for a `Vec`, called at the same point as `default`. For an
///   `Option<T>` it returns `T`, for an `Option<Option<T>>` `T` and for an
///   `Option<Vec<T>>` the `Vec<T>`. Setting both is a compile error.
///   `default_note = "…"` is the text help shows for it.
/// - `default_from(input, |input: &PathBuf| input.with_extension("out"))`: a
///   default made from the fields named, by the function or closure last,
///   called with a reference to each as declared. On a struct without
///   generics a closure needs no types: `|input| input.with_extension("out")`.
///
///   It is computed after `env`, `default_if` and the other defaults, a field
///   after those it is made from; one that is required and still unset leaves
///   it unset. Help shows "from `input`", or its `default_note`. It returns
///   what `default_fn` would.
/// - `default_if("--flag", "v")`: this default when `--flag` was given.
///   `default_if("--flag", "x", "v")` when that field's value equals `x`
///   (`PartialEq`). Tried after `env` and before `default`, in the order
///   written. The first string names a field, as under [Rules](#rules).
/// - `default_missing = "…"`: the value when the flag was given without one.
///   The value is then optional.
/// - `require_equals`: the value is attached (`--name=v`, `-nv`). With
///   `default_missing`, a bare flag leaves the next word alone. On `Option<T>`,
///   a bare flag is `None`.
/// - `keep_equals`: an attached short value keeps a leading `=` (`-L=dir`).
/// - `detached_only`: the short spelling's value is only the next word, never
///   the rest of its bundle: `-oe` is a bare `-o` (its `default_missing`),
///   then `-e`, as bash's `set` reads it.
/// - `allow_hyphen_values`: the next word is the value when it looks like a
///   flag, and when it is `--`.
/// - `allow_negative_numbers`: a negative number is a value, on a flag or a
///   positional.
/// - `numeric`: `+N` and `-N` are values, on a flag or a positional. On a
///   positional, a plain word is left for the next positional, and a `+` word
///   that is not a number is an invalid value. The sign is kept by
///   `value::Signed<T>`; declared digit shorts and `--` still win.
/// - `keywords`: the flag's type derives `Args`, and each value is a flag of
///   that type (`-z now`).
/// - `spec = "…"`: the name the pages find this field's type under, when that
///   is not the type's own name. The type has `spec`, or this field names it
///   through an alias. `flatten` and `sequence` take it too.
///
/// # Positionals
///
/// - `double_dash = "…"`: `"optional"` (default) takes a word on either side
///   of `--`. `"required"` takes every word after `--` and none before: at
///   most one, outside the order in [Field roles](#field-roles).
///   `"automatic"` stops flags once the field has a value. `"preserve"` takes
///   a `--` that reaches it as a value, and that `--` stops nothing.
/// - `stop_flags`: once it has a value, flags stop, for any `double_dash`.
///
/// # Rules
///
/// A string here names another field: `"--long"`, `"-s"`, a positional's
/// placeholder, or the field's name. `requires` also takes a group's name,
/// as `group("name")` spells it, when no field has it.
///
/// - `required`: after `env` and the defaults, the field holds a value. A
///   `Vec` without `required` may be empty.
/// - `required_unless("…", …)`: required unless one of them has a value.
/// - `required_unless_all("…", …)`: required unless all of them have a value.
/// - `required_if("--flag")`: required when `--flag` was given.
///   `required_if("--flag", "x")`: when its value equals `x` (`PartialEq`).
///   Judged on the command line and `env`, before the defaults. Repeat it for
///   another condition: any one makes the field required.
/// - `required_if_all("--flag")`, `required_if_all("--flag", "x")`: written
///   as `required_if`, repeated, and required only when all of them hold.
/// - `requires_if("x", "--other")`: when this field's value equals `x`,
///   `--other` must have one too.
/// - `conflicts("…")` and `requires("…")` may name a flag of a flattened
///   struct by `--long` or `-s`, at any depth. Only the parent declares the
///   relation; aliases resolve to the flag's canonical name. The other rules,
///   including `overrides` and the value-comparing ones, stay local.
/// - `conflicts(global("--flag"))` and `requires(global("--flag"))` name a
///   `global` flag of an ancestor subcommand (own or of a struct it flattens)
///   by `--long` or `-s`, checked after the parse: the ancestor's given
///   flags, `env` and defaults count.
///
///   A spelling naming no global anywhere is a runtime error; any other
///   selector that names nothing stays a compile error.
/// - `exclusive`: given on the command line or by `env`, no other field of
///   this struct may be given with it. Defaults do not count, and neither do
///   the flags of a flattened struct, of a `sequence` or of an `unknown` field.
/// - `conflicts("…", …)`: the parse fails when this field and any of those are
///   both supplied.
/// - `overrides("…", …)`: of this field and those, the last one supplied is kept.
/// - `override_self = "last"`, `"first"` or `"error"`: the field given twice
///   keeps its last value (the default), its first, or fails with
///   `ErrorKind::RepeatedFlag`, before its value is read. With `"first"` a
///   later value is still read and checked.
///
///   Only the command line counts: `env` and defaults are not an occurrence,
///   and `--x` and `--no-x` are one flag. A flattened struct has its own
///   struct-level setting, not the outer one. For a flag that holds one
///   value, or a switch; a count and a list collect.
/// - `requires("…", …)`: when this field is supplied, each of those has a value.
///   A group's name means one of its members does. A field of that name wins.
/// - `message = "…"` after the names of `conflicts` or `requires`: said in
///   place of the default error, `{0}` this field and `{1}` the other, each by
///   its long name, else its letter. For a group, `{1}` is its members. The
///   error's kind is unchanged: `MissingRequired` for a field, `MissingOneOf`
///   for a group, whose token is the group's name.
/// - `group = "name"`: this field is a member of that group.
///
/// # Help
///
/// - `help = "…"`: replaces the first paragraph of the doc comment, and the
///   whole text when `long_help` is absent. `help = EXPR`, any `&'static str`
///   a constant can be, as `help = LIMIT_HELP`, is what help shows instead,
///   short and long; the pages, written when the code is checked, keep the
///   doc comment.
/// - `long_help = "…"`: replaces the whole text.
/// - `verbatim_doc_comment`: the doc comment's lines are kept as written.
///   Otherwise the lines of a paragraph are joined, for help to wrap to the
///   terminal; an indented line is kept. A struct, a `Subcommand` enum and a
///   variant take it too.
/// - `help_heading = "…"`: list the field under this heading. Fields with none
///   are listed under "Options", or under the struct's `next_help_heading`.
/// - `surface = "…"` and `available_if("…", …)`: who the flag or positional
///   is for and when it is available. They are carried into the documentation
///   data; help and parsing do not use them.
/// - `note = "…"`, `warning = "…"`: the long `--help` shows them as `Note: …`
///   and `Warning: …` under the description. Either may be given again, and
///   they keep the order they are written in.
///   Clippy's `duplicated_attributes` only flags two with the same text.
/// - `deprecated`, or `deprecated = "use --new"`: giving it records a
///   `winnow_args::warn::Warning`, which `Args::parse` prints and
///   `Args::warnings` returns. Help marks it `[deprecated]`, and the long help
///   and the pages say why.
///
///   `deprecated_warn_at = "2.0"` keeps it quiet before the program's
///   `version` reaches that release; a program with no `version` warns.
///   `deprecated_remove_at = "3.0"` says when it goes. Either implies
///   `deprecated`.
/// - `hide_default_value`, `hide_env`: help and the pages leave out the
///   default, or the environment variable; both still apply.
/// - `display_order = n`: list the flag at place `n` among the fields, which
///   otherwise keep their declaration's place, counted from 0. It goes before
///   the field already there. Parsing is unchanged.
/// - `effect = "read"`, `"write"` or `"destructive"`: what giving the flag
///   does, for the pages.
/// - `hint = "file"`, `"dir"`, `"command"` or `"none"`: what a completing
///   shell offers for the value. With no hint, `FromArg::HINT` decides: a
///   file for `PathBuf`, `String` and `OsString`, and nothing for any other type.
/// - `complete = path`: `fn(&str) -> Vec<winnow_args::complete::Candidate>`,
///   called with the text typed so far. It is the value's only completion, so
///   the field has no `hint`. Each candidate is inserted as one word, a space
///   or a shell character included; a tab or a newline cannot be sent in one
///   answer line.
/// - `hide`: left out of help and of completion.
#[proc_macro_derive(Args, attributes(arg, winnow_args))]
pub fn derive_args(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| args::expand(&input));
    common::finish(out).into()
}

/// Derive `Subcommand` for an enum of subcommands. The enum also implements
/// `Args`, so it can be a whole command line.
///
/// A variant is a unit, holds one `Args` type (which may be `Box`ed), or has
/// named fields. A parent struct holds the enum in a `subcommand` field. The
/// doc comment is the help. Used as the whole command line, the enum has no
/// program name and no version. A completion script needs a struct with `name`.
///
/// ```ignore
/// use winnow_args::{Args, Subcommand};
///
/// #[derive(Args, Debug, PartialEq)]
/// struct Add {
///     #[arg(positional)]
///     paths: Vec<String>,
/// }
///
/// #[derive(Subcommand, Debug, PartialEq)]
/// enum Command {
///     /// Stage files.
///     Add(Add),
///     /// Show what changed.
///     #[arg(alias = "st")]
///     Status,
/// }
///
/// #[derive(Args, Debug)]
/// struct Git {
///     /// Say less.
///     #[arg(short, long, global)]
///     quiet: bool,
///     #[arg(subcommand)]
///     command: Command,
/// }
///
/// let git = Git::parse_from(["add", "-q", "a", "b"])?;
/// assert!(git.quiet);
/// assert_eq!(git.command, Command::Add(Add { paths: vec!["a".into(), "b".into()] }));
/// assert_eq!(Git::parse_from(["st"])?.command, Command::Status);
///
/// match git.command {
///     Command::Add(Add { paths }) => println!("staging {paths:?}"),
///     Command::Status => println!("on branch main"),
/// }
/// # Ok::<(), winnow_args::Error>(())
/// ```
///
/// # Enum
///
/// - `rename_all = "kebab-case"` (default), `"lowercase"`, `"UPPERCASE"`,
///   `"snake_case"` or `"verbatim"`. `DryRun` is then `dry-run`, `dryrun`,
///   `DRYRUN`, `dry_run` or `DryRun`. A variant's `name` replaces this.
/// - `spec = "…"`: the name the pages file this enum under, instead of its own.
/// - `run` or `run_async`, once. The enum implements `Run` or `RunAsync` by
///   calling that method on the held type. Every variant holds a type that
///   implements the trait, two may hold the same type, and all share one
///   `Output`. The enum implements it for every context those types take.
/// - `multicall`: run under the name of one of its variants, the program is
///   that subcommand, as a struct's `multicall` makes it.
///
/// # Variants
///
/// - `name = "…"`: the word that selects it, instead of `rename_all`.
/// - `alias = "…"`, or `alias("…", …)`: other words, shown in the list.
///   `alias_hidden` is not shown.
/// - `hide`: left out of help and of completion.
/// - `deprecated`, `deprecated = "…"`, `deprecated_warn_at = "…"`,
///   `deprecated_remove_at = "…"`: as on a field. Naming it, by any of its
///   words, records a warning, and so does a line that runs it as the
///   `default_subcommand` without naming it. The list marks it
///   `(deprecated)`, and its own page says why.
/// - `spec = "…"`: the name the pages find this variant's type under. A unit
///   holds nothing, and `spec` there is an error.
/// - `help = "…"`: the one line the list shows. It replaces the first
///   paragraph of the doc comment. A unit's `--help` shows the whole doc
///   comment when this is absent, and this line when it is set.
/// - `long_help = "…"`: on a variant with named fields, that command's
///   `long_about`. The command list still shows one line. On a unit, or a
///   variant that holds a type, `long_help` is unused.
/// - `surface = "…"` and `available_if("…", …)`: who the subcommand is for
///   and the conditions it is available under, carried into the pages' data.
///   On one that holds a type, its `surface` replaces the type's and its
///   conditions add to them.
/// - `external`, alone, on a variant holding a `Vec`, as `Other(Vec<String>)`:
///   an external subcommand. A word that names no variant and is not a
///   flag, where the parent has nothing else to take it, is its first
///   value, and every word after it the rest, as typed: `cargo foo --bar`
///   holds `foo` and `--bar`.
///
///   A word a `double_dash = "required"` positional refuses before `--` is
///   one too. An enum has one at most, and none with `run`. Help does not
///   list it. A parent with `default_subcommand` cannot hold such an enum.
///
/// A variant with named fields is a command. Its fields are declared as a
/// struct's are, and its doc comment and other options (`example`,
/// `flatten_help`, `group`, …) are that command's. Its `validate` function
/// takes the enum. An enum with `run` has no such variant. A generic enum
/// holds a struct that derives `Args`.
///
/// ```ignore
/// #[derive(Subcommand, Debug, PartialEq)]
/// enum Command {
///     /// Compile the package
///     Build {
///         #[arg(long)]
///         release: bool,
///     },
///     Clean,
/// }
///
/// let cli = Cli::parse_from(["build", "--release"])?;
/// assert_eq!(cli.command, Command::Build { release: true });
/// # Ok::<(), winnow_args::Error>(())
/// ```
#[proc_macro_derive(Subcommand, attributes(arg, winnow_args))]
pub fn derive_subcommand(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| subcommand::expand(&input));
    common::finish(out).into()
}

/// Exclusive or ordered flags as enum variants: one group's members, so the
/// code that reads them matches on a type rather than on which of several
/// fields is set.
///
/// Each unit variant is one switch, named by its own name in kebab-case
/// unless it says `long`; `#[arg(short = 'p', long = "plain")]` spells it,
/// `alias` and `visible_alias` add names, and its doc comment or `help` is
/// its help.
///
/// A tuple variant holding one value, `Output(PathBuf)`, is a flag that takes
/// that value, parsed with the payload's `FromArg`.
///
/// A field holds one and says `#[arg(arg_group)]`, as `Mode`, `Option<Mode>`
/// or `Vec<Mode>`: a bare `Mode` must be given, `Option<Mode>` may be left
/// alone, and `Vec<Mode>` keeps every occurrence in command-line order.
///
/// Two different members given together conflict, unless the field is a
/// `Vec`. The enum's `#[arg(name = "…")]` names the group in errors; the
/// default is the enum's name in kebab-case.
#[proc_macro_derive(ArgGroup, attributes(arg, winnow_args))]
pub fn derive_arg_group(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| arg_group::expand(&input));
    common::finish(out).into()
}

/// Derive `Occurrence` for an enum of flags and positionals. An
/// `#[arg(sequence)]` field of an `Args` struct keeps them in command-line order.
///
/// A variant is a unit (a switch) or holds one value, or the sign of `-x`
/// and `+x` (see `plus`) and a value. `Spanned<T>` records the offset and
/// whether the value was attached.
///
/// With no `short`, `long` or `alias`, the name is kebab case (`AsNeeded` is
/// `--as-needed`). The doc comment is the help. A spelling used twice, here
/// or on the parent, is a compile error.
///
/// ```ignore
/// use winnow_args::{Args, Occurrence};
///
/// #[derive(Occurrence, Debug, PartialEq)]
/// enum Item {
///     /// Link what follows only if needed.
///     #[arg(long)]
///     AsNeeded,
///     /// Search for a library.
///     #[arg(short = 'l', prefix)]
///     Library(String),
///     #[arg(positional, value_name = "FILE")]
///     Input(String),
/// }
///
/// #[derive(Args, Debug)]
/// struct Ld {
///     #[arg(short, long)]
///     output: Option<String>,
///     #[arg(sequence)]
///     items: Vec<Item>,
/// }
///
/// let ld = Ld::parse_from(["a.o", "--as-needed", "-lm", "-o", "out", "b.o"])?;
/// assert_eq!(ld.output.as_deref(), Some("out"));
/// assert_eq!(
///     ld.items,
///     [
///         Item::Input("a.o".into()),
///         Item::AsNeeded,
///         Item::Library("m".into()),
///         Item::Input("b.o".into()),
///     ]
/// );
/// # Ok::<(), winnow_args::Error>(())
/// ```
///
/// # Enum
///
/// - `spec = "…"`: the name the pages file this enum under, instead of its own.
///
/// The default for every variant that holds a value:
///
/// - `allow_hyphen_values`: the next word is the value when it looks like a
///   flag, and when it is `--`.
/// - `keep_equals`: an attached short value keeps a leading `=`.
/// - `detached_only`: the short spelling's value is only the next word, never
///   the rest of its bundle.
///
/// # Names
///
/// - `short = 'x'`: `-x`. One letter.
/// - `plus = 'x'`: `+x`, on a parent with `plus_options`, in command-line
///   order with the rest of the sequence. With `short` the same letter, the
///   variant holds the sign, `true` for `-x` and `false` for `+x`: `V(bool)`,
///   or with a value `V(bool, T)` or `V((bool, T))`. Help shows `-x, +x`.
/// - `long`, or `long = "name"`: `--name`, matched in full. With no string,
///   the variant's name in kebab case. A second `long` is another name, and
///   help lists the first.
/// - `alias = "…"`, or `alias("…", …)`: more long names. Help lists an alias
///   only when it is the first long name.
/// - `visible_alias = "…"`, or `visible_alias("…", …)`: further long names,
///   listed after the first `long` in help, suggestions and completion.
/// - `two_dashes`: with the parent's `long_only`, this name keeps both dashes.
/// - `prefix`: an ASCII `short` takes the rest of its word (`-lfoo`). The
///   variant holds a value.
///
/// # Values
///
/// - `value_name = "…"`: the placeholder in help. With none, a flag's is
///   `VALUE` and a positional's is the variant's name in capitals.
/// - `require_equals`: the value is attached (`--name=v`, `-nv`). On
///   `Option<T>`, a bare flag is `None`.
/// - `default_missing = "…"`: the value when the flag was given without one.
/// - `allow_negative_numbers`: a negative number is a value.
/// - `numeric`: `+N` and `-N` are values, keeping the sign.
/// - `spec = "…"`: the name the pages find this value's type under, when that
///   is not the type's own name.
///
/// A variant may also set `allow_hyphen_values` or `keep_equals`.
///
/// # Roles
///
/// At most one `positional`, one `unknown` and one `bundle`. Each holds its value.
///
/// - `positional`: each plain word is this variant. The parent then has no
///   positional of its own.
/// - `unknown`: a flag that no variant names, kept whole. The parent's field
///   is `sequence, unknown`.
/// - `bundle`: a word of several short flags (`-sS`), the whole word, ahead of
///   its letters.
/// - `skip`: the program builds it. It is never parsed and is left out of help.
#[proc_macro_derive(Occurrence, attributes(arg, winnow_args))]
pub fn derive_occurrence(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| occurrence::expand(&input));
    common::finish(out).into()
}

/// Derive `ValueEnum` for an enum of unit variants. The value's bytes select a
/// variant. Help lists each visible variant's name as a possible value.
///
/// A variant holds no data.
///
/// ```ignore
/// use winnow_args::{Args, ErrorKind, ValueEnum};
///
/// #[derive(ValueEnum, Debug, PartialEq)]
/// enum Color {
///     Always,
///     #[arg(alias = "no")]
///     Never,
///     #[arg(name = "auto")]
///     WhenTerminal,
/// }
///
/// #[derive(Args, Debug)]
/// struct Cli {
///     #[arg(long)]
///     color: Option<Color>,
/// }
///
/// assert_eq!(Cli::parse_from(["--color=auto"])?.color, Some(Color::WhenTerminal));
/// assert_eq!(Cli::parse_from(["--color", "no"])?.color, Some(Color::Never));
/// let error = Cli::parse_from(["--color=red"]).unwrap_err();
/// assert_eq!(error.kind(), ErrorKind::InvalidChoice);
/// # Ok::<(), winnow_args::Error>(())
/// ```
///
/// - `rename_all = "kebab-case"` (default), `"lowercase"`, `"UPPERCASE"`,
///   `"snake_case"` or `"verbatim"`. `DryRun` is then `dry-run`, `dryrun`,
///   `DRYRUN`, `dry_run` or `DryRun`. A variant's `name` replaces this.
/// - `spec = "…"`: the name the pages file the choices under, instead of the
///   enum's own.
/// - `ignore_case`: a value matches whatever its ASCII case (`ALWAYS` for
///   `always`). The exact spelling is tried first. Spellings of two
///   variants that differ only in case are an error.
/// - `name = "…"`: the value that selects this variant.
/// - `alias = "…"`, `alias("…", …)` or `alias_hidden`: other values that
///   select it. Help and errors list the primary name only.
/// - `hide`: the value is accepted. Help and errors omit its name.
/// - `help = "…"`: what the value means, in place of the doc comment's first
///   paragraph. The long help and the pages list each value with it, one a
///   line, when one of them says something. `long_help = "…"` is unused.
///
/// It implements the `FromArg` and `ValueEnum` traits: `Color::WhenTerminal.name()`
/// is `"auto"`, and `Color::variants()` lists every variant.
#[proc_macro_derive(ValueEnum, attributes(arg, winnow_args))]
pub fn derive_value_enum(input: TokenStream) -> TokenStream {
    let out = parse(input).and_then(|input| value_enum::expand(&input));
    common::finish(out).into()
}
