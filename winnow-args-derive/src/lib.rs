//! The derives of winnow-args: `Args`, `Subcommand`, `ValueEnum` and `Occurrence`.
//!
//! Each page lists every attribute its derive accepts. `#[winnow_args(...)]`
//! is `#[arg(...)]` where another derive claims `arg`.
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

use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{ToTokens, format_ident, quote};
use syn::{
    Data, DeriveInput, Fields, GenericArgument, Ident, LitByteStr, LitChar, LitStr, PathArguments,
    Type, ext::IdentExt as _, parse_macro_input, spanned::Spanned as _,
};

mod spec;

/// Derive `Args` for a struct with named fields, or for a unit struct
/// (`struct Noop;`), which takes no words.
///
/// Attributes are `#[arg(...)]`, or `#[winnow_args(...)]` where another derive
/// claims `arg`. With no `short`, `long` or `plus`, a field is `--field-name`.
/// The doc comment is the help. A `` `quoted` ``, `*emphasized*` or
/// `**strong**` span in it is painted. Backticks are kept, and stars are
/// dropped where the span is painted. A line indented four spaces or a tab
/// stays as written; a glob in other prose goes in backticks.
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
///   required group. What a given argument `requires` still holds. A field
///   that must have a value is then an `Option` marked `required`, which a
///   plain `T` cannot be: it is a compile error, unless it has a default. A
///   flattened struct's requirements still apply. It needs a `subcommand`
///   field.
/// - `args_conflicts_with_subcommands`: naming a subcommand after this
///   struct's own flags or positionals fails with `ErrorKind::Conflict`.
///   The default subcommand taken for an empty line or an unknown flag counts
///   as named; one taken for a word, or an external one, does not. Global
///   flags and those of a flattened struct do not count, and a default is not
///   an argument given. It needs a `subcommand` field.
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
///   subcommands and flags in bold and placeholders in italic. Repeat it for
///   another line.
///   `example("…", header = "…", help = "…")` sets a heading above the line
///   and the sentence `--help` shows for it. Either key may be left out.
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
///   flag reads — the program's own code reads it. Nothing is read or
///   defaulted by the parse, unlike a field's `env = "VAR"`; the entry is
///   listed in an Environment section of `--help`, of the man and markdown
///   pages, and in the spec data. `in_short_help` lists it on `-h` too, which
///   otherwise leaves the section out. The parse never enforces `choices`;
///   `winnow_args::env_var!(Cli, "VAR")` reads the variable on demand,
///   checking the name at compile time and the value against `choices` and
///   its type. Repeat it for another variable. A flattened struct's
///   variables are included; a subcommand's struct documents its own, and
///   none is inherited.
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
///   warn, or fail the parse, in the default words or its own. Without
///   `check`, each fails the parse; all that do are one `ErrorKind::UnknownEnv`.
///   An `unknown_env` field holds those that pass, and then, without `check`,
///   none fails. A flattened struct's runs too, beside the parsed struct's: a
///   variable is judged by the policy with the longest prefix it starts with,
///   the parsed struct's first of two alike. On a subcommand it is a compile
///   error.
/// - `group("name", required, multiple, message = "…")`: a group. A field
///   joins it with `group = "name"`. `required` means at least one member is
///   present. Without `multiple`, a second member conflicts with the first.
///   `message` is said in place of either error, `{0}` and `{1}` the two
///   members given, or the group's name and its members when none was.
/// - `arg_group`: the field holds an enum deriving [`ArgGroup`](macro@ArgGroup),
///   and the enum's variants are the group's member flags, so the code matches
///   on a variant rather than on which of several fields is set. The field is
///   `Mode`, `Option<Mode>` or `Vec<Mode>`: a bare `Mode` must be given (a
///   missing group is `ErrorKind::MissingOneOf` naming its members),
///   `Option<Mode>` may be left alone, `Vec<Mode>` keeps every occurrence in
///   command-line order. Two different members given together conflict, unless
///   the field is a `Vec`. The field names no flag of its own and takes no
///   other `arg` option. A struct with an `arg_group` field can be
///   `flatten`ed; its members are read as their own flags and inside short
///   bundles (`-abc`).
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
/// - `choices("a", "b")`: the only values accepted (see `choices_strict`). `choices("fast" = "…",
///   "slow")` says what a value means: the long help and the pages list each
///   value with it, one a line, as for a `ValueEnum` whose variants say. Help
///   asks the value's type, which answers this text unless its `FromArg`
///   says otherwise (see `FromArg::choice_help`); the pages show it as
///   written.
/// - `choices_strict = false`: the choices are suggestions. Help, the pages
///   and completion list them, and any other value is accepted: the value's
///   type decides what it takes, as for a `String`. Help and the pages call
///   them `suggested values`; completion also offers the type's hint. A type
///   with choices of its own is refused where the derive can see it, which is
///   not a type naming a generic parameter. With `from_str` or `parse_with`
///   the parser must accept the other values.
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
///   among the options; an error names it `$VAR`. It takes no name, no
///   `count`, no `global`, `negate`, `plus` or `hide_env`, and nothing about
///   how a word is read.
/// - `default = "…"`: parsed as the field's value when the command line, `env`
///   and `default_if` left it unset. On `Option<T>` the field is then `Some`.
///   A `Vec` takes it repeated, one value each, in order.
/// - `default_fn = path`: a function returning the field's value, or the whole
///   list for a `Vec`, called at the same point as `default`. For an
///   `Option<T>` it returns `T`, for an `Option<Option<T>>` `T` and for an
///   `Option<Vec<T>>` the `Vec<T>`. Setting both is a compile error.
///   `default_note = "…"` is the text help shows for it.
/// - `default_from(input, |input: &PathBuf| input.with_extension("out"))`: a default
///   made from the fields named, by the function or closure last, called with
///   a reference to each as declared. On a struct without generics a closure
///   needs no types: `|input| input.with_extension("out")`. It is computed after `env`, `default_if`
///   and the other defaults, a field after those it is made from; one that is
///   required and still unset leaves it unset. Help shows "from `input`", or
///   its `default_note`. It returns what `default_fn` would.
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
///   flags, `env` and defaults count. A spelling naming no global anywhere
///   is a runtime error; any other selector that names nothing stays a
///   compile error.
/// - `exclusive`: given on the command line or by `env`, no other field of
///   this struct may be given with it. Defaults do not count, and neither do
///   the flags of a flattened struct, of a `sequence` or of an `unknown` field.
/// - `conflicts("…", …)`: the parse fails when this field and any of those are
///   both supplied.
/// - `overrides("…", …)`: of this field and those, the last one supplied is kept.
/// - `override_self = "last"`, `"first"` or `"error"`: the field given twice
///   keeps its last value (the default), its first, or fails with
///   `ErrorKind::RepeatedFlag`, before its value is read. With `"first"` a
///   later value is still read and checked. Only the command line counts:
///   `env` and defaults are not an occurrence, and `--x` and `--no-x` are
///   one flag. A flattened struct has its own struct-level setting, not the
///   outer one. For a flag that holds one value, or a switch; a count and a
///   list collect.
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
///   and the pages say why. `deprecated_warn_at = "2.0"` keeps it quiet
///   before the program's `version` reaches that release; a program with no
///   `version` warns. `deprecated_remove_at = "3.0"` says when it goes.
///   Either implies `deprecated`.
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
    let input = parse_macro_input!(input as DeriveInput);
    finish(expand(&input))
}

/// The expansion, or its error, and what tells Cargo to compile the crate
/// again when `WINNOW_ARGS_SPEC` changes.
fn finish(expanded: syn::Result<TokenStream2>) -> TokenStream {
    let expanded = expanded.unwrap_or_else(syn::Error::into_compile_error);
    let mut read = ENV_READ.take();
    read.sort();
    read.dedup();
    // A derive cannot warn on stable: a deprecated item, used where the doc
    // comment is, has rustc do it. A doc comment read twice is warned once.
    let mut left_out = DOC_LEFT_OUT.take();
    let mut seen = std::collections::HashSet::new();
    left_out.retain(|span| seen.insert(format!("{span:?}")));
    let left_out = left_out.into_iter().map(|span| {
        quote::quote_spanned! {span=>
            const _: () = {
                #[deprecated(note = "help and the pages leave this doc comment out: \
                    they read a string literal or `env!(\"VAR\")`")]
                const DOC_COMMENT_LEFT_OUT: () = ();
                DOC_COMMENT_LEFT_OUT
            };
        }
    });
    quote! {
        #expanded
        const _: ::core::option::Option<&str> = ::core::option_env!("WINNOW_ARGS_SPEC");
        #(const _: &str = ::core::env!(#read);)*
        #(#left_out)*
    }
    .into()
}

std::thread_local! {
    /// The variables `env!` in an attribute read, for `finish` to make rustc
    /// rebuild when one changes: a derive cannot say so itself.
    static ENV_READ: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
    /// Where a doc comment the derive cannot read is, for `finish` to warn.
    static DOC_LEFT_OUT: std::cell::RefCell<Vec<Span>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A string the derive needs the text of: a literal, or `env!("VAR")`.
fn lit_text(input: syn::parse::ParseStream<'_>) -> syn::Result<LitStr> {
    if input.peek(LitStr) {
        return input.parse();
    }
    if !(input.peek(Ident) && input.peek2(syn::Token![!])) {
        return Err(input.error(TEXT_EXPECTED));
    }
    let mac = input.parse::<syn::Macro>()?;
    Ok(LitStr::new(&env_text(&mac)?, mac.span()))
}

/// Text only the running program shows: a literal or `env!("VAR")`, whose
/// text the pages say too, or any `&'static str` constant, which they cannot.
fn const_text(input: syn::parse::ParseStream<'_>) -> syn::Result<(TokenStream2, Option<String>)> {
    if input.peek(LitStr)
        || (input.peek(Ident)
            && input.peek2(syn::Token![!])
            && input.fork().parse::<syn::Macro>()?.path.is_ident("env"))
    {
        let text = lit_text(input)?;
        return Ok((quote!(#text), Some(text.value())));
    }
    let expr = input.parse::<syn::Expr>()?;
    Ok((quote!(#expr), None))
}

/// Which label an admonition has.
#[derive(Clone, Copy)]
enum Admonition {
    Note,
    Warning,
}

impl Admonition {
    fn name(self) -> &'static str {
        match self {
            Admonition::Note => "note",
            Admonition::Warning => "warning",
        }
    }

    fn tokens(self) -> TokenStream2 {
        match self {
            Admonition::Note => quote!(::winnow_args::help::AdmonitionKind::Note),
            Admonition::Warning => quote!(::winnow_args::help::AdmonitionKind::Warning),
        }
    }
}

/// Help prose: text the pages say too, or a constant only help reads.
#[derive(Clone, Default)]
struct Said {
    /// What the pages say: empty for a constant.
    text: String,
    constant: Option<TokenStream2>,
}

impl Said {
    fn read(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        Ok(match const_text(input)? {
            (_, Some(text)) => Said {
                text,
                constant: None,
            },
            (constant, None) => Said {
                text: String::new(),
                constant: Some(constant),
            },
        })
    }

    /// The pages' text, or `fallback` where they cannot read the constant.
    fn page(&self, fallback: &str) -> String {
        match self.constant {
            Some(_) => fallback.to_owned(),
            None => self.text.clone(),
        }
    }

    /// The text in help, `""` without the `help-text` feature.
    fn help(&self) -> TokenStream2 {
        match &self.constant {
            Some(constant) => quote!(::winnow_args::__text!(@expr #constant)),
            None => text(&self.text),
        }
    }
}

const TEXT_EXPECTED: &str = "expected a string literal or `env!(\"VAR\")`";

/// A `#[doc = …]`'s text: a literal or `env!("VAR")`, as for an option.
/// Anything else, `include_str!` say, is left out with a warning, as rustc
/// expands it for rustdoc only.
fn doc_text(value: &syn::Expr) -> syn::Result<Option<String>> {
    match value {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Str(s),
            ..
        }) => Ok(Some(s.value())),
        syn::Expr::Macro(syn::ExprMacro { mac, .. }) if mac.path.is_ident("env") => {
            env_text(mac).map(Some)
        }
        _ => {
            DOC_LEFT_OUT.with_borrow_mut(|spans| spans.push(value.span()));
            Ok(None)
        }
    }
}

/// `env!("VAR")`, read by the derive and not expanded by rustc, which a derive
/// cannot ask to: the variable as Cargo sets it for the crate being built.
fn env_text(mac: &syn::Macro) -> syn::Result<String> {
    if !mac.path.is_ident("env") {
        return Err(syn::Error::new(mac.span(), TEXT_EXPECTED));
    }
    // As rustc's: the variable's name, then what to say when it is missing.
    let parser = syn::punctuated::Punctuated::<LitStr, syn::Token![,]>::parse_terminated;
    let args = mac.parse_body_with(parser)?;
    let (Some(var), message) = (args.first(), args.get(1)) else {
        return Err(syn::Error::new(mac.span(), TEXT_EXPECTED));
    };
    if args.len() > 2 {
        return Err(syn::Error::new(
            mac.span(),
            "`env!` takes a variable name and a message",
        ));
    }
    let name = var.value();
    let text = std::env::var(&name).map_err(|error| {
        let said = match (error, message) {
            (std::env::VarError::NotPresent, Some(message)) => message.value(),
            (std::env::VarError::NotPresent, None) => {
                format!("environment variable `{name}` not defined at compile time")
            }
            (std::env::VarError::NotUnicode(_), _) => {
                format!("environment variable `{name}` not valid unicode")
            }
        };
        syn::Error::new(var.span(), said)
    })?;
    ENV_READ.with_borrow_mut(|read| read.push(name));
    Ok(text)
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
///   holds `foo` and `--bar`. A word a `double_dash = "required"`
///   positional refuses before `--` is one too. An enum has one at most,
///   and none with `run`. Help does not list it. A parent with
///   `default_subcommand` cannot hold such an enum.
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
    let input = parse_macro_input!(input as DeriveInput);
    finish(expand_subcommand(&input))
}

/// One `match` on the subcommand's name; the variant's `Args` parses the rest.
fn expand_subcommand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "`Subcommand` can only be derived for enums",
        ));
    };
    let mut options = EnumOptions::default();
    let case = rename_all(input, Some(&mut options))?;
    let EnumOptions { runs, multicall } = options;
    let mut names: Vec<(String, &Ident)> = Vec::new();
    let mut arms = Vec::new();
    let mut patterns = Vec::new();
    // The variants holding a type whose first positional may take a negative number.
    let mut negatives = Vec::new();
    let mut signeds = Vec::new();
    let mut subs = Vec::new();
    // Each variant and the type it holds, for `run`.
    let mut held: Vec<(&Ident, Type, bool)> = Vec::new();
    let spec_on = spec::enabled();
    let filed = filed(input)?;
    let identity = spec::identity(input.ident.span(), &filed);
    let mut spec_variants = Vec::new();
    let mut spec_checks = Vec::new();
    // The struct each variant with fields is parsed as.
    let mut structs = Vec::new();
    // The `external` variant and the type of its words.
    let mut external: Option<(&Ident, Type)> = None;
    for variant in &data.variants {
        let ident = &variant.ident;
        if let Some(ty) = external_variant(variant)? {
            if runs.is_some() {
                return Err(syn::Error::new(
                    ident.span(),
                    "`run` calls the type a variant holds, and an `external` variant holds words",
                ));
            }
            if external.replace((ident, ty)).is_some() {
                return Err(syn::Error::new(
                    ident.span(),
                    "one variant at most is `external`",
                ));
            }
            continue;
        }
        let info = variant_names(variant, &mut names, case)?;
        let pattern = byte_patterns(&info.names);
        let primary = LitStr::new(&info.names[0], Span::call_site());
        let fields_of = match &variant.fields {
            Fields::Named(_) => Some(variant_struct(input, variant)?),
            _ => None,
        };
        let inner = match (&variant.fields, &fields_of) {
            (Fields::Unnamed(fields), _) if fields.unnamed.len() == 1 => {
                let ty = &fields.unnamed[0].ty;
                Some(boxed(ty).unwrap_or(ty).clone())
            }
            (_, Some((name, ..))) => Some(syn::parse_quote!(#name)),
            _ => None,
        };
        if let Some(ty) = &inner {
            for name in &info.names {
                let name = LitByteStr::new(name.as_bytes(), Span::call_site());
                negatives.push(quote!((#name, <#ty as ::winnow_args::Args>::NEGATIVE_FIRST)));
                signeds.push(quote!((#name, <#ty as ::winnow_args::Args>::SIGNED_FIRST)));
            }
        }
        // The name a variant with fields is filed under, when it is not its
        // struct's own.
        let mut filed_as = None;
        let mut validate = None;
        if let Some((_, tokens, stated, check)) = fields_of {
            structs.push(tokens);
            filed_as = stated;
            validate = check;
            if runs.is_some() {
                return Err(syn::Error::new(
                    ident.span(),
                    "`run` calls the type a variant holds, and this variant has fields of its own",
                ));
            }
        }
        match &inner {
            Some(_) if matches!(variant.fields, Fields::Named(_)) => {}
            Some(ty) => {
                let is_boxed = matches!(&variant.fields, Fields::Unnamed(f) if boxed(&f.unnamed[0].ty).is_some());
                held.push((ident, ty.clone(), is_boxed));
            }
            None if runs.is_some() => {
                return Err(syn::Error::new(
                    ident.span(),
                    "`run` calls the type a variant holds, and this variant holds none",
                ));
            }
            None => {}
        }
        // The whole doc comment, when the description is its first paragraph.
        let unit_long_about = match inner {
            Some(_) => None,
            None => {
                let (doc, long_doc) = docs(&variant.attrs)?;
                Some(if doc == info.about {
                    long_doc
                } else {
                    info.about.clone()
                })
            }
        };
        let command = match (&inner, &unit_long_about) {
            (Some(ty), _) => quote!(<#ty as ::winnow_args::Args>::HELP),
            (None, long_about) => {
                let (about, long_about) = match &info.about_constant {
                    Some(c) => {
                        let shown = quote!(::winnow_args::__text!(@expr #c));
                        (shown.clone(), shown)
                    }
                    None => (
                        text(&info.about),
                        text(long_about.as_deref().unwrap_or_default()),
                    ),
                };
                quote!(&::winnow_args::help::Command {
                    about: #about,
                    long_about: #long_about,
                    help_flag: true,
                    help_short: true,
                    ..::winnow_args::help::Command::EMPTY
                })
            }
        };
        let about = match (&info.about_constant, &inner, info.about.is_empty()) {
            (Some(c), _, _) => quote!(::winnow_args::__text!(@expr #c)),
            (None, Some(ty), true) => quote!(<#ty as ::winnow_args::Args>::HELP.about),
            _ => text(&info.about),
        };
        let shown = &info.names[1..=info.shown];
        let all = &info.names;
        let hide = info.hide;
        if spec_on {
            let ty = match &inner {
                Some(ty) => {
                    let stated = spec_name(&variant.attrs)?.or(filed_as);
                    let name = spec_type(stated, ty)?;
                    spec_checks.extend(spec_filed(&input.generics, quote!(Args), ty, &name));
                    Some(name)
                }
                None => None,
            };
            spec_variants.push(spec::VariantDoc {
                name: info.names[0].clone(),
                aliases: shown.to_vec(),
                hidden_aliases: info.names[info.shown + 1..].to_vec(),
                about: info.about.clone(),
                long_about: unit_long_about.unwrap_or_default(),
                hide: info.hide,
                surface: info.surface.clone(),
                available_if: info.available_if.clone(),
                ty,
                deprecated: info.deprecation.as_ref().map(DeprecationDoc::spec),
            });
        }
        let deprecated = DeprecationDoc::tokens(info.deprecation.as_ref());
        subs.push(quote! {
            ::winnow_args::help::Sub {
                name: #primary,
                aliases: &[#(#shown),*],
                names: &[#(#all),*],
                command: #command,
                about: #about,
                hide: #hide,
                deprecated: #deprecated,
            }
        });
        // Read here, so a payload only printed is not dead code.
        let read_payload = quote! {
            |__item| match __item {
                Self::#ident(__read) => {
                    let _ = __read;
                }
                #[allow(unreachable_patterns)]
                _ => {}
            }
        };
        let parse = match &variant.fields {
            Fields::Unit => {
                let index = subs.len() - 1;
                quote! {
                    __wa::finish_with(
                        __input,
                        __globals,
                        <Self as ::winnow_args::Args>::HELP.subcommands[#index].command,
                    )
                    .map(|()| Self::#ident)
                }
            }
            Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
                let ty = &fields.unnamed[0].ty;
                match boxed(ty) {
                    Some(inner) => {
                        let guard = no_unknown_env(inner, "a subcommand", &input.generics);
                        quote! {{
                            #guard
                            <#inner as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                                .map(|v| Self::#ident(::std::boxed::Box::new(v)))
                                .inspect(#read_payload)
                        }}
                    }
                    None => {
                        let guard = no_unknown_env(ty, "a subcommand", &input.generics);
                        quote! {{
                            #guard
                            <#ty as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                                .map(Self::#ident)
                                .inspect(#read_payload)
                        }}
                    }
                }
            }
            Fields::Named(fields) => {
                let ty = inner.as_ref().expect("a struct for the fields");
                let names = fields.named.iter().map(|field| &field.ident);
                let names: Vec<_> = names.collect();
                let check = validate.as_ref().map(|path| {
                    quote! {
                        .and_then(|__built| {
                            (#path)(&__built)?;
                            ::core::result::Result::Ok(__built)
                        })
                    }
                });
                quote! {
                    <#ty as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                        .map(|#ty { #(#names),* }| Self::#ident { #(#names),* })
                        #check
                }
            }
            _ => {
                return Err(syn::Error::new(
                    variant.span(),
                    "a subcommand variant is a unit, holds one `Args` type or has named fields",
                ));
            }
        };
        let record = info.deprecation.as_ref().map(|_| {
            quote! {
                if let ::core::option::Option::Some(__deprecation) = #deprecated {
                    __wa::deprecated_command(__name, __deprecation);
                }
            }
        });
        arms.push(quote!(#pattern => { #record (#parse).map_err(|e| e.within(#primary)) },));
        patterns.push(pattern);
    }
    let (about_text, long_about_text) = docs(&input.attrs)?;
    let (about, long_about) = (text(&about_text), text(&long_about_text));
    if spec_on {
        spec::write_subcommands(
            input.ident.span(),
            &filed,
            &spec::SubsDoc {
                about: &about_text,
                long_about: &long_about_text,
                variants: &spec_variants,
                external: external.is_some(),
                multicall,
            },
        )?;
    }

    // A name no variant has is the external one's, which takes the words left.
    let has_external = external.is_some();
    let (external_const, external_arm, external_word) = match &external {
        Some((ident, ty)) => (
            quote!(
                const EXTERNAL: bool = true;
            ),
            quote! {
                _ => __wa::external::<#ty>(__name, __input, "<COMMAND>").map(Self::#ident),
            },
            quote! {
                if !__word.after_separator {
                    return <Self as __wa::Subcommand>::parse_subcommand(
                        &**__word.value, __input, __globals,
                    );
                }
            },
        ),
        None => (
            quote!(),
            quote! {
                _ => ::core::result::Result::Err(__wa::Error::unexpected_arg(
                    __input.offset(),
                    ::std::string::String::from_utf8_lossy(__name),
                )),
            },
            quote!(),
        ),
    };
    // An enum whose one variant is `external` names none.
    let has_body = match patterns.is_empty() {
        true => quote!(false),
        false => quote!(matches!(__name, #(#patterns)|*)),
    };
    let negative_first = (!negatives.is_empty()).then(|| {
        quote! {
            const NEGATIVE_FIRST: &'static [(&'static [u8], bool)] = &[#(#negatives),*];
        }
    });
    let signed_first = (!signeds.is_empty()).then(|| {
        quote! {
            const SIGNED_FIRST: &'static [(&'static [u8], bool)] = &[#(#signeds),*];
        }
    });
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    let run_impl = runs.map(|runs| run_impl(input, runs, &held));
    Ok(quote! {
        #(#structs)*
        #(#spec_checks)*
        #run_impl
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Subcommand for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;
            #external_const

            #[inline]
            fn has(__name: &[u8]) -> bool {
                #has_body
            }

            #negative_first
            #signed_first

            fn parse_subcommand(
                __name: &[u8],
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                match __name {
                    #(#arms)*
                    #external_arm
                }
            }
        }

        #[automatically_derived]
        impl #impl_generics ::winnow_args::Args for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;

            // Compiled here and never inlined, so a program in another crate has
            // no copy of the help.
            #[inline(never)]
            fn help_data() -> &'static ::winnow_args::help::Command {
                <Self as ::winnow_args::Args>::HELP
            }

            const HELP: &'static ::winnow_args::help::Command = &::winnow_args::help::Command {
                about: #about,
                long_about: #long_about,
                subcommands: &[#(#subs),*],
                subcommand_required: true,
                help_flag: true,
                help_short: true,
                multicall: #multicall,
                external_subcommands: #has_external,
                ..::winnow_args::help::Command::EMPTY
            };

            fn parse_argv_with(
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                let __help = <Self as ::winnow_args::Args>::HELP;
                // Inherited global flags may come before the subcommand's name.
                loop {
                    if __input.is_empty() {
                        return ::core::result::Result::Err(
                            __wa::Error::missing_subcommand(__input.offset()),
                        );
                    }
                    let __arg = __wa::arg(__input)?;
                    match __arg {
                        __wa::Arg::Word(__word) => {
                            if <Self as __wa::Subcommand>::has(&**__word.value) {
                                return <Self as __wa::Subcommand>::parse_subcommand(
                                    &**__word.value, __input, __globals,
                                );
                            }
                            if &**__word.value == b"help" {
                                return ::core::result::Result::Err(__wa::help_word(__help, __input));
                            }
                            #external_word
                        }
                        __wa::Arg::Long(_) | __wa::Arg::Short(_)
                            if __globals.bind(&__arg, __input)? =>
                        {
                            continue;
                        }
                        __wa::Arg::Long(__flag) if __flag.name == b"help" => {
                            return ::core::result::Result::Err(__wa::Error::help(__help, true));
                        }
                        __wa::Arg::Short(__flag) if __flag.letter == 'h' => {
                            return ::core::result::Result::Err(__wa::Error::help(__help, false));
                        }
                        _ => {}
                    }
                    return ::core::result::Result::Err(__arg.unexpected());
                }
            }
        }
    })
}

/// The struct a variant with named fields is parsed as: its name, and its
/// definition with the `Args` it derives. The variant's doc comment and the
/// options that are not about its name are the struct's.
fn variant_struct(
    input: &DeriveInput,
    variant: &syn::Variant,
) -> syn::Result<(Ident, TokenStream2, Option<String>, Option<syn::Expr>)> {
    let Fields::Named(fields) = &variant.fields else {
        unreachable!("called for a variant with named fields");
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            variant.ident.span(),
            "a variant with fields in a generic enum is not supported: hold a struct that derives `Args`",
        ));
    }
    let name = quote::format_ident!("__{}_{}", input.ident, variant.ident);
    let mut options: Vec<syn::Meta> = Vec::new();
    // The enum calls it with the variant built, not the struct.
    let mut validate = None;
    for attr in variant.attrs.iter().filter(|a| is_ours(a)) {
        let metas = attr.parse_args_with(
            syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
        )?;
        for meta in metas {
            let key = meta.path().get_ident().map(Ident::to_string);
            match (key.as_deref(), &meta) {
                // Its name among the subcommands, and whether naming it is
                // deprecated, which the enum reads.
                (
                    Some(
                        "name"
                        | "alias"
                        | "alias_hidden"
                        | "hide"
                        | "deprecated"
                        | "deprecated_warn_at"
                        | "deprecated_remove_at",
                    ),
                    _,
                ) => {}
                (Some("unknown_env"), _) => {
                    return Err(syn::Error::new_spanned(
                        meta.path(),
                        "a subcommand cannot set `unknown_env`: only the struct that is parsed runs it",
                    ));
                }
                (Some("validate"), syn::Meta::NameValue(pair)) => {
                    if validate.is_some() {
                        return Err(syn::Error::new_spanned(
                            &pair.path,
                            "`validate` is given twice",
                        ));
                    }
                    validate = Some(pair.value.clone());
                }
                (Some("help"), syn::Meta::NameValue(pair)) => {
                    let text = &pair.value;
                    options.push(syn::parse_quote!(about = #text));
                }
                (Some("long_help"), syn::Meta::NameValue(pair)) => {
                    let text = &pair.value;
                    options.push(syn::parse_quote!(long_about = #text));
                }
                _ => options.push(meta),
            }
        }
    }
    // An enum filed under another name has its variants filed under it too,
    // so two enums of one name in a file are told apart as they are. A
    // variant that states its own name keeps it: `spec` is among the options.
    let enum_name = filed(input)?;
    let stated = (spec_name(&variant.attrs)?.is_none() && input.ident != enum_name.as_str())
        .then(|| format!("__{enum_name}_{}", variant.ident));
    if let Some(stated) = &stated {
        options.push(syn::parse_quote!(spec = #stated));
    }
    let docs = variant.attrs.iter().filter(|a| a.path().is_ident("doc"));
    let docs: Vec<_> = docs.collect();
    let named = &fields.named;
    let derived: DeriveInput = syn::parse_quote! {
        #(#docs)*
        #[arg(#(#options),*)]
        struct #name { #named }
    };
    let args = expand(&derived)?;
    // The definition has no derive, so no attribute of ours or of another
    // derive of the enum: only what the compiler itself reads.
    let plain = named.iter().map(|field| {
        let attrs = field.attrs.iter().filter(|a| a.path().is_ident("cfg"));
        let (ident, ty) = (&field.ident, &field.ty);
        quote!(#(#attrs)* #ident: #ty)
    });
    let tokens = quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        struct #name { #(#plain),* }
        #args
    };
    Ok((name, tokens, stated, validate))
}

/// Why a struct with `default_subcommand` cannot hold an enum with an
/// `external` variant.
const DEFAULT_AND_EXTERNAL: &str =
    "`default_subcommand` takes every word an `external` variant would take";

/// The `T` of an `#[arg(external)]` variant, `Other(Vec<T>)`; `None` for
/// any other variant.
fn external_variant(variant: &syn::Variant) -> syn::Result<Option<Type>> {
    let mut found = None;
    let mut others = Vec::new();
    for attr in variant.attrs.iter().filter(|a| is_ours(a)) {
        let metas = attr.parse_args_with(
            syn::punctuated::Punctuated::<syn::Meta, syn::Token![,]>::parse_terminated,
        )?;
        for meta in metas {
            match meta {
                syn::Meta::Path(path) if path.is_ident("external") => found = Some(path),
                other => others.push(other),
            }
        }
    }
    let Some(path) = found else {
        return Ok(None);
    };
    if let Some(other) = others.first() {
        return Err(syn::Error::new_spanned(
            other,
            "`external` takes no other option",
        ));
    }
    let words = match &variant.fields {
        Fields::Unnamed(fields) if fields.unnamed.len() == 1 => {
            let ty = &fields.unnamed[0].ty;
            last_segment(ty)
                .filter(|s| s.ident == "Vec")
                .and_then(inner)
        }
        _ => None,
    };
    words.cloned().map(Some).ok_or_else(|| {
        syn::Error::new_spanned(
            path,
            "an `external` variant holds the words in a `Vec`, as `Other(Vec<String>)`",
        )
    })
}

/// `Run` or `RunAsync` for a `Subcommand` enum: the command it holds is run,
/// with whatever context it takes. Every variant's type produces the same.
fn run_impl(input: &DeriveInput, runs: Runs, held: &[(&Ident, Type, bool)]) -> TokenStream2 {
    if held.is_empty() {
        // An enum with no variant holds nothing to run: it is never built.
        return quote!();
    }
    let name = &input.ident;
    let (_, ty_generics, where_clause) = input.generics.split_for_impl();
    // The enum's own parameters, without the defaults an `impl` may not state.
    let mut generics = input.generics.clone();
    for param in &mut generics.params {
        match param {
            syn::GenericParam::Type(param) => param.default = None,
            syn::GenericParam::Const(param) => param.default = None,
            syn::GenericParam::Lifetime(_) => {}
        }
    }
    let params = generics.params.iter();
    let (the_trait, method) = match runs {
        Runs::Sync => (quote!(::winnow_args::run::Run), quote!(run)),
        Runs::Async => (quote!(::winnow_args::run::RunAsync), quote!(run_async)),
    };
    // One output for all: a type two variants hold is then bound twice alike.
    let bounds = held
        .iter()
        .map(|(_, ty, _)| quote!(#ty: #the_trait<__C, Output = __O>));
    let own_bounds = where_clause
        .iter()
        .flat_map(|clause| clause.predicates.iter());
    let arms = held.iter().map(|(ident, ty, is_boxed)| {
        let command = match is_boxed {
            true => quote!(*__command),
            false => quote!(__command),
        };
        let call = quote!(<#ty as #the_trait<__C>>::#method(#command, __context));
        match runs {
            Runs::Sync => quote!(Self::#ident(__command) => #call,),
            Runs::Async => quote!(Self::#ident(__command) => #call.await,),
        }
    });
    let function = match runs {
        Runs::Sync => quote!(fn run(self, __context: __C) -> Self::Output),
        Runs::Async => quote!(async fn run_async(self, __context: __C) -> Self::Output),
    };
    quote! {
        #[automatically_derived]
        // Whether the future is `Send` is the commands' to say, not this `match`'s.
        #[allow(clippy::future_not_send)]
        impl<#(#params,)* __C, __O> #the_trait<__C> for #name #ty_generics
        where
            #(#own_bounds,)*
            #(#bounds,)*
        {
            type Output = __O;

            #function {
                match self {
                    #(#arms)*
                }
            }
        }
    }
}

/// Derive `Occurrence` for an enum of flags and positionals. An
/// `#[arg(sequence)]` field of an `Args` struct keeps them in command-line order.
///
/// A variant is a unit (a switch) or holds one value, or the sign of `-x`
/// and `+x` (see `plus`) and a value. `Spanned<T>` records the
/// offset and whether the value was attached. With no `short`, `long` or
/// `alias`, the name is kebab case (`AsNeeded` is `--as-needed`). The doc
/// comment is the help. A spelling used twice, here or on the parent, is a
/// compile error.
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
    let input = parse_macro_input!(input as DeriveInput);
    finish(expand_occurrence(&input))
}

/// Derive `FromArg` for an enum of unit variants. The value's bytes select a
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
/// It implements the `ValueEnum` trait too: `Color::WhenTerminal.name()` is
/// `"auto"`, and `Color::variants()` lists every variant.
#[proc_macro_derive(ValueEnum, attributes(arg, winnow_args))]
pub fn derive_value_enum(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    finish(expand_value_enum(&input))
}

/// Exclusive or ordered flags as enum variants: one group's members, so the
/// code that reads them matches on a type rather than on which of several
/// fields is set. Each unit variant is one switch, named by its own name in
/// kebab-case unless it says `long`; `#[arg(short = 'p', long = "plain")]`
/// spells it, `alias` and `visible_alias` add names, and its doc comment or
/// `help` is its help. A tuple variant holding one value, `Output(PathBuf)`,
/// is a flag that takes that value, parsed with the payload's `FromArg`.
///
/// A field holds one and says `#[arg(arg_group)]`, as `Mode`, `Option<Mode>`
/// or `Vec<Mode>`: a bare `Mode` must be given, `Option<Mode>` may be left
/// alone, and `Vec<Mode>` keeps every occurrence in command-line order. Two
/// different members given together conflict, unless the field is a `Vec`.
/// The enum's `#[arg(name = "…")]` names the group in errors; the default is
/// the enum's name in kebab-case.
#[proc_macro_derive(ArgGroup, attributes(arg, winnow_args))]
pub fn derive_arg_group(input: TokenStream) -> TokenStream {
    let input = parse_macro_input!(input as DeriveInput);
    finish(expand_arg_group(&input))
}

/// `#[derive(ArgGroup)]`: the trait impl the `Args` derive reads the members
/// from, all `const` or `fn` so a holding struct's tables stay `static`.
fn expand_arg_group(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "`ArgGroup` can only be derived for enums",
        ));
    };
    if !input.generics.params.is_empty() {
        return Err(syn::Error::new(
            input.generics.span(),
            "`ArgGroup` cannot be derived for a generic enum",
        ));
    }
    let ident = &input.ident;
    let mut group_name = None;
    for attr in input.attrs.iter().filter(|a| is_ours(a)) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                group_name = Some(lit_text(meta.value()?)?.value());
                Ok(())
            } else if meta.path.is_ident("spec") {
                // Read by `filed`, which accepts what this parser accepts.
                let _ = lit_text(meta.value()?)?;
                Ok(())
            } else {
                Err(meta.error("expected `name = \"…\"` or `spec = \"…\"`"))
            }
        })?;
    }
    let group_name = group_name.unwrap_or_else(|| kebab_case(&ident.unraw().to_string()));
    let spec_on = spec::enabled();
    let filed = filed(input)?;
    let identity = spec::identity(input.ident.span(), &filed);
    let mut spec_checks = Vec::new();
    let mut spec_items = Vec::new();
    let mut seen: Vec<(String, &Ident)> = Vec::new();
    let mut members = Vec::new();
    let mut displays = Vec::new();
    let mut items = Vec::new();
    let mut long_arms = Vec::new();
    let mut short_arms = Vec::new();
    let mut build_arms = Vec::new();
    for variant in &data.variants {
        let vident = &variant.ident;
        let (mut long, mut short, mut alias, mut visible, mut value_name, mut hide) =
            (None, None, Vec::new(), Vec::new(), None, false);
        let (mut help, mut long_help) = (None, None);
        for attr in variant.attrs.iter().filter(|a| is_ours(a)) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("long") {
                    long = Some(lit_text(meta.value()?)?.value());
                } else if meta.path.is_ident("short") {
                    short = Some(meta.value()?.parse::<LitChar>()?.value());
                } else if meta.path.is_ident("alias") {
                    alias.extend(aliases(&meta)?);
                } else if meta.path.is_ident("visible_alias") {
                    visible.extend(aliases(&meta)?);
                } else if meta.path.is_ident("value_name") {
                    value_name = Some(lit_text(meta.value()?)?.value());
                } else if meta.path.is_ident("help") {
                    help = Some(lit_text(meta.value()?)?.value());
                } else if meta.path.is_ident("long_help") {
                    long_help = Some(lit_text(meta.value()?)?.value());
                } else if meta.path.is_ident("hide") {
                    hide = true;
                } else {
                    return Err(meta.error(
                        "expected `long`, `short`, `alias`, `visible_alias`, `value_name`, \
                         `help`, `long_help` or `hide`",
                    ));
                }
                Ok(())
            })?;
        }
        let (takes_value, payload) = match &variant.fields {
            Fields::Unit => (false, None),
            Fields::Unnamed(f) if f.unnamed.len() == 1 => {
                let ty = &f.unnamed[0].ty;
                (true, Some(boxed(ty).unwrap_or(ty).clone()))
            }
            _ => {
                return Err(syn::Error::new(
                    variant.span(),
                    "an `ArgGroup` variant is a switch or holds one value, `Output(PathBuf)`",
                ));
            }
        };
        let canonical = long.unwrap_or_else(|| kebab_case(&vident.unraw().to_string()));
        let mut longs = vec![canonical.clone()];
        longs.extend(alias.iter().cloned());
        longs.extend(visible.iter().cloned());
        for l in &longs {
            if let Some((_, other)) = seen.iter().find(|(n, _)| n == l) {
                return Err(syn::Error::new(
                    vident.span(),
                    format!("`--{l}` is already used by `{other}`"),
                ));
            }
            seen.push((l.clone(), vident));
        }
        if let Some(c) = short {
            let key = format!("-{c}");
            if seen.iter().any(|(n, _)| n == &key) {
                return Err(syn::Error::new(
                    vident.span(),
                    format!("`-{c}` is already used"),
                ));
            }
            seen.push((key, vident));
        }
        // A member always has its canonical long, so the display is a long.
        let display = format!("--{}", longs[0]);
        if longs.iter().any(|l| l == "help") || short == Some('h') {
            return Err(syn::Error::new(
                vident.span(),
                "a member cannot name the help flag (`--help` or `-h`), which prints help: \
                 choose another spelling",
            ));
        }
        let i = members.len();
        let display_lit = LitStr::new(&display, Span::call_site());
        displays.push(display_lit.clone());
        members.push(quote! {
            ::winnow_args::__private::GroupMember {
                takes_value: #takes_value,
                display: #display_lit,
            }
        });
        for l in &longs {
            let lit = LitByteStr::new(l.as_bytes(), Span::call_site());
            long_arms.push(quote!(#lit => ::core::option::Option::Some(#i),));
        }
        if let Some(c) = short {
            let lit = LitChar::new(c, Span::call_site());
            short_arms.push(quote!(#lit => ::core::option::Option::Some(#i),));
        }
        let build = match &payload {
            None => quote!(::core::result::Result::Ok(Self::#vident)),
            Some(ty) => quote! {{
                let __v = value.ok_or_else(|| -> ::winnow_args::error::BoxError {
                    "a value was expected".into()
                })?;
                let __b: &::winnow_args::BStr = ::winnow_args::BStr::new(__v);
                <#ty as ::winnow_args::FromArg>::from_arg(__b).map(Self::#vident)
            }},
        };
        build_arms.push(quote!(#i => #build,));
        // One help row a variant, as a field's `help_item` makes it.
        let (doc, _) = docs(&variant.attrs)?;
        let about = help.unwrap_or_else(|| {
            doc.split("\n\n")
                .next()
                .unwrap_or_default()
                .replace('\n', " ")
        });
        let long_about = long_help.unwrap_or(doc);
        let help_t = text(&about);
        let long_help_t = text(&long_about);
        let short_lit = opt_char(short);
        let long_lit = opt_str(Some(&longs[0]));
        let alias_lits: Vec<LitStr> = alias
            .iter()
            .map(|l| LitStr::new(l, Span::call_site()))
            .collect();
        let visible_lits: Vec<LitStr> = visible
            .iter()
            .map(|l| LitStr::new(l, Span::call_site()))
            .collect();
        let value_name_t = if takes_value {
            opt_str(value_name.as_deref().or(Some("VALUE")))
        } else {
            quote!(::core::option::Option::None)
        };
        let (choices, hint) = match &payload {
            Some(ty) => (
                quote!(<#ty as ::winnow_args::FromArg>::CHOICES),
                quote!(<#ty as ::winnow_args::FromArg>::HINT),
            ),
            None => (quote!(&[]), quote!(::winnow_args::complete::Hint::Nothing)),
        };
        items.push(quote! {
            ::winnow_args::help::Item {
                short: #short_lit,
                long: #long_lit,
                aliases: &[#(#alias_lits),*],
                visible_aliases: &[#(#visible_lits),*],
                negate: ::core::option::Option::None,
                value_name: #value_name_t,
                value_names: &[],
                help: #help_t,
                long_help: #long_help_t,
                heading: ::core::option::Option::None,
                hide: #hide,
                positional: false,
                required: false,
                multiple: false,
                trailing: false,
                stop_flags: false,
                default: ::core::option::Option::None,
                env: ::core::option::Option::None,
                choices: #choices,
                choice_help: ::core::option::Option::None,
                hide_choices: false,
                choices_open: false,
                deprecated: ::core::option::Option::None,
                require_equals: false,
                global: false,
                more_shorts: &[],
                plus: ::core::option::Option::None,
                optional_value: false,
                values: 1,
                more_values: false,
                hint: #hint,
                complete: ::core::option::Option::None,
                admonitions: &[],
                warning: "",
                no_flag: false,
                env_names: &[],
            }
        });
        if spec_on {
            let value_ty = payload.as_ref();
            spec_checks.extend(spec_check(&input.generics, value_ty, None));
            spec_items.push(spec::ItemDoc {
                short,
                long: longs.first().cloned(),
                aliases: alias.clone(),
                visible_aliases: visible.clone(),
                value_name: takes_value
                    .then(|| value_name.clone().unwrap_or_else(|| "VALUE".to_owned())),
                help: about.clone(),
                long_help: long_about.clone(),
                hide,
                choices_ty: value_ty.and_then(|ty| choices_name(None, ty)),
                ..spec::ItemDoc::default()
            });
        }
    }
    if members.is_empty() {
        return Err(syn::Error::new(
            input.span(),
            "an `ArgGroup` enum has at least one variant",
        ));
    }
    if members.len() > 128 {
        return Err(syn::Error::new(
            input.span(),
            "an `ArgGroup` enum has at most 128 variants: the seen-member bits are a u128",
        ));
    }
    let name_lit = LitStr::new(&group_name, Span::call_site());
    if spec_on {
        spec::write_group(input.ident.span(), &filed, &spec_items)?;
    }
    Ok(quote! {
        #(#spec_checks)*
        impl ::winnow_args::ArgGroup for #ident {
            const NAME: &'static str = #name_lit;
            const SPEC: &'static str = #identity;
            const MEMBERS: &'static [::winnow_args::__private::GroupMember] = &[#(#members),*];
            const DISPLAYS: &'static [&'static str] = &[#(#displays),*];
            const ITEMS: &'static [::winnow_args::help::Item] = &[#(#items),*];

            fn member_by_long(name: &[u8]) -> ::core::option::Option<usize> {
                match name {
                    #(#long_arms)*
                    _ => ::core::option::Option::None,
                }
            }

            fn member_by_short(letter: char) -> ::core::option::Option<usize> {
                match letter {
                    #(#short_arms)*
                    _ => ::core::option::Option::None,
                }
            }

            fn from_member(
                member: usize,
                value: ::core::option::Option<&[u8]>,
            ) -> ::core::result::Result<Self, ::winnow_args::error::BoxError> {
                match member {
                    #(#build_arms)*
                    _ => ::core::result::Result::Err("no such member".into()),
                }
            }
        }
    })
}

/// `from_arg`: a `match` on the long name and one on the letter, each arm
/// building its variant; `from_word`: the positional variant, if any.
fn expand_occurrence(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "`Occurrence` can only be derived for enums",
        ));
    };
    let (mut long_arms, mut short_arms, mut plus_arms) = (Vec::new(), Vec::new(), Vec::new());
    let (mut single_dash, mut prefixes) = (Vec::new(), Vec::new());
    let mut letters = Vec::new();
    let (mut word, mut unknown, mut bundle) = (None, None, None);
    let mut seen = std::collections::HashMap::new();
    // What help lists: one row a variant, in declaration order.
    let mut help_items = Vec::new();
    let spec_on = spec::enabled();
    let filed = filed(input)?;
    let identity = spec::identity(input.ident.span(), &filed);
    let mut spec_rows = Vec::new();
    let mut spec_checks = Vec::new();
    // `allow_hyphen_values` and `keep_equals` on the enum: every value
    // variant's default.
    let (mut enum_hyphen_values, mut enum_keep_equals) = (false, false);
    for attr in input.attrs.iter().filter(|a| is_ours(a)) {
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("allow_hyphen_values") {
                enum_hyphen_values = true;
                Ok(())
            } else if meta.path.is_ident("keep_equals") {
                enum_keep_equals = true;
                Ok(())
            } else if skip_spec(&meta)? {
                Ok(())
            } else {
                Err(meta.error("expected `allow_hyphen_values`, `keep_equals` or `spec`"))
            }
        })?;
    }
    for variant in &data.variants {
        let ident = &variant.ident;
        let (mut short, mut longs, mut visible, mut positional) =
            (None, Vec::new(), Vec::new(), false);
        let mut plus = None;
        let (mut two_dashes, mut prefix, mut value_name) = (false, false, None);
        let (mut hyphen_values, mut negative_numbers, mut numeric_numbers) =
            (enum_hyphen_values, false, false);
        let (mut require_equals, mut default_missing) = (false, None);
        let mut keep_equals = enum_keep_equals;
        let mut detached_only = false;
        let (mut skip, mut is_unknown, mut is_bundle) = (false, false, false);
        let stated = spec_name(&variant.attrs)?;
        for attr in variant.attrs.iter().filter(|a| is_ours(a)) {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("allow_hyphen_values") {
                    hyphen_values = true;
                } else if meta.path.is_ident("allow_negative_numbers") {
                    negative_numbers = true;
                } else if meta.path.is_ident("numeric") {
                    numeric_numbers = true;
                } else if meta.path.is_ident("require_equals") {
                    require_equals = true;
                } else if meta.path.is_ident("keep_equals") {
                    keep_equals = true;
                } else if meta.path.is_ident("detached_only") {
                    detached_only = true;
                } else if meta.path.is_ident("default_missing") {
                    default_missing = Some(lit_text(meta.value()?)?.value());
                } else if meta.path.is_ident("skip") {
                    skip = true;
                } else if meta.path.is_ident("bundle") {
                    is_bundle = true;
                } else if meta.path.is_ident("unknown") {
                    is_unknown = true;
                } else if meta.path.is_ident("short") {
                    if short.is_some() {
                        return Err(meta.error("an `Occurrence` variant has one `short`"));
                    }
                    short = Some(meta.value()?.parse::<LitChar>()?.value());
                } else if meta.path.is_ident("plus") {
                    if plus.is_some() {
                        return Err(meta.error("an `Occurrence` variant has one `plus`"));
                    }
                    plus = Some(meta.value()?.parse::<LitChar>()?.value());
                } else if meta.path.is_ident("long") {
                    longs.push(if meta.input.peek(syn::Token![=]) {
                        lit_text(meta.value()?)?.value()
                    } else {
                        kebab_case(&ident.to_string())
                    });
                } else if meta.path.is_ident("alias") {
                    longs.extend(aliases(&meta)?);
                } else if meta.path.is_ident("visible_alias") {
                    visible.extend(aliases(&meta)?);
                } else if meta.path.is_ident("positional") {
                    positional = true;
                } else if meta.path.is_ident("two_dashes") {
                    two_dashes = true;
                } else if meta.path.is_ident("prefix") {
                    prefix = true;
                } else if meta.path.is_ident("value_name") {
                    value_name = Some(lit_text(meta.value()?)?.value());
                } else if skip_spec(&meta)? || meta.path.is_ident("verbatim_doc_comment") {
                } else {
                    return Err(meta.error(
                        "expected `short`, `plus`, `long`, `alias`, `visible_alias`, `positional`, `two_dashes`, `prefix`, \
                         `value_name`, `verbatim_doc_comment`, `allow_hyphen_values`, `allow_negative_numbers`, `numeric`, \
                         `require_equals`, `keep_equals`, `detached_only`, `default_missing`, `skip`, `unknown` or `bundle`",
                    ));
                }
                Ok(())
            })?;
        }
        let held: Vec<&Type> = match &variant.fields {
            Fields::Unit => Vec::new(),
            Fields::Unnamed(f) => f.unnamed.iter().map(|f| &f.ty).collect(),
            Fields::Named(_) => Vec::new(),
        };
        // `-x` and `+x` as one variant: it holds the sign, as the fields do.
        let same_letter = plus.is_some() && plus == short;
        let (sign, takes) = match (held.as_slice(), &variant.fields) {
            (_, Fields::Named(_)) => (Sign::None, None::<Type>),
            ([], _) => (Sign::None, None),
            ([ty], _) if same_letter && is_bool(ty) => (Sign::Alone, None),
            ([ty], _) if same_letter && signed(ty).is_some() => (Sign::Tuple, signed(ty)),
            ([ty], _) => (Sign::None, Some((*ty).clone())),
            ([sign, ty], _) if same_letter && is_bool(sign) => (Sign::Pair, Some((*ty).clone())),
            _ => (Sign::None, None),
        };
        let shape_ok = match (&variant.fields, held.len()) {
            (Fields::Unit, _) | (Fields::Unnamed(_), 1) => true,
            (Fields::Unnamed(_), 2) => sign == Sign::Pair,
            _ => false,
        };
        if !shape_ok {
            return Err(syn::Error::new(
                variant.span(),
                "an `Occurrence` variant is a unit (a switch) or holds one value; with `plus` \
                 equal to `short`, it holds the sign (`bool`) and may hold a value after it",
            ));
        }
        if same_letter && sign == Sign::None {
            return Err(syn::Error::new(
                variant.span(),
                "with `plus` equal to `short`, the variant holds the sign of `-x` and `+x`: \
                 `bool`, `(bool, T)`, or `bool` and a value",
            ));
        }
        let takes = takes.as_ref();
        if skip {
            // Built by the program itself (from a `-z` keyword, say), never parsed.
            continue;
        }
        // A `Spanned<T>` value also records where it was and whether it was attached.
        let spanned = takes.and_then(|ty| {
            last_segment(ty)
                .filter(|s| s.ident == "Spanned")
                .and_then(inner)
        });
        // An `Option<T>` field takes `T`, and a bare flag is `None` under
        // `require_equals`, not a converted default.
        let optional = takes.and_then(|ty| {
            last_segment(ty)
                .filter(|s| s.ident == "Option")
                .and_then(inner)
        });
        let wrap = |value: TokenStream2, offset: TokenStream2, attached: TokenStream2| {
            if spanned.is_some() {
                quote! {
                    ::winnow_args::value::Spanned {
                        value: #value,
                        offset: #offset,
                        attached: #attached,
                    }
                }
            } else {
                value
            }
        };
        if positional || is_unknown || is_bundle {
            let Some(ty) = takes else {
                return Err(syn::Error::new(
                    variant.span(),
                    "a positional, `unknown` or `bundle` variant holds its value",
                ));
            };
            let ty = spanned.unwrap_or(ty);
            let slot = if positional {
                &mut word
            } else if is_unknown {
                &mut unknown
            } else {
                &mut bundle
            };
            if slot.is_some() {
                return Err(syn::Error::new(
                    variant.span(),
                    "at most one positional, one `unknown` and one `bundle` variant",
                ));
            }
            let name = value_name.unwrap_or_else(|| ident.to_string().to_uppercase());
            if positional {
                help_items.push(occurrence_item(
                    variant,
                    None,
                    None,
                    &[],
                    &[],
                    Some(&name),
                    Some(ty),
                    false,
                    false,
                )?);
                if spec_on {
                    spec_checks.extend(spec_check(&input.generics, Some(ty), stated.as_ref()));
                    spec_rows.push(occurrence_spec(
                        variant,
                        spec::ItemDoc {
                            value_name: Some(name.clone()),
                            choices_ty: choices_name(stated.as_ref(), ty),
                            ..spec::ItemDoc::default()
                        },
                    )?);
                }
            }
            let value = wrap(
                quote!(__word.convert::<#ty>(#name)?),
                quote!(__word.offset),
                quote!(false),
            );
            *slot = Some(quote!({
                let __item = Self::#ident(#value);
                // Read here, so a value only printed is not dead code.
                match &__item {
                    Self::#ident(__read) => {
                        let _ = __read;
                    }
                    #[allow(unreachable_patterns)]
                    _ => {}
                }
                ::core::result::Result::Ok(::core::option::Option::Some(__item))
            }));
            continue;
        }
        if (positional || is_unknown || is_bundle) && plus.is_some() {
            return Err(syn::Error::new(
                variant.span(),
                "a positional, `unknown` or `bundle` variant has no `plus`",
            ));
        }
        if plus.is_some() && prefix {
            return Err(syn::Error::new(
                variant.span(),
                "`prefix` is for a `short` letter, not `plus`",
            ));
        }
        if short.is_none() && longs.is_empty() && plus.is_none() {
            longs.push(kebab_case(&ident.to_string()));
        }
        let spelled = short
            .map(|c| format!("-{c}"))
            .into_iter()
            .chain(plus.map(|c| format!("+{c}")))
            .chain(longs.iter().chain(&visible).map(|l| format!("--{l}")));
        for name in spelled {
            if let Some(other) = seen.insert(name.clone(), ident.clone()) {
                return Err(syn::Error::new(
                    variant.span(),
                    format!("`{name}` is already used by `{other}`"),
                ));
            }
        }
        let value = takes.map(|ty| spanned.or(optional).unwrap_or(ty));
        help_items.push(occurrence_item(
            variant,
            short,
            plus,
            &longs,
            &visible,
            takes
                .is_some()
                .then(|| value_name.as_deref().unwrap_or("VALUE")),
            value,
            require_equals,
            default_missing.is_some(),
        )?);
        if spec_on {
            let value_ty = takes.map(|ty| spanned.or(optional).unwrap_or(ty));
            spec_checks.extend(spec_check(&input.generics, value_ty, stated.as_ref()));
            spec_rows.push(occurrence_spec(
                variant,
                spec::ItemDoc {
                    short,
                    plus,
                    long: longs.first().cloned(),
                    aliases: longs.iter().skip(1).cloned().collect(),
                    visible_aliases: visible.clone(),
                    value_name: value_ty
                        .map(|_| value_name.clone().unwrap_or_else(|| "VALUE".to_owned())),
                    choices_ty: value_ty.and_then(|ty| choices_name(stated.as_ref(), ty)),
                    require_equals,
                    optional_value: default_missing.is_some(),
                    two_dashes,
                    prefix,
                    ..spec::ItemDoc::default()
                },
            )?);
        }
        // `true` for `-x` (or a long name), `false` for `+x`.
        let sign_of = (sign != Sign::None).then(|| {
            quote!(let __sign = !matches!(__arg, ::winnow_args::Arg::Short(__flag) if __flag.plus);)
        });
        // The variant, given its value.
        let build = |value: TokenStream2| match sign {
            Sign::Pair => quote!(Self::#ident(__sign, #value)),
            Sign::Tuple => quote!(Self::#ident((__sign, #value))),
            Sign::None | Sign::Alone => quote!(Self::#ident(#value)),
        };
        let read_pattern = match sign {
            Sign::Pair => quote!(Self::#ident(_, __read)),
            _ => quote!(Self::#ident(__read)),
        };
        let body = match takes {
            None if sign == Sign::Alone => quote! {
                __arg.check_switch()?;
                #sign_of
                ::core::result::Result::Ok(::core::option::Option::Some(Self::#ident(__sign)))
            },
            None => quote! {
                __arg.check_switch()?;
                ::core::result::Result::Ok(::core::option::Option::Some(Self::#ident))
            },
            Some(ty) => {
                let ty = spanned.or(optional).unwrap_or(ty);
                let options = quote! {
                    ::winnow_args::token::ValueOptions {
                        negative_numbers: #negative_numbers,
                        hyphen_values: #hyphen_values,
                        require_equals: #require_equals,
                        keep_equals: #keep_equals,
                        detached_only: #detached_only,
                    }
                };
                let read_opt = if numeric_numbers {
                    quote!(read_value_signed_opt_with)
                } else {
                    quote!(read_value_opt_with)
                };
                let read_or = if numeric_numbers {
                    quote!(read_value_signed_or_with)
                } else {
                    quote!(read_value_or_with)
                };
                let read = if numeric_numbers {
                    quote!(read_value_signed_with)
                } else {
                    quote!(read_value_with)
                };
                let attached = spanned
                    .is_some()
                    .then(|| quote!(let __attached = __arg.has_attached_value(__input);));
                let value = wrap(
                    quote!(__arg.convert::<#ty>(__value)?),
                    quote!(__arg.offset()),
                    quote!(__attached),
                );
                let item = if optional.is_some() && require_equals && default_missing.is_none() {
                    let some = build(quote!(::core::option::Option::Some(#value)));
                    let none = build(quote!(::core::option::Option::None));
                    quote! {
                        if let ::core::option::Option::Some(__value) =
                            __arg.#read_opt(__input, #options)
                        {
                            #some
                        } else {
                            #none
                        }
                    }
                } else {
                    let read = match &default_missing {
                        Some(missing) => {
                            let bytes = LitByteStr::new(missing.as_bytes(), Span::call_site());
                            quote! {
                                __arg.#read_or(
                                    __input,
                                    #options,
                                    ::winnow_args::__private::BStr::new(#bytes),
                                )
                            }
                        }
                        None => quote!(__arg.#read(__input, #options)?),
                    };
                    let built = build(value);
                    quote! {{
                        let __value = #read;
                        #built
                    }}
                };
                quote! {
                    #attached
                    #sign_of
                    let __item = #item;
                    // Read here, so a value only printed is not dead code.
                    match &__item {
                        #read_pattern => {
                            let _ = __read;
                        }
                        #[allow(unreachable_patterns)]
                        _ => {}
                    }
                    ::core::result::Result::Ok(::core::option::Option::Some(__item))
                }
            }
        };
        let mut names = Vec::with_capacity(longs.len() + visible.len());
        names.extend(longs.iter().cloned());
        names.extend(visible.iter().cloned());
        if !names.is_empty() {
            let pattern = byte_patterns(&names);
            long_arms.push(quote!(#pattern => { #body }));
            if !two_dashes {
                single_dash.extend(names);
            }
        }
        if let Some(c) = short {
            if prefix {
                if !c.is_ascii() || takes.is_none() {
                    return Err(syn::Error::new(
                        variant.span(),
                        "`prefix` is for a value-taking variant with an ASCII `short` letter",
                    ));
                }
                prefixes.push(c as u8);
            }
            let letter = LitChar::new(c, Span::call_site());
            let takes_value = takes.is_some();
            letters.push(quote!(#letter => ::core::option::Option::Some(#takes_value),));
            short_arms.push(quote!(#letter => { #body }));
        }
        if let Some(c) = plus {
            let letter = LitChar::new(c, Span::call_site());
            plus_arms.push(quote!(#letter => { #body }));
        }
    }
    // `+x` variants, read only where the parent has `plus_options`.
    let has_plus = !plus_arms.is_empty();
    let plus_match = has_plus.then(|| {
        quote! {
            ::winnow_args::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                #(#plus_arms)*
                _ => ::core::result::Result::Ok(::core::option::Option::None),
            },
        }
    });
    let plus_const = has_plus.then(|| {
        quote!(
            const PLUS: bool = true;
        )
    });
    let has_positional = word.is_some();
    let word =
        word.unwrap_or_else(|| quote!(::core::result::Result::Ok(::core::option::Option::None)));
    let bundle = bundle.map(|body| {
        quote! {
            const BUNDLES: bool = true;

            fn from_bundle(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                #body
            }
        }
    });
    let unknown = unknown.map(|body| {
        quote! {
            fn from_unknown(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                #body
            }
        }
    });
    let is_long = matches_name(&single_dash);
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    if spec_on {
        spec::write_occurrence(input.ident.span(), &filed, &spec_rows)?;
    }
    Ok(quote! {
        #(#spec_checks)*
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Occurrence for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;

            const PREFIXES: &'static [u8] = &[#(#prefixes),*];

            const POSITIONAL: bool = #has_positional;

            #plus_const

            const ITEMS: &'static [::winnow_args::help::Item] = &[#(#help_items),*];

            fn from_arg<'__i>(
                __arg: &::winnow_args::Arg<'__i>,
                __input: &mut ::winnow_args::Argv<'__i>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                let _ = &__input;
                match __arg {
                    ::winnow_args::Arg::Long(__flag) => match __flag.name {
                        #(#long_arms)*
                        _ => ::core::result::Result::Ok(::core::option::Option::None),
                    },
                    ::winnow_args::Arg::Short(__flag) if !__flag.plus => match __flag.letter {
                        #(#short_arms)*
                        _ => ::core::result::Result::Ok(::core::option::Option::None),
                    },
                    #plus_match
                    _ => ::core::result::Result::Ok(::core::option::Option::None),
                }
            }

            fn from_word(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                let _ = __word;
                #word
            }

            fn is_long(__name: &[u8]) -> bool {
                #is_long
            }

            #unknown

            #bundle

            fn short(__letter: char) -> ::core::option::Option<bool> {
                match __letter {
                    #(#letters)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

/// An `Occurrence` variant's row in help: a flag by `short`, `longs` and the
/// shown `visible` names, or the positional when it has neither.
#[allow(clippy::too_many_arguments)]
fn occurrence_item(
    variant: &syn::Variant,
    short: Option<char>,
    plus: Option<char>,
    longs: &[String],
    visible: &[String],
    value_name: Option<&str>,
    value: Option<&Type>,
    require_equals: bool,
    optional_value: bool,
) -> syn::Result<TokenStream2> {
    let (doc, long_doc) = docs(&variant.attrs)?;
    let (help, long_help) = (text(&doc), text(&long_doc));
    // What the value's type says of it, when the variant holds one.
    let (choices, choice_help, hint) = match value {
        Some(ty) => (
            quote!(<#ty as ::winnow_args::FromArg>::CHOICES),
            choice_help_fn(&[], None, Some(ty)),
            quote!(<#ty as ::winnow_args::FromArg>::HINT),
        ),
        None => (
            quote!(&[]),
            quote!(::core::option::Option::None),
            quote!(::winnow_args::complete::Hint::Nothing),
        ),
    };
    let positional = short.is_none() && plus.is_none() && longs.is_empty();
    let short = opt_char(short);
    let plus = opt_char(plus);
    let long = opt_str(longs.first().map(String::as_str));
    let aliases = longs.iter().skip(1);
    let value_name = opt_str(value_name);
    Ok(quote!(::winnow_args::help::Item {
        short: #short,
        long: #long,
        aliases: &[#(#aliases),*],
        visible_aliases: &[#(#visible),*],
        negate: ::core::option::Option::None,
        value_names: &[],
        value_name: #value_name,
        help: #help,
        long_help: #long_help,
        heading: ::core::option::Option::None,
        hide: false,
        positional: #positional,
        required: false,
        multiple: #positional,
        trailing: false,
        stop_flags: false,
        default: ::core::option::Option::None,
        env: ::core::option::Option::None,
        choices: #choices,
        choice_help: #choice_help,
        hide_choices: false,
        choices_open: false,
        deprecated: ::core::option::Option::None,
        require_equals: #require_equals,
        global: false,
        more_shorts: &[],
        plus: #plus,
        optional_value: #optional_value,
        values: 1,
        more_values: false,
        hint: #hint,
        complete: ::core::option::Option::None,
        admonitions: &[],
        warning: "",
        no_flag: false,
        env_names: &[],
    }))
}

/// A help item's `choice_help`: `None` unless the field writes what a choice
/// means or its value's type describes its choices, and always without the
/// `help-text` feature, so most items cost no relocation. Else a function
/// asking the type, with the field's text as the default. With `declared`
/// choices, the type is asked about the one of that name, wherever it is in
/// the type's own list.
fn choice_help_fn(
    written: &[String],
    declared: Option<&[String]>,
    ty: Option<&Type>,
) -> TokenStream2 {
    let arms = written
        .iter()
        .enumerate()
        .filter(|(_, help)| !help.is_empty())
        .map(|(index, help)| {
            let help = text(help);
            quote!(#index => #help,)
        });
    let default = quote!(match __index { #(#arms)* _ => "" });
    let said = written.iter().any(|help| !help.is_empty());
    let help_text = quote!(::winnow_args::__private::HELP_TEXT);
    let ask = match (ty, declared) {
        (Some(ty), Some(declared)) => quote! {
            let __declared: &[&str] = &[#(#declared),*];
            let __choices = <#ty as ::winnow_args::FromArg>::CHOICES;
            match __choices.iter().position(|c| __declared.get(__index) == Some(c)) {
                ::core::option::Option::Some(__at) => {
                    <#ty as ::winnow_args::FromArg>::choice_help(__at, #default)
                }
                ::core::option::Option::None => #default,
            }
        },
        (Some(ty), None) => quote!(<#ty as ::winnow_args::FromArg>::choice_help(__index, #default)),
        (None, _) => default,
    };
    let describes = match ty {
        Some(ty) => quote!(<#ty as ::winnow_args::FromArg>::DESCRIBES_CHOICES),
        None => quote!(false),
    };
    quote! {
        if (#said && #help_text) || #describes {
            ::core::option::Option::Some(|__index: usize| { #ask })
        } else {
            ::core::option::Option::None
        }
    }
}

/// `spec = "Name"` among the options of a type, a field or a variant: the
/// name the documentation files the type under, or finds it under.
fn spec_name(attrs: &[syn::Attribute]) -> syn::Result<Option<String>> {
    let mut name = None;
    for attr in attrs.iter().filter(|a| is_ours(a)) {
        // The parser of each derive has already rejected what it does not know.
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("spec") {
                name = Some(lit_text(meta.value()?)?);
            } else if meta.input.peek(syn::Token![=]) {
                meta.value()?.parse::<syn::Expr>()?;
            } else if meta.input.peek(syn::token::Paren) {
                let _content;
                syn::parenthesized!(_content in meta.input);
                _content.parse::<TokenStream2>()?;
            }
            Ok(())
        });
    }
    let Some(name) = name else {
        return Ok(None);
    };
    let text = name.value();
    if text.is_empty() || text.contains(['/', '\\', ':', '.']) {
        return Err(syn::Error::new(
            name.span(),
            "`spec` is a name as a type's is: a file is named after it",
        ));
    }
    Ok(Some(text))
}

/// Reads past `spec = "Name"`, which [`spec_name`] reads.
fn skip_spec(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<bool> {
    if !meta.path.is_ident("spec") {
        return Ok(false);
    }
    lit_text(meta.value()?)?;
    Ok(true)
}

/// The name a derived type is filed under: its `spec`, or its own.
fn filed(input: &DeriveInput) -> syn::Result<String> {
    Ok(spec_name(&input.attrs)?.unwrap_or_else(|| input.ident.unraw().to_string()))
}

/// A type as it is written, `add::Opts`: its modules tell two types of one
/// name apart. `crate`, `self` and `super` are no module's name. `self` and
/// `super` are written as the modules they are, from `crate`; where those
/// are not known, as `crate` alone, which says the type is this crate's.
///
/// A bare name is the path its file's `use` brings it in by, when one does.
/// One the file neither declares nor brings in by name is `?::Opts`: it may
/// be any type of that name, or none the documentation knows.
fn type_path(ty: &Type) -> Option<String> {
    let Type::Path(path) = boxed(ty).unwrap_or(ty) else {
        return None;
    };
    if path.qself.is_some() {
        return None;
    }
    let mut names: Vec<String> = path
        .path
        .segments
        .iter()
        .map(|segment| segment.ident.unraw().to_string())
        .collect();
    if let [name] = &names[..] {
        match spec::origin(ty.span(), name) {
            spec::Origin::Here => {}
            spec::Origin::Imported(from) => names = from,
            spec::Origin::Unknown => names.insert(0, "?".to_owned()),
        }
    }
    let rooted = names
        .iter()
        .take_while(|name| matches!(name.as_str(), "crate" | "self" | "super"))
        .count();
    if rooted > 0 {
        let supers = names[..rooted]
            .iter()
            .filter(|name| *name == "super")
            .count();
        let relative = names[0] != "crate";
        let modules = relative.then(|| spec::above(supers)).flatten();
        let root = ["crate".to_owned()].into_iter();
        names.splice(..rooted, root.chain(modules.unwrap_or_default()));
    }
    (names.len() > usize::from(rooted > 0)).then(|| names.join("::"))
}

/// The name `ty` is looked for under: the one stated where it is referred
/// to, or its own.
fn spec_type(stated: Option<String>, ty: &Type) -> syn::Result<String> {
    stated.or_else(|| type_path(ty)).ok_or_else(|| {
        syn::Error::new(
            ty.span(),
            "this type needs a name when `WINNOW_ARGS_SPEC` is set: state it, as `spec = \"Name\"`",
        )
    })
}

/// A documentation build fails where a type is looked for under a name it is
/// not filed under, so that a page never describes another type of that name.
/// A generic type is not checked: a constant cannot name its parameters.
fn spec_filed(
    generics: &syn::Generics,
    kind: TokenStream2,
    ty: &Type,
    name: &str,
) -> Option<TokenStream2> {
    if !generics.params.is_empty() {
        return None;
    }
    let ty = boxed(ty).unwrap_or(ty);
    let name = name.strip_prefix("?::").unwrap_or(name);
    Some(quote::quote_spanned! {ty.span()=>
        const _: () = ::core::assert!(
            ::winnow_args::__private::filed_as(<#ty as ::winnow_args::#kind>::SPEC, #name),
            "the documentation does not find this type by this path: it is named through an alias or a re-export, its module goes by another name here, or it states a `spec`. State the name it is filed under, as `spec = \"Name\"`",
        );
    })
}

/// The type of a field's value, where its choices and completion hint are
/// looked for: none for a switch, a count, a subcommand, `keywords`, or a
/// value parsed by `from_str` or `parse_with`.
fn value_type(field: &Field) -> Option<&Type> {
    if !field.takes_value()
        || field.keywords
        || field.from_str
        || field.parse_with.is_some()
        || matches!(field.role, Role::Subcommand)
    {
        return None;
    }
    match &field.kind {
        Kind::Optional(ty) | Kind::Required(ty) | Kind::Many(ty) => Some(ty),
        Kind::Switch | Kind::Count(_) => None,
    }
}

/// The type of a field's value, where its choices are looked for: none when
/// the field states them.
fn choices_type(field: &Field) -> Option<&Type> {
    value_type(field).filter(|_| field.choices.is_none())
}

/// A documentation build fails where the choices a field states are not
/// those of its type, so that a list written twice cannot drift.
fn spec_check_stated(generics: &syn::Generics, field: &Field) -> Option<TokenStream2> {
    let stated = field.choices.as_ref()?;
    let ty = value_type(field).filter(|_| generics.params.is_empty())?;
    Some(quote::quote_spanned! {ty.span()=>
        const _: () = ::core::assert!(
            ::winnow_args::__private::stated_choices::<#ty>(&[#(#stated),*]),
            "the choices stated on this field are not those of its type, in number, spelling or order",
        );
    })
}

/// The name the value type's choices are looked for under: the field's
/// `spec`, or the type's own. Only a `ValueEnum` has a fragment under it.
/// The type the pages find a field's choices under, and what each means:
/// written for stated choices too, whose meaning the type may say.
fn choices_link(field: &Field) -> Option<String> {
    choices_name(field.spec.as_ref(), value_type(field)?)
}

fn choices_name(stated: Option<&String>, ty: &Type) -> Option<String> {
    stated.cloned().or_else(|| type_path(ty))
}

/// A documentation build fails where a value has choices its fragment cannot
/// name, so that a page never leaves them out. A generic type is not checked:
/// a constant cannot name its parameters.
fn spec_check(
    generics: &syn::Generics,
    ty: Option<&Type>,
    stated: Option<&String>,
) -> Option<TokenStream2> {
    let ty = ty.filter(|_| generics.params.is_empty())?;
    let name = choices_name(stated, ty)?;
    let name = name.strip_prefix("?::").unwrap_or(&name);
    Some(quote::quote_spanned! {ty.span()=>
        const _: () = ::core::assert!(
            ::winnow_args::__private::documented_choices::<#ty>(#name),
            "the documentation cannot find the choices of this value: its type is named through an alias or a re-export, states a `spec`, or implements `FromArg` by hand. State the name they are filed under, as `spec = \"Name\"`, or the choices, as `choices(\"a\", \"b\")`",
        );
    })
}

fn spec_item(field: &Field) -> syn::Result<spec::ItemDoc> {
    let longs = field.longs();
    let keywords = if field.keywords {
        match &field.kind {
            Kind::Required(ty) => Some(spec_type(field.spec.clone(), ty)?),
            _ => {
                return Err(syn::Error::new(
                    field.ident.span(),
                    "`keywords` needs a named type",
                ));
            }
        }
    } else {
        None
    };
    let required = (matches!(field.kind, Kind::Required(_))
        && field.defaults.is_empty()
        && field.default_fn.is_none()
        && field.env.is_none()
        && field.default_from.is_none()
        && !field.keywords)
        || field.required;
    Ok(spec::ItemDoc {
        short: field.short(),
        more_shorts: field.short_aliases.clone(),
        plus: field.plus,
        long: longs.first().map(|name| (*name).to_owned()),
        aliases: longs
            .iter()
            .skip(1)
            .map(|name| (*name).to_owned())
            .collect(),
        visible_aliases: field.visible_aliases.clone(),
        value_names: field.value_names.clone(),
        negate: field.negate.clone(),
        value_name: if field.is_positional() {
            Some(field.display())
        } else {
            field.value_name.clone()
        },
        help: field.help.clone(),
        long_help: field.long_help.clone(),
        heading: field.heading.clone(),
        surface: field.surface.clone(),
        available_if: field.available_if.clone(),
        hide: field.hide,
        positional: field.is_positional(),
        required,
        multiple: field.multiple(),
        trailing: field.double_dash() == DoubleDash::Required,
        default: field.shown_default(),
        env: field.shown_env().map(str::to_owned),
        choices: field.choices.clone().unwrap_or_default(),
        choice_help: field.choice_help.clone(),
        hide_choices: field.hide_choices,
        choices_open: field.choices_open,
        env_fallback: field.env_fallback.clone(),
        deprecated_env: field.deprecated_env.clone(),
        deprecated: field.deprecation.as_ref().map(DeprecationDoc::spec),
        no_flag: field.no_flag,
        choices_ty: if field.arg_group.is_some() {
            None
        } else {
            choices_link(field)
        },
        require_equals: field.require_equals,
        global: field.is_global(),
        optional_value: field.optional_value(),
        values: field.values,
        more_values: field.values_max.is_some(),
        two_dashes: field.two_dashes,
        prefix: field.prefix,
        stop_flags: field.stop_flags,
        keywords,
        admonitions: field
            .admonitions
            .iter()
            .map(|(kind, said)| [kind.name().to_owned(), said.page("")])
            .filter(|[_, text]| !text.is_empty())
            .collect(),
        effect: field.effect.clone(),
    })
}

fn occurrence_spec(variant: &syn::Variant, mut item: spec::ItemDoc) -> syn::Result<spec::ItemDoc> {
    let (help, long_help) = docs(&variant.attrs)?;
    item.help = help;
    item.long_help = long_help;
    item.positional = item.short.is_none() && item.long.is_none();
    item.multiple = item.positional;
    Ok(item)
}

/// `FromArg` as one `match` on the value's bytes.
fn expand_value_enum(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "`ValueEnum` can only be derived for enums",
        ));
    };
    let case = rename_all(input, None)?;
    let ignore_case = input.attrs.iter().filter(|a| is_ours(a)).any(|attr| {
        let mut found = false;
        // `rename_all` has already accepted every option; this one is a flag.
        let _ = attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("ignore_case") {
                found = true;
            } else if meta.input.peek(syn::Token![=]) {
                meta.value()?.parse::<syn::Expr>()?;
            }
            Ok(())
        });
        found
    });
    let mut folded: Vec<(String, &Ident)> = Vec::new();
    let mut fold_arms = Vec::new();
    let mut longest = 0;
    let mut names: Vec<(String, &Ident)> = Vec::new();
    let mut arms = Vec::new();
    let mut visible = Vec::new();
    let spec_on = spec::enabled();
    let filed = filed(input)?;
    let identity = spec::identity(input.ident.span(), &filed);
    let mut spec_choices = Vec::new();
    let mut spec_choice_help = Vec::new();
    let mut visible_help: Vec<Option<TokenStream2>> = Vec::new();
    let mut variants = Vec::new();
    let mut name_arms = Vec::new();
    let mut help_of = Vec::new();
    for variant in &data.variants {
        if !matches!(variant.fields, Fields::Unit) {
            return Err(syn::Error::new(
                variant.span(),
                "a `ValueEnum` variant holds no data",
            ));
        }
        let Variant {
            names: spellings,
            hide,
            about: doc,
            about_constant,
            deprecation,
            ..
        } = variant_names(variant, &mut names, case)?;
        if deprecation.is_some() {
            return Err(syn::Error::new(
                variant.span(),
                "`deprecated` is for a flag, a positional or a subcommand, not a value",
            ));
        }
        let name = LitStr::new(&spellings[0], Span::call_site());
        if !hide {
            if spec_on {
                spec_choices.push(spellings[0].clone());
                spec_choice_help.push(doc.clone());
            }
            visible.push(name);
            visible_help.push(match &about_constant {
                Some(c) => Some(quote!(::winnow_args::__text!(@expr #c))),
                None => (!doc.is_empty()).then(|| text(&doc)),
            });
        }
        let pattern = byte_patterns(&spellings);
        let ident = &variant.ident;
        if ignore_case {
            let mut lower: Vec<String> = Vec::new();
            for spelling in &spellings {
                let spelling = spelling.to_ascii_lowercase();
                longest = longest.max(spelling.len());
                if let Some((_, other)) = folded.iter().find(|(seen, _)| *seen == spelling) {
                    if *other != ident {
                        return Err(syn::Error::new(
                            variant.span(),
                            format!("`{spelling}` is also `{other}`'s, ignoring case"),
                        ));
                    }
                } else {
                    folded.push((spelling.clone(), ident));
                    lower.push(spelling);
                }
            }
            if !lower.is_empty() {
                let pattern = byte_patterns(&lower);
                fold_arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
            }
        }
        arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
        let enum_name = &input.ident;
        variants.push(quote!(#enum_name::#ident));
        name_arms.push(quote!(Self::#ident => &[#(#spellings),*],));
        let about = match &about_constant {
            Some(c) => quote!(::winnow_args::__text!(@expr #c)),
            None => text(&doc),
        };
        help_of.push(quote!(Self::#ident => #about,));
    }
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();
    if spec_on {
        if spec_choice_help.iter().all(String::is_empty) {
            spec_choice_help.clear();
        }
        spec::write_choices(input.ident.span(), &filed, &spec_choices, &spec_choice_help)?;
    }
    // A variant that says nothing answers the field's default.
    let describes = visible_help.iter().any(Option::is_some);
    let help_arms = visible_help
        .iter()
        .enumerate()
        .filter_map(|(index, help)| help.as_ref().map(|help| quote!(#index => #help,)));
    // The field's text, when it writes one, wins.
    let choice_help = describes.then(|| {
        quote! {
            const DESCRIBES_CHOICES: bool = ::winnow_args::__private::HELP_TEXT;

            fn choice_help(__index: usize, __default: &'static str) -> &'static str {
                if !__default.is_empty() {
                    return __default;
                }
                match __index {
                    #(#help_arms)*
                    _ => __default,
                }
            }
        }
    });
    // What the exact match missed: the value in lowercase, on the stack.
    let miss = if ignore_case {
        quote! {{
            let mut __buffer = [0u8; #longest];
            match __buffer.get_mut(..__value.len()) {
                ::core::option::Option::Some(__lower) => {
                    __lower.copy_from_slice(&**__value);
                    __lower.make_ascii_lowercase();
                    match &*__lower {
                        #(#fold_arms)*
                        _ => ::core::result::Result::Err(::std::boxed::Box::new(
                            ::winnow_args::ChoiceError { choices: Self::CHOICES },
                        )),
                    }
                }
                ::core::option::Option::None => ::core::result::Result::Err(::std::boxed::Box::new(
                    ::winnow_args::ChoiceError { choices: Self::CHOICES },
                )),
            }
        }}
    } else {
        quote! {
            ::core::result::Result::Err(::std::boxed::Box::new(
                ::winnow_args::ChoiceError { choices: Self::CHOICES },
            ))
        }
    };
    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::winnow_args::FromArg for #name #ty_generics #where_clause {
            const CHOICES: &'static [&'static str] = &[#(#visible),*];
            #choice_help
            const SPEC: &'static str = #identity;

            fn from_arg(
                __value: &::winnow_args::__private::BStr,
            ) -> ::core::result::Result<Self, ::winnow_args::__private::BoxError> {
                match &**__value {
                    #(#arms)*
                    _ => #miss,
                }
            }
        }

        // Naming a deprecated variant is the enum's own business.
        #[automatically_derived]
        #[allow(deprecated)]
        impl #impl_generics ::winnow_args::ValueEnum for #name #ty_generics #where_clause {
            fn variants() -> &'static [Self] {
                const VARIANTS: &[#name] = &[#(#variants),*];
                VARIANTS
            }

            fn names(&self) -> &'static [&'static str] {
                // By value, so an enum with no variants matches nothing.
                match *self {
                    #(#name_arms)*
                }
            }

            fn help(&self) -> &'static str {
                match *self {
                    #(#help_of)*
                }
            }
        }
    })
}

/// Help prose, left out of binaries built without winnow-args' `help-text`.
fn text(prose: &str) -> TokenStream2 {
    if prose.is_empty() {
        quote!("")
    } else {
        quote!(::winnow_args::__text!(#prose))
    }
}

/// A variant's spellings and help.
struct Variant {
    /// `name` (or kebab-case) first, then shown aliases, then hidden ones.
    names: Vec<String>,
    /// How many of `names` after the first are shown in help.
    shown: usize,
    hide: bool,
    /// What the pages say, the doc comment's first paragraph for a constant.
    about: String,
    /// `help = EXPR`: what help shows instead, short and long.
    about_constant: Option<TokenStream2>,
    /// Who this subcommand is for, as the program's own name for it.
    surface: Option<String>,
    /// Conditions under which this subcommand is available.
    available_if: Vec<String>,
    /// A subcommand that is deprecated.
    deprecation: Option<DeprecationDoc>,
}

/// How a variant's name is spelled when it gives none: an enum's
/// `#[arg(rename_all = "…")]`.
#[derive(Clone, Copy)]
enum Case {
    /// `DryRun` → `dry-run` (the default).
    Kebab,
    /// `DryRun` → `dryrun`.
    Lower,
    /// `DryRun` → `DRYRUN`.
    Upper,
    /// `DryRun` → `dry_run`.
    Snake,
    /// `DryRun` → `DryRun`.
    Verbatim,
}

impl Case {
    fn apply(self, ident: &str) -> String {
        let ident = ident.trim_start_matches("r#");
        match self {
            Case::Kebab => kebab_case(ident),
            Case::Lower => ident.to_lowercase(),
            Case::Upper => ident.to_uppercase(),
            Case::Snake => kebab_case(ident).replace('-', "_"),
            Case::Verbatim => ident.to_owned(),
        }
    }
}

/// How a `Subcommand` enum runs the command it holds: `#[arg(run)]` or
/// `#[arg(run_async)]`.
#[derive(Clone, Copy, PartialEq)]
enum Runs {
    Sync,
    Async,
}

/// A `Subcommand` enum's own options, besides `rename_all`.
#[derive(Default)]
struct EnumOptions {
    runs: Option<Runs>,
    /// Run under a variant's name, the program is that subcommand.
    multicall: bool,
}

/// An enum's `#[arg(rename_all = "…")]`, kebab-case if absent, and for a
/// `Subcommand` its other options.
fn rename_all(input: &DeriveInput, options: Option<&mut EnumOptions>) -> syn::Result<Case> {
    let mut case = Case::Kebab;
    let mut found = None;
    let mut multicall = false;
    let may_run = options.is_some();
    for attr in input.attrs.iter().filter(|a| is_ours(a)) {
        attr.parse_nested_meta(|meta| {
            if skip_spec(&meta)? || (may_run && meta.path.is_ident("verbatim_doc_comment")) {
                return Ok(());
            }
            if !may_run && meta.path.is_ident("ignore_case") {
                return Ok(());
            }
            if may_run && meta.path.is_ident("multicall") {
                multicall = true;
                return Ok(());
            }
            let run = match () {
                () if meta.path.is_ident("run") => Some(Runs::Sync),
                () if meta.path.is_ident("run_async") => Some(Runs::Async),
                () => None,
            };
            if let (Some(run), true) = (run, may_run) {
                if found.replace(run).is_some() {
                    return Err(meta.error("`run` or `run_async`, once"));
                }
                return Ok(());
            }
            if !meta.path.is_ident("rename_all") {
                return Err(meta.error(match may_run {
                    true => "expected `rename_all`, `run`, `run_async`, `multicall` or `spec`",
                    false => "expected `rename_all`, `ignore_case` or `spec`",
                }));
            }
            let lit = lit_text(meta.value()?)?;
            case = match lit.value().as_str() {
                "kebab-case" => Case::Kebab,
                "lowercase" => Case::Lower,
                "UPPERCASE" => Case::Upper,
                "snake_case" => Case::Snake,
                "verbatim" => Case::Verbatim,
                _ => {
                    return Err(syn::Error::new(
                        lit.span(),
                        "expected \"kebab-case\", \"lowercase\", \"UPPERCASE\", \"snake_case\" or \"verbatim\"",
                    ));
                }
            };
            Ok(())
        })?;
    }
    if let Some(options) = options {
        options.runs = found;
        options.multicall = multicall;
    }
    Ok(case)
}

/// A variant's spellings, checked against `seen` for duplicates, and its help.
fn variant_names<'a>(
    variant: &'a syn::Variant,
    seen: &mut Vec<(String, &'a Ident)>,
    case: Case,
) -> syn::Result<Variant> {
    let holds_type = !matches!(variant.fields, Fields::Unit);
    let (mut name, mut alias, mut hidden, mut hide) = (None, Vec::new(), Vec::new(), false);
    let mut help: Option<String> = None;
    let mut about_constant = None;
    // A variant with named fields sends its options to the struct built from
    // them; reading them here too would double the conditions on its command.
    let mut surface = None;
    let mut available_if = Vec::new();
    let mut deprecation = None;
    for attr in variant.attrs.iter().filter(|a| is_ours(a)) {
        attr.parse_nested_meta(|meta| {
            if DeprecationDoc::option(&meta, &mut deprecation)? {
            } else if meta.path.is_ident("name") {
                name = Some(lit_text(meta.value()?)?.value());
            } else if meta.path.is_ident("alias") {
                alias.extend(aliases(&meta)?);
            } else if meta.path.is_ident("alias_hidden") {
                hidden.extend(aliases(&meta)?);
            } else if meta.path.is_ident("hide") {
                hide = true;
            } else if meta.path.is_ident("help") {
                match const_text(meta.value()?)? {
                    (_, Some(text)) => help = Some(text),
                    (constant, None) => about_constant = Some(constant),
                }
            } else if meta.path.is_ident("long_help") {
                // The listing shows one line; the subcommand's own help has the rest.
                lit_text(meta.value()?)?;
            } else if meta.path.is_ident("surface") && !matches!(variant.fields, Fields::Named(_)) {
                surface = Some(lit_text(meta.value()?)?.value());
            } else if meta.path.is_ident("available_if")
                && !matches!(variant.fields, Fields::Named(_))
            {
                available_if.extend(aliases(&meta)?);
            } else if meta.path.is_ident("verbatim_doc_comment") && !holds_type {
            } else if skip_spec(&meta)? {
                if !holds_type {
                    return Err(meta
                        .error("`spec` names the type a variant holds, and this one holds none"));
                }
            } else if matches!(variant.fields, Fields::Named(_)) {
                // An option of the command its fields make, checked as a
                // struct's are.
                if meta.input.peek(syn::Token![=]) {
                    meta.value()?.parse::<syn::Expr>()?;
                } else if meta.input.peek(syn::token::Paren) {
                    let content;
                    syn::parenthesized!(content in meta.input);
                    content.parse::<TokenStream2>()?;
                }
            } else {
                return Err(meta.error(
                    "expected `name`, `alias`, `alias_hidden`, `hide`, `help`, `long_help`, `surface`, \
                     `available_if` or `deprecated`; a command's options, such as `validate` or `env(…)`, go on \
                     a variant with fields or on the struct it holds",
                ));
            }
            Ok(())
        })?;
    }
    let ident = &variant.ident;
    let shown = alias.len();
    let names: Vec<String> =
        std::iter::once(name.unwrap_or_else(|| case.apply(&ident.to_string())))
            .chain(alias)
            .chain(hidden)
            .collect();
    for spelling in &names {
        if let Some((_, other)) = seen.iter().find(|(n, _)| n == spelling) {
            return Err(syn::Error::new(
                ident.span(),
                format!("`{spelling}` is already used by `{other}`"),
            ));
        }
        seen.push((spelling.clone(), ident));
    }
    let about = match help {
        Some(h) => h
            .split("\n\n")
            .next()
            .unwrap_or_default()
            .replace('\n', " "),
        None => docs(&variant.attrs)?.0,
    };
    Ok(Variant {
        names,
        shown,
        hide,
        deprecation,
        about,
        about_constant,
        surface,
        available_if,
    })
}

/// A doc comment as help: its first paragraph, and the whole of it. Each
/// paragraph is one line, so help wraps it to the terminal rather than to the
/// source; an indented line is kept as written, and every line is with
/// `verbatim_doc_comment`.
fn docs(attrs: &[syn::Attribute]) -> syn::Result<(String, String)> {
    let verbatim = has_option(attrs, "verbatim_doc_comment");
    let mut text = Vec::new();
    for attr in attrs.iter().filter(|a| a.path().is_ident("doc")) {
        if let syn::Meta::NameValue(nv) = &attr.meta {
            text.extend(doc_text(&nv.value)?);
        }
    }
    let lines = text.into_iter().map(|line| {
        line.strip_prefix(' ')
            .unwrap_or(&line)
            .trim_end()
            .to_owned()
    });
    let mut long = String::new();
    let mut joins = false;
    for line in lines {
        let kept = verbatim || line.starts_with([' ', '\t']);
        if joins && !kept && !line.is_empty() {
            long.push(' ');
        } else if !long.is_empty() {
            long.push('\n');
        }
        long.push_str(&line);
        joins = !kept && !line.is_empty();
    }
    let long = long.trim().to_owned();
    let short = long
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .replace('\n', " ");
    Ok((short, long))
}

/// `error`, said with `message` in place of its default one when there is one.
fn worded(error: TokenStream2, message: Option<&str>) -> TokenStream2 {
    match message {
        Some(message) => quote!(__wa::worded(#error, #message)),
        None => error,
    }
}

/// `Some("s")` or `None`, spelled out.
fn opt_str(s: Option<&str>) -> TokenStream2 {
    match s {
        Some(s) => quote!(::core::option::Option::Some(#s)),
        None => quote!(::core::option::Option::None),
    }
}

/// `Some('c')` or `None`, spelled out.
fn opt_char(c: Option<char>) -> TokenStream2 {
    match c {
        Some(c) => quote!(::core::option::Option::Some(#c)),
        None => quote!(::core::option::Option::None),
    }
}

/// `b"a" | b"b"`.
fn byte_patterns<S: AsRef<str>>(names: &[S]) -> TokenStream2 {
    let literals = names
        .iter()
        .map(|n| LitByteStr::new(n.as_ref().as_bytes(), Span::call_site()));
    quote!(#(#literals)|*)
}

/// Whether `__name` is one of `names`: `matches!(__name, b"a" | b"b")`.
fn matches_name(names: &[String]) -> TokenStream2 {
    if names.is_empty() {
        quote!(false)
    } else {
        let names = byte_patterns(names);
        quote!(matches!(__name, #names))
    }
}

/// `alias = "x"` or `alias("x", "y")`.
fn aliases(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Vec<String>> {
    if meta.input.peek(syn::Token![=]) {
        return Ok(vec![lit_text(meta.value()?)?.value()]);
    }
    let content;
    syn::parenthesized!(content in meta.input);
    let names = syn::punctuated::Punctuated::<LitStr, syn::Token![,]>::parse_terminated_with(
        &content, lit_text,
    )?;
    Ok(names.iter().map(LitStr::value).collect())
}

/// `unknown_env(prefix = "MOQ_", check = judge)`.
fn unknown_env(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<(String, Option<syn::Expr>)> {
    let mut prefix: Option<LitStr> = None;
    let mut check: Option<syn::Expr> = None;
    meta.parse_nested_meta(|inner| {
        if inner.path.is_ident("prefix") {
            prefix = Some(lit_text(inner.value()?)?);
        } else if inner.path.is_ident("check") {
            check = Some(inner.value()?.parse()?);
        } else {
            return Err(inner.error("expected `prefix = \"…\"` or `check = …`"));
        }
        Ok(())
    })?;
    let Some(prefix) = prefix else {
        return Err(meta.error("`unknown_env` needs a `prefix = \"…\"`"));
    };
    if prefix.value().is_empty() {
        return Err(syn::Error::new(
            prefix.span(),
            "an empty prefix would refuse every variable",
        ));
    }
    Ok((prefix.value(), check))
}

/// `short_alias = 'x'` or `short_alias('x', 'y')`.
fn letters(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Vec<char>> {
    if meta.input.peek(syn::Token![=]) {
        return Ok(vec![meta.value()?.parse::<LitChar>()?.value()]);
    }
    let content;
    syn::parenthesized!(content in meta.input);
    let letters =
        syn::punctuated::Punctuated::<LitChar, syn::Token![,]>::parse_terminated(&content)?;
    if letters.is_empty() {
        return Err(syn::Error::new(
            content.span(),
            "`short_alias()` names no letter",
        ));
    }
    Ok(letters.iter().map(LitChar::value).collect())
}

/// Marks a selector written `global("--flag")`: it names an ancestor's global
/// flag, resolved at runtime, not a field of this struct.
const GLOBAL_MARK: char = '\u{0}';

/// `key("a", "b", message = "…")` or `key = "a"`: each selector, with the
/// message said in place of the default one, `{0}` this field and `{1}` the other.
fn related(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<Vec<(String, Option<String>)>> {
    if meta.input.peek(syn::Token![=]) {
        return Ok(vec![(lit_text(meta.value()?)?.value(), None)]);
    }
    let content;
    syn::parenthesized!(content in meta.input);
    let (mut names, mut message) = (Vec::new(), None);
    while !content.is_empty() {
        if !(content.peek(Ident) && !content.peek2(syn::Token![!])) {
            names.push(lit_text(&content)?.value());
        } else {
            let key = content.parse::<Ident>()?;
            if key == "global" && content.peek(syn::token::Paren) {
                let inner;
                syn::parenthesized!(inner in content);
                let lit = lit_text(&inner)?;
                names.push(format!("{GLOBAL_MARK}{}", lit.value()));
            } else if key != "message" {
                return Err(syn::Error::new(
                    key.span(),
                    "expected a selector, `global(\"--flag\")`, or `message`",
                ));
            } else {
                content.parse::<syn::Token![=]>()?;
                message = Some(lit_text(&content)?.value());
            }
        }
        if !content.is_empty() {
            content.parse::<syn::Token![,]>()?;
        }
    }
    Ok(names
        .into_iter()
        .map(|name| (name, message.clone()))
        .collect())
}

/// `DryRun` → `dry-run`.
fn kebab_case(ident: &str) -> String {
    let mut out = String::new();
    for (i, c) in ident.trim_start_matches("r#").chars().enumerate() {
        if c.is_uppercase() {
            if i > 0 {
                out.push('-');
            }
            out.extend(c.to_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

/// An attribute for these derives: `#[arg(…)]`, or `#[winnow_args(…)]` where
/// another derive claims `arg`.
fn is_ours(attr: &syn::Attribute) -> bool {
    attr.path().is_ident("arg") || attr.path().is_ident("winnow_args")
}

/// How an `Occurrence` variant whose `plus` equals its `short` holds the sign
/// of `-x` (`true`) and `+x` (`false`).
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    /// It has no `plus` of its `short`'s letter.
    None,
    /// `V(bool)`.
    Alone,
    /// `V(bool, T)`.
    Pair,
    /// `V((bool, T))`.
    Tuple,
}

/// `T` of a `(bool, T)` tuple: the sign and the value of a `Vec<(bool, T)>`.
fn signed(ty: &Type) -> Option<Type> {
    let Type::Tuple(tuple) = ty else {
        return None;
    };
    let mut elems = tuple.elems.iter();
    match (elems.next(), elems.next(), elems.next()) {
        (Some(sign), Some(value), None) if is_bool(sign) => Some(value.clone()),
        _ => None,
    }
}

/// Whether `ty` is `u8`, which a `Vec` of makes `Vec<u8>`, a value of its own.
fn is_bytes(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == "u8" && s.arguments.is_none())
}

/// Whether `ty` is `bool`.
fn is_bool(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == "bool" && s.arguments.is_none())
}

/// Whether a field is `#[arg(sequence)]`: occurrences of an `Occurrence` enum.
fn is_sequence(f: &syn::Field) -> bool {
    has_flag(f, "sequence")
}

/// Whether a field is `#[arg(flatten)]`: another struct's flags, parsed as ours.
fn is_flatten(f: &syn::Field) -> bool {
    has_flag(f, "flatten")
}

/// Whether a field is `#[arg(unknown)]`: the flags no one declared, whole.
fn is_unknown(f: &syn::Field) -> bool {
    has_flag(f, "unknown") && !is_sequence(f)
}

/// A compile error when `ty` sets `unknown_env`: only the parsed struct's
/// policies run, its own and its flattened structs', so a subcommand's would
/// be dropped.
/// A `const _` is checked by `cargo check` too, but cannot name `generics`:
/// a type that does is checked when the parse is built.
fn no_unknown_env(ty: &Type, role: &str, generics: &syn::Generics) -> TokenStream2 {
    let message = format!(
        "{role} sets `unknown_env`, which only the struct that is parsed may: \
         move it to that struct"
    );
    let check = quote::quote_spanned! {ty.span()=>
        ::core::assert!(
            <#ty as ::winnow_args::Args>::HELP.unknown_env.is_empty(),
            #message,
        )
    };
    if mentions_generics(ty.to_token_stream(), generics) {
        quote!(const { #check };)
    } else {
        quote!(const _: () = #check;)
    }
}

/// Whether `tokens` name one of `generics`' parameters.
fn mentions_generics(tokens: TokenStream2, generics: &syn::Generics) -> bool {
    tokens.into_iter().any(|token| match token {
        proc_macro2::TokenTree::Ident(ident) => generics.params.iter().any(|param| match param {
            syn::GenericParam::Type(param) => param.ident == ident,
            syn::GenericParam::Const(param) => param.ident == ident,
            syn::GenericParam::Lifetime(_) => false,
        }),
        proc_macro2::TokenTree::Group(group) => mentions_generics(group.stream(), generics),
        _ => false,
    })
}

/// Whether a field is `#[arg(unknown_env)]`: the variables under the struct's
/// `unknown_env` prefix that nothing reads, filled after the parse.
fn is_unknown_env(f: &syn::Field) -> bool {
    has_flag(f, "unknown_env")
}

/// Whether a field is `#[arg(skip)]`: left at its default, not parsed.
fn is_skipped(f: &syn::Field) -> bool {
    has_flag(f, "skip")
}

/// Whether one of the field's attributes is the bare word `name`.
fn has_flag(f: &syn::Field, name: &str) -> bool {
    has_option(&f.attrs, name)
}

/// Whether one of `attrs` is `#[arg(name)]`, among other options.
fn has_option(attrs: &[syn::Attribute], name: &str) -> bool {
    attrs.iter().filter(|a| is_ours(a)).any(|a| {
        let mut found = false;
        let _ = a.parse_nested_meta(|meta| {
            if meta.path.is_ident(name) {
                found = true;
            } else if meta.input.peek(syn::Token![=]) {
                meta.value()?.parse::<syn::Expr>()?;
            } else if meta.input.peek(syn::token::Paren) {
                let _content;
                syn::parenthesized!(_content in meta.input);
            }
            Ok(())
        });
        found
    })
}

/// A `skip`, `flatten`, `sequence`, `unknown` or `unknown_env` field takes no
/// other option (`sequence, unknown` aside): none of them would be read.
fn role_alone(f: &syn::Field) -> syn::Result<()> {
    let role = ["skip", "flatten", "sequence", "unknown", "unknown_env"]
        .into_iter()
        .find(|role| has_flag(f, role));
    let Some(role) = role else {
        return Ok(());
    };
    for attr in f.attrs.iter().filter(|a| is_ours(a)) {
        attr.parse_nested_meta(|meta| {
            let alone =
                meta.path.is_ident(role) || (role == "sequence" && meta.path.is_ident("unknown"));
            // The name the documentation finds a flattened struct or a
            // sequence enum under.
            let named = matches!(role, "flatten" | "sequence") && skip_spec(&meta)?;
            if alone || named {
                Ok(())
            } else {
                Err(meta.error(format!("a `{role}` field takes no other `arg` options")))
            }
        })?;
    }
    Ok(())
}

/// `T` in `Box<T>`.
fn boxed(ty: &Type) -> Option<&Type> {
    let last = last_segment(ty)?;
    if last.ident == "Box" {
        inner(last)
    } else {
        None
    }
}

enum Kind {
    /// `bool`: present or not.
    Switch,
    /// `#[arg(count)]` on an integer: how many times it was given.
    Count(Type),
    /// `Option<T>`: one value, may be absent.
    Optional(Type),
    /// `T`: one value, required.
    Required(Type),
    /// `Vec<T>`: a repeatable flag's values, or every remaining word.
    Many(Type),
}

/// How a field holds what its `Kind` reads, where its type wraps it once more.
#[derive(Clone, Copy, PartialEq)]
enum Shape {
    /// As the `Kind` says.
    Plain,
    /// `Option<Option<T>>`, an `Optional(T)`: `Some(None)` for a bare flag.
    MaybeValue,
    /// `Option<Vec<T>>`, a `Many(T)`: `None` where no value was given.
    OptionalVec,
    /// `Vec<Vec<T>>`, a `Many(T)`: the values of each occurrence, apart.
    Grouped,
    /// `Vec<Option<T>>`, a `Many(T)`: each occurrence's value, `None` for a
    /// bare flag.
    Each,
    /// `Vec<(bool, T)>`, a `Many(T)` with `plus` equal to `short`: `true` and
    /// the value for each `-c`, `false` and the value for each `+c`, in order.
    Signed,
}

enum Role {
    Flag {
        short: Option<char>,
        long: Option<String>,
        /// More long names, matched like `long`.
        aliases: Vec<String>,
        /// Also accepted after a subcommand word, at any depth.
        global: bool,
    },
    Positional {
        name: String,
        double_dash: DoubleDash,
    },
    Subcommand,
}

/// A positional's relation to `--`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DoubleDash {
    /// Words fill it on either side of `--`.
    Optional,
    /// Only words after `--` fill it, and they all do.
    Required,
    /// Once it has a value, flags stop as if `--` had been typed.
    Automatic,
    /// A `--` reaching it is one of its values, and stops nothing.
    Preserve,
}

struct Field {
    ident: Ident,
    /// `no_flag`: read from `env` only, no word sets it.
    no_flag: bool,
    /// The name the documentation finds the field's type under, when it is
    /// not the type's own.
    spec: Option<String>,
    kind: Kind,
    role: Role,
    /// Splits each value of a `Vec` field.
    delimiter: Option<u8>,
    /// The only values accepted, checked before conversion.
    choices: Option<Vec<String>>,
    /// What each of `choices` means: `choices("fast" = "…")`. Empty when
    /// none is said, else as long as `choices`.
    choice_help: Vec<String>,
    /// `hide_choices`: help and the pages leave the choices out.
    hide_choices: bool,
    /// `choices_strict = false`: the choices are suggestions, any value is
    /// accepted.
    choices_open: bool,
    /// `help = EXPR`, not a literal: the `&'static str` help shows in place
    /// of the doc comment, which the pages keep.
    help_expr: Option<TokenStream2>,
    /// `long_help = EXPR`: the long help's, as `help_expr` is both.
    long_help_expr: Option<TokenStream2>,
    /// Giving it records a warning, and help marks it.
    deprecation: Option<DeprecationDoc>,
    /// More variables after `env`, read in order.
    env_fallback: Vec<String>,
    /// Old names of the variable, read last; a value from one records a
    /// warning naming `env`.
    deprecated_env: Vec<String>,
    /// Environment variable consulted when the command line gave nothing.
    env: Option<String>,
    /// Value used when neither the command line nor the environment did.
    /// `default`, once, or once a value for a `Vec`.
    defaults: Vec<String>,
    /// Selectors that may not be supplied together with this field, each with
    /// the message said in place of the default one.
    conflicts: Vec<(String, Option<String>)>,
    /// Selectors this field replaces, and that replace it: the last one given wins.
    overrides: Vec<String>,
    /// What the flag given twice does, where the field says.
    override_self: Option<OverrideSelf>,
    /// Selectors that must have a value when this field is supplied, each with
    /// the message said in place of the default one.
    requires: Vec<(String, Option<String>)>,
    /// Must end up with a value (for `Option` and `Vec` fields).
    required: bool,
    /// Required unless one of these selectors has a value.
    required_unless: Vec<String>,
    /// Required unless every one of these has a value.
    required_unless_all: Vec<String>,
    /// Required when a field was given, or given this value.
    required_ifs: Vec<(String, Option<String>)>,
    /// Required when every one of these holds.
    required_if_all: Vec<(String, Option<String>)>,
    /// When this field has the value, the field named needs one.
    requires_ifs: Vec<(String, String)>,
    /// Given only alone.
    exclusive: bool,
    /// The struct-level group this field belongs to.
    group: Option<String>,
    /// `#[arg(arg_group)]`: the field holds an enum deriving `ArgGroup`, whose
    /// variants are this group's member flags; the type is the enum's.
    arg_group: Option<Type>,
    /// The value of a flag given without one.
    default_missing: Option<String>,
    /// Help: first paragraph, whole text, section, hidden.
    help: String,
    long_help: String,
    heading: Option<String>,
    /// The audience this flag or positional is for.
    surface: Option<String>,
    /// Conditions under which it is available.
    available_if: Vec<String>,
    hide: bool,
    /// A flag's value placeholder.
    value_name: Option<String>,
    /// What the value is, for a shell that completes it: a variant of `Hint`.
    /// Unstated, it is what the value's type says.
    hint: Option<syn::Ident>,
    /// The function a shell's completion of the value asks.
    complete: Option<syn::Path>,
    /// What to know before using it, shown by `--help`.
    /// Its `note`s and `warning`s, in the order given.
    admonitions: Vec<(Admonition, Said)>,
    /// Help and the pages leave the default out.
    hide_default_value: bool,
    /// Help and the pages leave the environment variable out.
    hide_env: bool,
    /// Where help lists it among the fields; otherwise its declaration's place.
    display_order: Option<usize>,
    /// The value is parsed with its type's `FromStr`.
    from_str: bool,
    /// The value is parsed by this function of its text.
    parse_with: Option<syn::Expr>,
    /// What giving it does, for the documentation: `read`, `write` or
    /// `destructive`.
    effect: Option<String>,
    /// A negative number is a value: a flag's detached value, or a positional's word.
    negative_numbers: bool,
    /// A signed number is a value: a flag's detached value, or a positional's word.
    numeric_numbers: bool,
    /// A flag's detached value may be any word, flag-like or `--`.
    hyphen_values: bool,
    /// A flag's value must be attached.
    require_equals: bool,
    /// A short option's attached value keeps a leading `=` (GNU ld's `-L=dir`).
    keep_equals: bool,
    /// A short option's value is only the next word, never the rest of its bundle.
    detached_only: bool,
    /// The long spelling that sets a `bool` false; the slot is then an
    /// `Option<bool>` until the end, so a default fills only what was not given.
    negate: Option<String>,
    /// Never spelled with one dash under `long_only`: `--omagic` (ld).
    two_dashes: bool,
    /// Words each occurrence takes (a `Vec` flag): `-platform_version macos 11.0 12.0`.
    values: usize,
    /// `values = a..` or `a..=b`: up to this many words in all (`usize::MAX`:
    /// no limit), the ones after the first only while they are not flag-like.
    values_max: Option<usize>,
    /// The word that ends a variable run of values, itself dropped.
    value_terminator: Option<String>,
    /// A function giving the value when nothing else did.
    default_fn: Option<syn::ExprPath>,
    /// The fields a computed default is made from, and the function or
    /// closure that makes it from them.
    default_from: Option<(Vec<Ident>, syn::Expr)>,
    /// What help says of `default_fn`'s value.
    default_note: Option<Said>,
    /// `(selector, the value it must have, this field's default then)`.
    default_ifs: Vec<(String, Option<String>, String)>,
    /// Once this positional has a value, flags stop (whatever its `double_dash`).
    stop_flags: bool,
    /// The letter of its `+c` spelling, in a `plus_options` struct.
    plus: Option<char>,
    /// An `Option<bool>` or `Vec<bool>` with `short` and the same `plus` letter: `-c` is
    /// `true`, `+c` is `false`.
    tristate: bool,
    /// How it holds what its `Kind` reads.
    shape: Shape,
    /// `--flag=true` and `--flag=false` are taken.
    bool_value: bool,
    /// Its values are words of a vocabulary of their own, the field's type
    /// (`Args`): `-z now -z max-page-size=4096` (ld).
    keywords: bool,
    /// More letters it answers to, from `short_alias` or a second `short` (`kill -l`/`-L`).
    short_aliases: Vec<char>,
    /// More long names, listed in help. `alias` stays hidden.
    visible_aliases: Vec<String>,
    /// A placeholder for each of `values`.
    value_names: Vec<String>,
    /// A short letter that always takes the rest of its word (`-lfoo`), so
    /// under `long_only` no long name starting with it is tried with one dash.
    prefix: bool,
}

impl Field {
    /// This field's entry in `help::Command::items`.
    fn help_item(&self) -> TokenStream2 {
        let short = opt_char(self.short());
        let long = opt_str(self.longs().first().copied());
        let aliases = self.longs().into_iter().skip(1);
        let visible_aliases = self.visible_aliases.iter();
        let value_names = self.value_names.iter();
        let negate = opt_str(self.negate.as_deref());
        let require_equals = self.require_equals;
        let global = self.is_global();
        let positional = self.is_positional();
        let trailing = self.double_dash() == DoubleDash::Required;
        // As the parser: flags stop once it has a value.
        let stop_flags = self.is_positional()
            && (self.double_dash() == DoubleDash::Automatic || self.stop_flags);
        let display = self.display();
        let value_name = if positional {
            opt_str(Some(&display))
        } else {
            opt_str(self.value_name.as_deref())
        };
        let shown = |expr| quote!(::winnow_args::__text!(@expr #expr));
        let (help, long_help) = match (&self.help_expr, &self.long_help_expr) {
            // The expression is shown in place of the doc comment, short and long.
            (Some(expr), _) => (shown(expr), shown(expr)),
            (None, Some(expr)) => (text(&self.help), shown(expr)),
            (None, None) => (text(&self.help), text(&self.long_help)),
        };
        let heading = opt_str(self.heading.as_deref());
        let admonitions = self.admonitions.iter().map(|(kind, said)| {
            let kind = kind.tokens();
            let text = said.help();
            quote!(::winnow_args::help::Admonition { kind: #kind, text: #text })
        });
        let hide = self.hide;
        let more_shorts = self.short_aliases.iter();
        let plus = opt_char(self.plus);
        let optional_value = self.optional_value();
        let values = self.values;
        let more_values = self.values_max.is_some();
        let hint = match (&self.hint, value_type(self)) {
            (Some(hint), _) => quote!(::winnow_args::complete::Hint::#hint),
            (None, Some(ty)) => quote!(<#ty as ::winnow_args::FromArg>::HINT),
            (None, None) => quote!(::winnow_args::complete::Hint::Nothing),
        };
        let complete = match &self.complete {
            Some(function) => quote!(::core::option::Option::Some(#function)),
            None => quote!(::core::option::Option::None),
        };
        let required = matches!(self.kind, Kind::Required(_))
            && self.defaults.is_empty()
            && self.default_fn.is_none()
            && self.env.is_none()
            && self.default_from.is_none()
            && !self.keywords
            || self.required;
        let multiple = self.multiple();
        // A constant note is help's alone: the pages say what `default_fn` gives.
        let note = self
            .default_note
            .as_ref()
            .and_then(|note| note.constant.as_ref());
        let default = match note {
            Some(note) if !self.hide_default_value && self.defaults.is_empty() => {
                quote!(::core::option::Option::Some(#note))
            }
            _ => opt_str(self.shown_default().as_deref()),
        };
        let env = opt_str(self.shown_env());
        // Declared `choices`, else whatever fixed set the value type has.
        let value_ty = value_type(self);
        let choices = match (&self.choices, value_ty) {
            (Some(choices), _) => quote!(&[#(#choices),*]),
            (None, Some(ty)) => quote!(<#ty as ::winnow_args::FromArg>::CHOICES),
            (None, None) => quote!(&[]),
        };
        let choice_help = choice_help_fn(&self.choice_help, self.choices.as_deref(), value_ty);
        let hide_choices = self.hide_choices;
        let choices_open = self.choices_open;
        let deprecated = DeprecationDoc::tokens(self.deprecation.as_ref());
        let no_flag = self.no_flag;
        let env_names = self
            .env
            .iter()
            .chain(&self.env_fallback)
            .chain(&self.deprecated_env);
        quote! {
            ::winnow_args::help::Item {
                short: #short,
                long: #long,
                aliases: &[#(#aliases),*],
                visible_aliases: &[#(#visible_aliases),*],
                negate: #negate,
                value_name: #value_name,
                value_names: &[#(#value_names),*],
                help: #help,
                long_help: #long_help,
                heading: #heading,
                hide: #hide,
                positional: #positional,
                required: #required,
                multiple: #multiple,
                trailing: #trailing,
                stop_flags: #stop_flags,
                default: #default,
                env: #env,
                choices: #choices,
                choice_help: #choice_help,
                hide_choices: #hide_choices,
                choices_open: #choices_open,
                deprecated: #deprecated,
                require_equals: #require_equals,
                global: #global,
                more_shorts: &[#(#more_shorts),*],
                plus: #plus,
                optional_value: #optional_value,
                values: #values,
                more_values: #more_values,
                hint: #hint,
                complete: #complete,
                admonitions: &[#(#admonitions),*],
                warning: "",
                no_flag: #no_flag,
                env_names: &[#(#env_names),*],
            }
        }
    }

    /// How this flag takes a detached value.
    fn value_options(&self) -> TokenStream2 {
        let (negative_numbers, hyphen_values, require_equals, keep_equals, detached_only) = (
            self.negative_numbers,
            self.hyphen_values,
            self.require_equals,
            self.keep_equals,
            self.detached_only,
        );
        quote! {
            __wa::ValueOptions {
                negative_numbers: #negative_numbers,
                hyphen_values: #hyphen_values,
                require_equals: #require_equals,
                keep_equals: #keep_equals,
                detached_only: #detached_only,
            }
        }
    }

    /// Reading this flag's value: `read_value`, or `read_value_or` its `default_missing`.
    fn read(&self) -> TokenStream2 {
        let plain = !self.negative_numbers
            && !self.numeric_numbers
            && !self.hyphen_values
            && !self.require_equals
            && !self.keep_equals
            && !self.detached_only;
        let options = self.value_options();
        let read = if self.numeric_numbers {
            quote!(read_value_signed_with)
        } else {
            quote!(read_value_with)
        };
        let read_or = if self.numeric_numbers {
            quote!(read_value_signed_or_with)
        } else {
            quote!(read_value_or_with)
        };
        match &self.default_missing {
            None if plain => {
                quote!(__arg.read_value(__input)?)
            }
            None => quote!(__arg.#read(__input, #options)?),
            Some(missing) => {
                let bytes = LitByteStr::new(missing.as_bytes(), Span::call_site());
                quote!(__arg.#read_or(__input, #options, __wa::BStr::new(#bytes)))
            }
        }
    }

    /// Reject `value` (a `&BStr`) outside `choices`, reported by `error(cause)`.
    fn check(
        &self,
        value: TokenStream2,
        error: impl FnOnce(TokenStream2) -> TokenStream2,
    ) -> TokenStream2 {
        let Some(choices) = self.choices.as_ref().filter(|_| !self.choices_open) else {
            return quote!();
        };
        let pattern = byte_patterns(choices);
        let listed = choices.iter().map(|c| LitStr::new(c, Span::call_site()));
        let cause = quote!(::winnow_args::ChoiceError { choices: &[#(#listed),*] });
        let error = error(cause);
        quote! {
            if !matches!(&**#value, #pattern) {
                return ::core::result::Result::Err(#error);
            }
        }
    }

    /// The type a value is converted to, and what makes it the field's: with
    /// `from_str`, `Parsed<T>` and its `.0`.
    fn parsed(&self, ty: &Type) -> (TokenStream2, TokenStream2) {
        if self.from_str {
            (quote!(::winnow_args::value::Parsed<#ty>), quote!(.0))
        } else {
            (quote!(#ty), quote!())
        }
    }

    /// `value` (a `&BStr`) converted by the field's `parse_with`, if it has one;
    /// `error(cause)` reports a failure.
    fn parsed_with(
        &self,
        value: &TokenStream2,
        error: impl FnOnce(TokenStream2) -> TokenStream2,
    ) -> Option<TokenStream2> {
        let parse = self.parse_with.as_ref()?;
        let error = error(quote!(__cause));
        Some(quote!(__wa::parse_with(#value, #parse).map_err(|__cause| #error)?))
    }

    /// A flag's value converted to `ty`, checked against `choices` first.
    fn flag_value(&self, ty: &Type, value: TokenStream2) -> TokenStream2 {
        let error = |cause| quote!(__wa::Error::invalid_value(__arg.offset(), __arg.spelling(), #value, #cause));
        let check = self.check(value.clone(), error);
        if let Some(parsed) = self.parsed_with(&value, error) {
            return quote!({ #check #parsed });
        }
        if self.from_str {
            return quote!({ #check __arg.convert::<::winnow_args::value::Parsed<#ty>>(#value)?.0 });
        }
        quote!({ #check __arg.convert::<#ty>(#value)? })
    }

    /// `value` (a `&BStr` from the environment or a default) converted to `ty`;
    /// errors name it by `source`.
    fn source_value(&self, ty: &Type, value: TokenStream2, source: &str) -> TokenStream2 {
        let source = LitStr::new(source, Span::call_site());
        let error =
            |cause| quote!(__wa::Error::invalid_value(__input.offset(), #source, #value, #cause));
        let check = self.check(value.clone(), error);
        if let Some(parsed) = self.parsed_with(&value, error) {
            return quote!({ #check #parsed });
        }
        let (ty, unwrap) = self.parsed(ty);
        quote!({
            #check
            <#ty as __wa::FromArg>::from_arg(#value).map_err(|cause| {
                __wa::Error::invalid_value(__input.offset(), #source, #value, cause)
            })? #unwrap
        })
    }

    /// Whether the field holds a value. Read before defaults this is "supplied"
    /// (command line or environment); after them it is "has a value".
    fn has(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.keywords {
            return quote!((!#slot.is_empty()));
        }
        match &self.kind {
            Kind::Switch if self.negate.is_some() => {
                quote!((#slot == ::core::option::Option::Some(true)))
            }
            Kind::Switch => quote!(#slot),
            Kind::Count(_) => quote!((#slot != 0)),
            Kind::Optional(_) | Kind::Required(_) => quote!(#slot.is_some()),
            Kind::Many(_) if self.shape == Shape::OptionalVec => quote!(#slot.is_some()),
            Kind::Many(_) => quote!((!#slot.is_empty())),
        }
    }

    /// Whether the field holds a value, read through a borrowed slot.
    fn has_ref(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.keywords {
            return quote!((!#slot.is_empty()));
        }
        match &self.kind {
            Kind::Switch if self.negate.is_some() => {
                quote!((*#slot == ::core::option::Option::Some(true)))
            }
            Kind::Switch => quote!(*#slot),
            Kind::Count(_) => quote!((*#slot != 0)),
            Kind::Optional(_) | Kind::Required(_) => quote!(#slot.is_some()),
            Kind::Many(_) if self.shape == Shape::OptionalVec => quote!(#slot.is_some()),
            Kind::Many(_) => quote!((!#slot.is_empty())),
        }
    }

    /// Store `value` (a `&BStr`), converted, in the slot of a field that takes
    /// values; `source` names where it came from in an error.
    fn assign(&self, value: TokenStream2, source: &str) -> TokenStream2 {
        let slot = slot(&self.ident);
        match &self.kind {
            Kind::Optional(ty) | Kind::Required(ty) => {
                self.set(self.source_value(ty, value, source))
            }
            Kind::Many(ty) if self.shape == Shape::Each => {
                let value = self.source_value(ty, value, source);
                quote!(#slot.push(::core::option::Option::Some(#value));)
            }
            Kind::Many(_) if self.shape == Shape::Signed => {
                self.push_value(&quote!(#slot), value, source, Some(quote!(true)))
            }
            Kind::Many(_) => self.pushing(|into| self.push_value(&into, value, source, None)),
            Kind::Switch | Kind::Count(_) => unreachable!("a switch or a count takes no value"),
        }
    }

    /// Push `value` (a `&BStr`) of a `Many` field, converted, to `into`: split
    /// at its `delimiter` if it has one. With a `sign`, each item is
    /// `(sign, value)`, as a `Vec<(bool, T)>` holds it.
    fn push_value(
        &self,
        into: &TokenStream2,
        value: TokenStream2,
        source: &str,
        sign: Option<TokenStream2>,
    ) -> TokenStream2 {
        let Kind::Many(ty) = &self.kind else {
            unreachable!("only a `Many` field pushes");
        };
        let item = |value: TokenStream2| match &sign {
            Some(sign) => quote!((#sign, #value)),
            None => value,
        };
        match self.delimiter {
            None => {
                let value = item(self.source_value(ty, value, source));
                quote!(#into.push(#value);)
            }
            Some(d) => {
                let piece = item(self.source_value(ty, quote!(__piece), source));
                quote!(for __piece in __wa::split(#value, #d) { #into.push(#piece); })
            }
        }
    }

    /// Whether its value may be left out: `--flag` alone is taken.
    fn optional_value(&self) -> bool {
        self.default_missing.is_some()
            || self.bool_value
            || matches!(self.shape, Shape::MaybeValue | Shape::Each)
            || self.require_equals && matches!(self.kind, Kind::Optional(_))
    }

    /// Whether it may be given more than once, each time counted or kept.
    fn multiple(&self) -> bool {
        matches!(self.kind, Kind::Many(_) | Kind::Count(_))
    }

    /// Put `value`, of [`Field::made_type`], in the slot.
    fn set(&self, value: TokenStream2) -> TokenStream2 {
        let slot = slot(&self.ident);
        let some = |value| quote!(::core::option::Option::Some(#value));
        match (&self.kind, self.shape) {
            (Kind::Optional(_), Shape::MaybeValue) => {
                let value = some(some(value));
                quote!(#slot = #value;)
            }
            (Kind::Optional(_) | Kind::Required(_), _) | (Kind::Many(_), Shape::OptionalVec) => {
                let value = some(value);
                quote!(#slot = #value;)
            }
            (Kind::Switch, _) if self.negate.is_some() => {
                let value = some(value);
                quote!(#slot = #value;)
            }
            _ => quote!(#slot = #value;),
        }
    }

    /// A flag's value where it may be left out: `Some(value)`, converted to
    /// `ty`, or `None` for a bare flag.
    fn optional_read(&self, ty: &Type) -> TokenStream2 {
        let value = self.flag_value(ty, quote!(__value));
        let options = self.value_options();
        let read_opt = if self.numeric_numbers {
            quote!(read_value_signed_opt_with)
        } else {
            quote!(read_value_opt_with)
        };
        quote! {
            match __arg.#read_opt(__input, #options) {
                ::core::option::Option::Some(__value) => ::core::option::Option::Some(#value),
                ::core::option::Option::None => ::core::option::Option::None,
            }
        }
    }

    /// The default help and the pages show, unless `hide_default_value`.
    fn shown_default(&self) -> Option<String> {
        if self.hide_default_value {
            return None;
        }
        let stated = (!self.defaults.is_empty())
            .then(|| self.defaults.join(", "))
            .or_else(|| {
                let note = self.default_note.as_ref()?;
                note.constant.is_none().then(|| note.text.clone())
            });
        stated.or_else(|| self.computed_default())
    }

    /// The environment variable help and the pages show, unless `hide_env`.
    fn shown_env(&self) -> Option<&str> {
        self.env.as_deref().filter(|_| !self.hide_env)
    }

    /// The field's type, as declared: what a `default_from` is given of it.
    fn given_type(&self) -> TokenStream2 {
        let (option, vec) = (quote!(::core::option::Option), quote!(::std::vec::Vec));
        match (&self.kind, self.shape) {
            (Kind::Switch, _) => quote!(bool),
            (Kind::Count(ty) | Kind::Required(ty), _) => quote!(#ty),
            (Kind::Optional(ty), Shape::MaybeValue) => quote!(#option<#option<#ty>>),
            (Kind::Optional(ty), _) => quote!(#option<#ty>),
            (Kind::Many(ty), Shape::OptionalVec) => quote!(#option<#vec<#ty>>),
            (Kind::Many(ty), Shape::Grouped) => quote!(#vec<#vec<#ty>>),
            (Kind::Many(ty), Shape::Each) => quote!(#vec<#option<#ty>>),
            (Kind::Many(ty), Shape::Signed) => quote!(#vec<(bool, #ty)>),
            (Kind::Many(ty), _) => quote!(#vec<#ty>),
        }
    }

    /// What a `default_fn` or a `default_from` makes for the field: its value
    /// without the `Option` around it, as an `Option<T>`'s is `T`.
    fn made_type(&self) -> TokenStream2 {
        match (&self.kind, self.shape) {
            (Kind::Count(ty) | Kind::Required(ty) | Kind::Optional(ty), _) => quote!(#ty),
            (Kind::Many(ty), Shape::OptionalVec) => quote!(::std::vec::Vec<#ty>),
            _ => self.given_type(),
        }
    }

    /// What help says of a `default_from` with no `default_note`: the fields
    /// it is made from.
    fn computed_default(&self) -> Option<String> {
        let (names, _) = self.default_from.as_ref()?;
        let names: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
        Some(format!("from {}", names.join(", ")))
    }

    /// One occurrence's values pushed by `push`, given the `Vec` they go to:
    /// the slot, the `Vec` in its `Option`, or a group of their own.
    fn pushing(&self, push: impl FnOnce(TokenStream2) -> TokenStream2) -> TokenStream2 {
        let slot = slot(&self.ident);
        match self.shape {
            Shape::Plain => push(quote!(#slot)),
            Shape::OptionalVec => {
                let body = push(quote!(__into));
                quote!({
                    let __into = #slot.get_or_insert_with(::std::vec::Vec::new);
                    #body
                })
            }
            Shape::Grouped => {
                let body = push(quote!(__into));
                quote!({
                    let mut __into = ::std::vec::Vec::new();
                    #body
                    #slot.push(__into);
                })
            }
            Shape::Each | Shape::MaybeValue | Shape::Signed => {
                unreachable!("not a `Vec` of values")
            }
        }
    }

    /// Empty a `Many` field's slot.
    fn clear(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        match self.shape {
            Shape::OptionalVec => quote!(#slot = ::core::option::Option::None;),
            _ => quote!(#slot.clear();),
        }
    }

    /// Whether the field was not given, for a fallback to fill it.
    fn unset(&self, displaced: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.negate.is_some() {
            return quote!(#slot.is_none());
        }
        let has = self.has();
        let not_displaced = displaced.then(|| {
            let state = state_flag(&self.ident);
            quote!(&& !#state.displaced())
        });
        quote!(!#has #not_displaced)
    }

    /// Fill the field from its environment variable (`env`) or its default when
    /// the command line left it unset and no `overrides` displaced it.
    fn fallback(&self, env: bool, displaced: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.negate.is_some() {
            return self.negatable_fallback(env);
        }
        let unset = self.unset(displaced);
        let assign = |value: TokenStream2, source: &str| self.assign(value, source);
        if !env {
            if let Some(function) = &self.default_fn {
                let set = self.set(quote!(#function()));
                return quote!(if #unset { #set });
            }
            if self.defaults.is_empty() {
                return quote!();
            }
            let bytes = |value: &String| {
                let bytes = LitByteStr::new(value.as_bytes(), Span::call_site());
                quote!(__wa::BStr::new(#bytes))
            };
            // A `Vec`'s defaults are one occurrence's values: one group.
            if matches!(self.kind, Kind::Many(_))
                && !matches!(self.shape, Shape::Each | Shape::Signed)
            {
                let display = self.display();
                let assigns = self.pushing(|into| {
                    let pushes = self
                        .defaults
                        .iter()
                        .map(|v| self.push_value(&into, bytes(v), &display, None));
                    quote!(#(#pushes)*)
                });
                return quote!(if #unset { #assigns });
            }
            let assigns = self
                .defaults
                .iter()
                .map(|value| assign(bytes(value), &self.display()));
            return quote!(if #unset { #(#assigns)* });
        }
        self.env
            .as_ref()
            .map(|var| {
                let apply_from = |var: &str| match &self.kind {
                    Kind::Switch => quote!(#slot = __wa::env::truthy(&__raw);),
                    Kind::Count(ty) => quote! {
                        if let ::core::option::Option::Some(::core::result::Result::Ok(__n)) =
                            __raw.to_str().map(str::parse::<#ty>)
                        {
                            #slot = __n;
                        }
                    },
                    _ => {
                        let assign = assign(quote!(__value), &format!("${var}"));
                        quote! {
                            let __value = __wa::BStr::new(__raw.as_encoded_bytes());
                            #assign
                        }
                    }
                };
                let chain = self.env_chain(var, &apply_from);
                quote!(if #unset { #chain })
            })
            .unwrap_or_default()
    }

    /// Read `env`, then each `env_fallback`, then each `deprecated_env`, the
    /// first set one applied with `apply`; a deprecated one records that
    /// `env` is the name to use.
    fn env_chain(&self, env: &str, apply: &dyn Fn(&str) -> TokenStream2) -> TokenStream2 {
        let current = LitStr::new(env, Span::call_site());
        let names = std::iter::once((env, false))
            .chain(self.env_fallback.iter().map(|name| (name.as_str(), false)))
            .chain(self.deprecated_env.iter().map(|name| (name.as_str(), true)));
        let branches = names.map(|(name, deprecated)| {
            let lit = LitStr::new(name, Span::call_site());
            let apply = apply(name);
            let record = deprecated.then(
                || quote!(__wa::deprecated_env(#lit, ::core::option::Option::Some(#current));),
            );
            quote! {
                if let ::core::option::Option::Some(__raw) = __wa::env::var(#lit) {
                    #record
                    #apply
                }
            }
        });
        let branches: Vec<_> = branches.collect();
        quote!(#(#branches)else*)
    }

    /// A negatable switch's fallback: only when neither spelling was given.
    fn negatable_fallback(&self, env: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        let value = if env {
            let Some(var) = &self.env else {
                return quote!();
            };
            let apply =
                |_: &str| quote!(#slot = ::core::option::Option::Some(__wa::env::truthy(&__raw)););
            self.env_chain(var, &apply)
        } else {
            match (&self.default_fn, self.defaults.first()) {
                (Some(function), _) => quote!(#slot = ::core::option::Option::Some(#function());),
                (None, Some(default)) => {
                    let default = default == "true";
                    quote!(#slot = ::core::option::Option::Some(#default);)
                }
                (None, None) => return quote!(),
            }
        };
        quote!(if #slot.is_none() { #value })
    }

    /// A positional word converted to `ty`, checked against `choices` first.
    fn word_value(&self, ty: &Type, word: TokenStream2, display: &LitStr) -> TokenStream2 {
        let error =
            |cause| quote!(__wa::Error::invalid_value(#word.offset, #display, #word.value, #cause));
        let check = self.check(quote!(#word.value), error);
        if let Some(parsed) = self.parsed_with(&quote!(#word.value), error) {
            return quote!({ #check #parsed });
        }
        let (ty, unwrap) = self.parsed(ty);
        quote!({ #check #word.convert::<#ty>(#display)? #unwrap })
    }

    /// How errors name the field: its long flag, else its short one, else its value name.
    fn display(&self) -> String {
        match &self.role {
            Role::Flag { long: Some(l), .. } => format!("--{l}"),
            Role::Flag { short: Some(c), .. } => format!("-{c}"),
            Role::Flag { .. } => match self.plus {
                Some(c) => format!("+{c}"),
                None if self.arg_group.is_some() => kebab_case(&self.ident.unraw().to_string()),
                None if self.no_flag => format!("${}", self.env.as_deref().unwrap_or_default()),
                None => unreachable!("every flag has a name"),
            },
            Role::Positional { name, .. } => name.clone(),
            Role::Subcommand => "<COMMAND>".to_owned(),
        }
    }

    /// The pattern of every letter it answers to: `'l' | 'L'`.
    fn short_pattern(&self) -> Option<TokenStream2> {
        let first = self.short()?;
        let letters = std::iter::once(first)
            .chain(self.short_aliases.iter().copied())
            .map(|c| LitChar::new(c, Span::call_site()));
        Some(quote!(#(#letters)|*))
    }

    /// Every letter it answers to.
    fn shorts(&self) -> Vec<char> {
        self.short()
            .into_iter()
            .chain(self.short_aliases.iter().copied())
            .collect()
    }

    fn short(&self) -> Option<char> {
        match self.role {
            Role::Flag { short, .. } => short,
            Role::Positional { .. } | Role::Subcommand => None,
        }
    }

    /// Every long spelling: the name, then its aliases.
    fn longs(&self) -> Vec<&str> {
        match &self.role {
            Role::Flag { long, aliases, .. } => {
                long.iter().chain(aliases).map(String::as_str).collect()
            }
            Role::Positional { .. } | Role::Subcommand => Vec::new(),
        }
    }

    /// The name, its hidden aliases and its shown ones.
    fn every_long(&self) -> Vec<&str> {
        let mut names = self.longs();
        names.extend(self.visible_aliases.iter().map(String::as_str));
        names
    }

    /// The pattern matching any long spelling, if there is one.
    fn long_pattern(&self) -> Option<TokenStream2> {
        let longs = self.every_long();
        (!longs.is_empty()).then(|| byte_patterns(&longs))
    }

    /// Whether a flag reads a value (rather than being a switch or a count).
    fn takes_value(&self) -> bool {
        !self.tristate && !matches!(self.kind, Kind::Switch | Kind::Count(_))
    }

    fn is_positional(&self) -> bool {
        matches!(self.role, Role::Positional { .. })
    }

    fn is_global(&self) -> bool {
        matches!(self.role, Role::Flag { global: true, .. })
    }

    /// A positional's relation to `--`; `Optional` for anything else.
    fn double_dash(&self) -> DoubleDash {
        match self.role {
            Role::Positional { double_dash, .. } => double_dash,
            _ => DoubleDash::Optional,
        }
    }
}

/// A struct's fields partitioned by role: the ordinary ones parsed into
/// `Field`s, plus the `sequence`, `unknown` and `flatten` fields' names and
/// types. `skipped` borrows `named`, and holds the `unknown_env` field too:
/// the parse leaves both at their default.
struct Partitioned<'a> {
    fields: Vec<Field>,
    skipped: Vec<&'a Ident>,
    unknown_env: Option<(&'a Ident, &'a Type)>,
    sequence: Option<(Ident, Type)>,
    sequence_unknown: bool,
    unknown: Option<(Ident, Type)>,
    flattens: Vec<(Ident, Type)>,
}

fn partition_fields<'a>(
    named: &'a syn::punctuated::Punctuated<syn::Field, syn::Token![,]>,
    next_help_heading: &Option<String>,
    generics: &syn::Generics,
) -> syn::Result<Partitioned<'a>> {
    let mut fields: Vec<Field> = named
        .iter()
        .filter(|f| {
            !is_skipped(f)
                && !is_sequence(f)
                && !is_unknown(f)
                && !is_flatten(f)
                && !is_unknown_env(f)
        })
        .map(field)
        .collect::<syn::Result<Vec<_>>>()?;
    for field in fields.iter_mut().filter(|field| field.heading.is_none()) {
        field.heading.clone_from(next_help_heading);
    }
    let skipped: Vec<&Ident> = named
        .iter()
        .filter(|f| {
            (is_skipped(f) || is_unknown_env(f))
                && !is_sequence(f)
                && !is_unknown(f)
                && !is_flatten(f)
        })
        .filter_map(|f| f.ident.as_ref())
        .collect();
    let unknown_envs: Vec<&syn::Field> = named.iter().filter(|f| is_unknown_env(f)).collect();
    if let Some(extra) = unknown_envs.get(1) {
        return Err(syn::Error::new(
            extra.span(),
            "a struct has at most one `unknown_env` field",
        ));
    }
    let unknown_env = unknown_envs
        .first()
        .and_then(|f| Some((f.ident.as_ref()?, &f.ty)));
    // `#[arg(sequence)] items: Vec<T>`: occurrences of `T`'s flags and
    // positional, in order.
    let sequences: Vec<&syn::Field> = named.iter().filter(|f| is_sequence(f)).collect();
    if let Some(extra) = sequences.get(1) {
        return Err(syn::Error::new(
            extra.span(),
            "a struct has at most one `sequence` field",
        ));
    }
    // `#[arg(sequence, unknown)]`: unknown flags join the sequence, through
    // the enum's `#[arg(unknown)]` variant.
    let sequence_unknown = sequences.first().is_some_and(|f| has_flag(f, "unknown"));
    let sequence = vec_field(
        sequences.first().copied(),
        "a `sequence` field is a `Vec<T>` of an `Occurrence` enum",
    )?;
    // `#[arg(unknown)] unknown: Vec<T>`: flag-like words naming no flag.
    let unknowns: Vec<&syn::Field> = named.iter().filter(|f| is_unknown(f)).collect();
    if let Some(extra) = unknowns.get(1) {
        return Err(syn::Error::new(
            extra.span(),
            "a struct has at most one `unknown` field",
        ));
    }
    let unknown = vec_field(
        unknowns.first().copied(),
        "an `unknown` field is a `Vec<T>`",
    )?;
    // `#[arg(flatten)] common: T`: `T`'s flags, parsed as if declared here.
    let flattens: Vec<(Ident, Type)> = named
        .iter()
        .filter(|f| is_flatten(f))
        .map(|f| (f.ident.clone().expect("named field"), f.ty.clone()))
        .collect();
    if !flattens.is_empty() && !generics.params.is_empty() {
        return Err(syn::Error::new(
            generics.span(),
            "`flatten` in a generic struct is not supported yet",
        ));
    }
    check_duplicates(&fields)?;
    Ok(Partitioned {
        fields,
        skipped,
        unknown_env,
        sequence,
        sequence_unknown,
        unknown,
        flattens,
    })
}

/// A flag that holds one value, or a switch: one that can be said to have
/// been given.
fn given_once(f: &Field) -> bool {
    !(f.keywords
        || f.tristate
        || !matches!(f.role, Role::Flag { .. })
        || !matches!(f.kind, Kind::Switch | Kind::Optional(_) | Kind::Required(_)))
}

/// What such a flag given twice does.
fn repeat_of(f: &Field, override_self: Option<OverrideSelf>) -> OverrideSelf {
    match f.override_self.or(override_self).unwrap_or_default() {
        _ if !given_once(f) => OverrideSelf::Last,
        mode => mode,
    }
}

/// Whether the flag's own occurrence is recorded: for `override_self`, and
/// for `args_conflicts_with_subcommands` where it must be told from a default.
fn remembers(
    f: &Field,
    override_self: Option<OverrideSelf>,
    args_conflicts_with_subcommands: bool,
) -> bool {
    repeat_of(f, override_self) != OverrideSelf::Last
        || args_conflicts_with_subcommands && given_once(f) && !f.is_global()
}

fn expand(input: &DeriveInput) -> syn::Result<TokenStream2> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new(
            input.span(),
            "`Args` can only be derived for structs",
        ));
    };
    // A unit struct (`struct Cli;`) has no fields, and `Cli {}` builds it.
    let no_fields = syn::punctuated::Punctuated::new();
    let named = match &data.fields {
        Fields::Named(named) => &named.named,
        Fields::Unit => &no_fields,
        Fields::Unnamed(_) => {
            return Err(syn::Error::new(
                data.fields.span(),
                "`Args` needs a struct with named fields, or a unit struct",
            ));
        }
    };
    for f in named {
        role_alone(f)?;
    }
    let StructOptions {
        override_self,
        subcommand_negates_reqs,
        args_conflicts_with_subcommands,
        subcommand_precedence_over_arg,
        dont_delimit_trailing_values,
        groups,
        restart_token,
        default_subcommand,
        default_subcommand_flags,
        default_subcommand_help,
        default_subcommand_on_empty,
        flatten_help,
        next_help_heading,
        headings,
        examples,
        effect,
        outputs,
        exit_codes,
        env_vars,
        arg_required_else_help,
        validate,
        name: program_name,
        version,
        version_text,
        author,
        about,
        long_about,
        after_help,
        after_long_help,
        before_help,
        before_long_help,
        usage,
        surface,
        available_if,
        long_version,
        disable_help_flag,
        disable_help_short,
        brief_help,
        disable_version_flag,
        disable_help_subcommand,
        unknown_flags_value,
        long_only,
        plus_options,
        multicall,
        unknown_env,
    } = struct_options(input)?;
    let Partitioned {
        fields,
        skipped,
        unknown_env: unknown_env_field,
        sequence,
        sequence_unknown,
        unknown,
        flattens,
    } = partition_fields(named, &next_help_heading, &input.generics)?;
    if let (Some((ident, _)), None, true) = (unknown_env_field, &unknown_env, flattens.is_empty()) {
        return Err(syn::Error::new(
            ident.span(),
            "an `unknown_env` field needs `#[arg(unknown_env(prefix = \"…\"))]` on the struct",
        ));
    }
    let sequence_ty = sequence.as_ref().map(|(_, ty)| ty);
    // A `double_dash = "required"` positional is outside the ordinary sequence:
    // every word after `--` goes to it, and no word before.
    let positionals: Vec<&Field> = fields
        .iter()
        .filter(|f| f.is_positional() && f.double_dash() != DoubleDash::Required)
        .collect();
    check_positional_order(&positionals)?;
    let trailing: Vec<&Field> = fields
        .iter()
        .filter(|f| f.double_dash() == DoubleDash::Required)
        .collect();
    if let Some(extra) = trailing.get(1) {
        return Err(syn::Error::new(
            extra.ident.span(),
            "a struct has at most one `double_dash = \"required\"` positional",
        ));
    }
    let trailing = trailing.first().copied();
    // The positionals a `--` fills while they are next, by position.
    let preserving: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.double_dash() == DoubleDash::Preserve)
        .map(|(i, _)| i)
        .collect();
    if let (Some(t), false) = (trailing, preserving.is_empty()) {
        return Err(syn::Error::new(
            t.ident.span(),
            "a `double_dash = \"preserve\"` positional keeps the `--` this one waits for",
        ));
    }
    let (doc_about, doc_long_about) = docs(&input.attrs)?;
    // The pages keep the doc comment where help shows a constant.
    let about_text = about
        .as_ref()
        .map_or_else(|| doc_about.clone(), |s| s.page(&doc_about));
    let long_about_text = long_about
        .as_ref()
        .map_or_else(|| doc_long_about.clone(), |s| s.page(&doc_long_about));
    let about = about.map_or_else(|| text(&doc_about), |s| s.help());
    let long_about = long_about.map_or_else(|| text(&doc_long_about), |s| s.help());
    let (after_text, after_long_text) = (after_help.page(""), after_long_help.page(""));
    let (after_help, after_long_help) = (after_help.help(), after_long_help.help());
    let (before_text, before_long_text) = (before_help.page(""), before_long_help.page(""));
    let (before_help, before_long_help) = (before_help.help(), before_long_help.help());
    // Usage is shown without the `help-text` feature too.
    let usage_text = usage.page("");
    let usage = usage.constant.unwrap_or_else(|| quote!(#usage_text));
    // This struct's own global flags, as a table a subcommand's rules can ask
    // about, and the record of which were given on this command line.
    let has_globals = fields.iter().any(Field::is_global);
    // The given bits are a u128: one per `global` field of this struct.
    let global_cap = has_globals.then(|| {
        let n =
            proc_macro2::Literal::usize_unsuffixed(fields.iter().filter(|f| f.is_global()).count());
        quote!(
            const _: () = assert!(#n <= 128, "a struct cannot have more than 128 `global` flags");
        )
    });
    let specs_const = (has_globals || !flattens.is_empty()).then(|| {
        let specs = fields.iter().filter(|f| f.is_global()).map(|f| {
            let longs = f
                .every_long()
                .into_iter()
                .map(|l| LitStr::new(l, Span::call_site()));
            let shorts = f
                .shorts()
                .into_iter()
                .map(|c| LitChar::new(c, Span::call_site()));
            let name = LitStr::new(&f.display(), Span::call_site());
            let envs = f
                .env
                .iter()
                .chain(&f.env_fallback)
                .chain(&f.deprecated_env)
                .map(|n| LitStr::new(n, Span::call_site()));
            let env_truthy = matches!(f.kind, Kind::Switch);
            let has_default =
                !f.defaults.is_empty() || f.default_fn.is_some() || f.default_from.is_some();
            quote! {
                __wa::GlobalSpec {
                    longs: &[#(#longs),*],
                    shorts: &[#(#shorts),*],
                    name: #name,
                    env: &[#(#envs),*],
                    env_truthy: #env_truthy,
                    has_default: #has_default,
                }
            }
        });
        quote!(const __SPECS: &[__wa::GlobalSpec] = &[#(#specs),*];)
    });
    let given_decl = (has_globals || !flattens.is_empty())
        .then(|| quote!(let __given = ::core::cell::Cell::new(0u128);));
    // A global flag given sets the bit of its place in `__SPECS`: no heap.
    let record_given = |f: &Field| -> TokenStream2 {
        let Some(bit) = fields
            .iter()
            .filter(|f| f.is_global())
            .position(|g| g.ident == f.ident)
        else {
            return quote!();
        };
        let bit = proc_macro2::Literal::usize_unsuffixed(bit);
        quote!(__given.set(__given.get() | (1u128 << #bit));)
    };
    let rules = Rules::new(&fields, &groups, &flattens)?;
    // A selector no local field answers must name a flag of a flatten.
    let mut cross_checks = Vec::new();
    let mut check_cross = |selector: &Cross| {
        let (long, short) = cross_tokens(selector);
        let targets = flattens.iter().map(|(_, ty)| {
            quote!(::winnow_args::__private::has_flag(
                <#ty as ::winnow_args::Args>::HELP.items, #long, #short
            ))
        });
        let selector = match selector {
            Cross::Long(long) => format!("`--{long}`"),
            Cross::Short(short) => format!("`-{short}`"),
        };
        let message = format!(
            "{selector} names no flag of this struct or one it flattens; a negation is named by its flag"
        );
        cross_checks.push(quote! {
            const _: () = assert!((#(#targets)||*), #message);
        });
    };
    for (_, selector, _) in &rules.cross_conflicts {
        check_cross(selector);
    }
    for (_, need, _) in &rules.requires {
        if let Need::Flattened(selector) = need {
            check_cross(selector);
        }
    }
    // The program's own check of the built struct.
    let validate = validate.map(|check| quote!((#check)(&__built)?;));

    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = input.generics.split_for_impl();

    let sub_type = fields
        .iter()
        .find(|f| matches!(f.role, Role::Subcommand))
        .map(subcommand_type);

    // Each field's slot: its name, type and starting value.
    let mut slot_parts: Vec<(Ident, TokenStream2, TokenStream2)> = fields
        .iter()
        .map(|f| {
            let none = quote!(::core::option::Option::None);
            let new = quote!(::std::vec::Vec::new());
            let (ty, init) = match &f.kind {
                // An `arg_group` field's slot: the member index and its value
                // word and its offset, owned; the last occurrence, or every one for a `Vec`.
                _ if f.arg_group.is_some() => {
                    if matches!(f.kind, Kind::Many(_)) {
                        (
                            quote!(
                                ::std::vec::Vec<(
                                    usize,
                                    usize,
                                    ::core::option::Option<::std::boxed::Box<[u8]>>,
                                )>
                            ),
                            new,
                        )
                    } else {
                        (
                            quote!(
                                ::core::option::Option<(
                                    usize,
                                    usize,
                                    ::core::option::Option<::std::boxed::Box<[u8]>>,
                                )>
                            ),
                            none,
                        )
                    }
                }
                // Borrows the command line, so never in a `Flatten` slot struct.
                _ if f.keywords => (quote!(::std::vec::Vec<&__wa::BStr>), new),
                Kind::Switch if f.negate.is_some() => (quote!(::core::option::Option<bool>), none),
                Kind::Switch => (quote!(bool), quote!(false)),
                Kind::Count(ty) => (quote!(#ty), quote!(0)),
                // `None` until given.
                Kind::Required(ty) => (quote!(::core::option::Option<#ty>), none),
                Kind::Optional(_) => (f.given_type(), none),
                Kind::Many(_) if f.shape == Shape::OptionalVec => (f.given_type(), none),
                Kind::Many(_) => (f.given_type(), new),
            };
            (slot(&f.ident), ty, init)
        })
        .collect();
    // The occurrence state of a flag the fields act on: given, for a second
    // occurrence (`--x=false`, a bare `--x=`-only flag, a `--no-x` cannot say),
    // and displaced, for an `overrides` winner.
    slot_parts.extend(
        fields
            .iter()
            .filter(|f| {
                remembers(f, override_self, args_conflicts_with_subcommands)
                    || rules.is_displaced(&fields, f)
            })
            .map(|f| {
                (
                    state_flag(&f.ident),
                    quote!(::winnow_args::__private::FlagState),
                    quote!(::winnow_args::__private::FlagState::NOT_GIVEN),
                )
            }),
    );
    // An `arg_group` field's seen-member bitmask, a slot like the rest so a
    // flattened struct's `bind` can detect a conflicting second member.
    slot_parts.extend(
        fields
            .iter()
            .filter(|f| f.arg_group.is_some() && !matches!(f.kind, Kind::Many(_)))
            .map(|f| (seen_flag(&f.ident), quote!(u128), quote!(0))),
    );
    let slots = slot_parts
        .iter()
        .map(|(ident, ty, init)| quote!(let mut #ident: #ty = #init;));

    // `stored`, a flag occurrence, as its field's `override_self` has it.
    let guard = |f: &Field, stored: TokenStream2| {
        let ident = slot(&f.ident);
        let state = state_flag(&f.ident);
        match repeat_of(f, override_self) {
            OverrideSelf::Last if remembers(f, override_self, args_conflicts_with_subcommands) => {
                quote!(#state.set_given(); #stored)
            }
            OverrideSelf::Last => stored,
            OverrideSelf::Error => quote! {
                if #state.given() {
                    return ::core::result::Result::Err(
                        __wa::Error::repeated(__arg.offset(), __arg.spelling()),
                    );
                }
                #state.set_given();
                #stored
            },
            // Read and checked as any occurrence, then put back — unless an
            // `overrides` winner displaced it, which cleared the value: the
            // re-given occurrence then stands.
            OverrideSelf::First => quote! {
                let __given = #state.given();
                #state.set_given();
                let __first = ::core::mem::take(&mut #ident);
                #stored
                if __given && !#state.displaced() {
                    #ident = __first;
                }
            },
        }
    };

    // What storing one flag occurrence looks like; the same for both spellings.
    let store = |f: &Field| {
        let ident = slot(&f.ident);
        let displace = rules.displace(&fields, f);
        let stored = match &f.kind {
            _ if f.keywords => {
                let read = f.read();
                quote! {
                    let __value = #read;
                    #ident.push(__value);
                }
            }
            _ if f.bool_value && f.negate.is_some() => quote! {
                #ident = ::core::option::Option::Some(__arg.switch_value()?);
            },
            Kind::Switch if f.bool_value => quote! {
                #ident = __arg.switch_value()?;
            },
            Kind::Many(_) if f.tristate => quote! {
                __arg.check_switch()?;
                #ident.push(true);
            },
            _ if f.tristate || f.negate.is_some() => quote! {
                __arg.check_switch()?;
                #ident = ::core::option::Option::Some(true);
            },
            Kind::Switch => quote! {
                __arg.check_switch()?;
                #ident = true;
            },
            Kind::Count(_) => quote! {
                __arg.check_switch()?;
                #ident = #ident.saturating_add(1);
            },
            Kind::Required(ty) => {
                let value = f.flag_value(ty, quote!(__value));
                let read = f.read();
                quote! {
                    let __value = #read;
                    #ident = ::core::option::Option::Some(#value);
                }
            }
            Kind::Optional(ty) if f.shape == Shape::MaybeValue => {
                let read = f.optional_read(ty);
                quote!(#ident = ::core::option::Option::Some(#read);)
            }
            Kind::Optional(ty) => {
                let value = f.flag_value(ty, quote!(__value));
                match &f.default_missing {
                    // `require_equals` is getopt's `optional_argument`: a bare
                    // flag holds `None`. `default_missing` names what a bare
                    // flag holds instead.
                    Some(_) => {
                        let read = f.read();
                        quote! {
                            let __value = #read;
                            #ident = ::core::option::Option::Some(#value);
                        }
                    }
                    None if f.require_equals => {
                        let options = f.value_options();
                        let read_opt = if f.numeric_numbers {
                            quote!(read_value_signed_opt_with)
                        } else {
                            quote!(read_value_opt_with)
                        };
                        quote! {
                            if let ::core::option::Option::Some(__value) =
                                __arg.#read_opt(__input, #options)
                            {
                                #ident = ::core::option::Option::Some(#value);
                            }
                        }
                    }
                    None => {
                        let read = f.read();
                        quote! {
                            let __value = #read;
                            #ident = ::core::option::Option::Some(#value);
                        }
                    }
                }
            }
            Kind::Many(ty) if f.shape == Shape::Each => {
                let read = f.optional_read(ty);
                quote!(#ident.push(#read);)
            }
            // `-c` and `+c` share this arm: the occurrence says which.
            Kind::Many(ty) if f.shape == Shape::Signed => {
                let read = f.read();
                let push = match f.delimiter {
                    None => {
                        let value = f.flag_value(ty, quote!(__value));
                        quote! {
                            let __value = #read;
                            #ident.push((!__plus, #value));
                        }
                    }
                    // Each piece has the occurrence's sign.
                    Some(d) => {
                        let value = f.flag_value(ty, quote!(__piece));
                        quote! {
                            for __piece in __wa::split(#read, #d) {
                                #ident.push((!__plus, #value));
                            }
                        }
                    }
                };
                quote! {
                    let __plus = matches!(&__arg, __wa::Arg::Short(__flag) if __flag.plus);
                    #push
                }
            }
            Kind::Many(ty) => match f.delimiter {
                None => f.pushing(|ident| {
                    let value = f.flag_value(ty, quote!(__value));
                    let read = f.read();
                    let more = match f.values_max {
                        // `values = N`: the words after the first, whatever they look like.
                        None => (f.values > 1).then(|| {
                            let more = f.values - 1;
                            quote! {
                                for _ in 0..#more {
                                    let __value = __arg.read_next(__input)?;
                                    #ident.push(#value);
                                }
                            }
                        }),
                        // `values = a..=b`: more words until one is flag-like or the terminator.
                        Some(max) => {
                            let (min, options) = (f.values, f.value_options());
                            let terminator = match &f.value_terminator {
                                Some(word) => {
                                    let word = LitByteStr::new(word.as_bytes(), Span::call_site());
                                    quote!(::core::option::Option::Some(__wa::BStr::new(#word)))
                                }
                                None => quote!(::core::option::Option::None),
                            };
                            let (read_more, read_more_unless) = if f.numeric_numbers {
                                (quote!(read_more_signed), quote!(read_more_signed_unless))
                            } else {
                                (quote!(read_more), quote!(read_more_unless))
                            };
                            let read_more = match &sub_type {
                                Some(ty) if subcommand_precedence_over_arg && !f.is_global() => {
                                    quote! {
                                        __arg.#read_more_unless(
                                            __input,
                                            #options,
                                            #terminator,
                                            <#ty as __wa::Subcommand>::has,
                                        )
                                    }
                                }
                                _ => quote!(__arg.#read_more(__input, #options, #terminator)),
                            };
                            Some(quote! {
                                let mut __taken = 1usize;
                                while __taken < #max {
                                    let ::core::option::Option::Some(__value) =
                                        #read_more
                                    else {
                                        break;
                                    };
                                    #ident.push(#value);
                                    __taken += 1;
                                }
                                __arg.check_values(__taken, #min)?;
                            })
                        }
                    };
                    quote! {
                        let __value = #read;
                        #ident.push(#value);
                        #more
                    }
                }),
                Some(d) => f.pushing(|ident| {
                    let value = f.flag_value(ty, quote!(__piece));
                    let read = f.read();
                    quote! {
                        for __piece in __wa::split(#read, #d) {
                            #ident.push(#value);
                        }
                    }
                }),
            },
        };
        let stored = guard(f, stored);
        quote!(#stored #displace)
    };

    let negated = |f: &Field| {
        let no = LitByteStr::new(f.negate.as_ref()?.as_bytes(), Span::call_site());
        let ident = slot(&f.ident);
        let displace = rules.displace(&fields, f);
        let stored = guard(
            f,
            quote! {
                __arg.check_switch()?;
                #ident = ::core::option::Option::Some(false);
            },
        );
        Some((quote!(#no), quote!(#stored #displace)))
    };
    // A `+c` occurrence: a tristate's `Some(false)` (or `false` pushed), else what `-c` stores.
    let plus = |f: &Field| {
        let letter = LitChar::new(f.plus?, Span::call_site());
        let body = if f.tristate {
            let ident = slot(&f.ident);
            let displace = rules.displace(&fields, f);
            let set = if matches!(f.kind, Kind::Many(_)) {
                quote!(#ident.push(false);)
            } else {
                quote!(#ident = ::core::option::Option::Some(false);)
            };
            quote!(#set #displace)
        } else {
            store(f)
        };
        Some((quote!(#letter), body))
    };
    // The long (negations last), short and `+` arms of the fields `keep`
    // selects, each body ending in `tail`.
    type Part<'a> = &'a dyn Fn(&Field) -> Option<(TokenStream2, TokenStream2)>;
    let arms = |keep: &dyn Fn(&Field) -> bool, tail: &dyn Fn(&Field) -> TokenStream2| {
        let of = |part: Part<'_>| -> Vec<TokenStream2> {
            fields
                .iter()
                .filter(|f| keep(f))
                .filter_map(|f| {
                    let (pattern, body) = part(f)?;
                    let record =
                        DeprecationDoc::record_argument(f.deprecation.as_ref(), &f.display());
                    let tail = tail(f);
                    Some(quote!(#pattern => { #record #body #tail }))
                })
                .collect()
        };
        let mut long = of(&|f| Some((f.long_pattern()?, store(f))));
        long.extend(of(&negated));
        let short = of(&|f| Some((f.short_pattern()?, store(f))));
        (long, short, of(&plus))
    };
    let (long_arms, short_arms, plus_arms) = arms(&|_| true, &record_given);

    let unexpected = quote!(return ::core::result::Result::Err(__arg.unexpected()));
    let subcommands: Vec<&Field> = fields
        .iter()
        .filter(|f| matches!(f.role, Role::Subcommand))
        .collect();
    if let Some(extra) = subcommands.get(1) {
        return Err(syn::Error::new(
            extra.ident.span(),
            "a struct has at most one subcommand field",
        ));
    }
    let subcommand = subcommands.first();
    // A word routes to a subcommand only before any positional is filled.
    let track_filled = subcommand.is_some() && !positionals.is_empty();
    let filled = track_filled.then(|| quote!(__filled = true;));

    // A word no ordinary positional takes: before `--`, it would have reached
    // the `double_dash = "required"` positional if there is one. A hidden one
    // is not named.
    let overflow = match trailing.filter(|t| !t.hide) {
        Some(t) => {
            let display = LitStr::new(&t.display(), Span::call_site());
            quote! {
                return ::core::result::Result::Err(
                    __wa::Error::requires_double_dash(__word.offset, #display),
                )
            }
        }
        None => unexpected.clone(),
    };
    // Or the subcommand's, when it has an external one: that takes a word
    // left over that names no subcommand and is not a flag, and every word
    // after it as typed, so it needs no globals.
    let overflow = match subcommand {
        Some(f) => {
            let ident = slot(&f.ident);
            let ty = subcommand_type(f);
            quote! {
                if <#ty as __wa::Subcommand>::EXTERNAL
                    && !__word.after_separator
                    && !__wa::flag_like(&__word.value)
                    && !<#ty as __wa::Subcommand>::has(&**__word.value)
                {
                    #ident = ::core::option::Option::Some(
                        <#ty as __wa::Subcommand>::parse_subcommand(
                            &**__word.value, __input, &mut (),
                        )?,
                    );
                    break;
                }
                #overflow
            }
        }
        None => overflow,
    };
    let positional_match = if positionals.is_empty() {
        quote!({ #overflow; })
    } else {
        let arms = positionals.iter().enumerate().map(|(i, f)| {
            let ident = slot(&f.ident);
            let display = LitStr::new(&f.display(), Span::call_site());
            // Named as errors name a positional.
            let record = DeprecationDoc::record_argument(
                f.deprecation.as_ref(),
                &format!("<{}>", f.display()),
            );
            let stop = (f.double_dash() == DoubleDash::Automatic || f.stop_flags)
                .then(|| quote!(__input.stop_flags();));
            // Flags may have stopped at the positional before this one. A
            // `--` is then a word, and is still not this one's first value.
            let empty = match &f.kind {
                Kind::Many(_) if f.shape == Shape::OptionalVec => quote!(#ident.is_none()),
                Kind::Many(_) => quote!(#ident.is_empty()),
                _ => quote!(true),
            };
            let separator = (f.double_dash() == DoubleDash::Automatic).then(|| {
                quote! {
                    #i if !__word.after_separator && &**__word.value == b"--" && #empty => {
                        __input.separate();
                    }
                }
            });
            // A numeric positional claims only signed words. A plain word is
            // left to the next positional, even when it looks like digits.
            let decline = f.numeric_numbers.then(|| {
                quote! {
                    if !__wa::flag_like(&__word.value)
                        && !__word.value.first().is_some_and(|__c| *__c == b'+')
                    {
                        __position += 1;
                        continue;
                    }
                }
            });
            let arm = match &f.kind {
                Kind::Optional(ty) | Kind::Required(ty) => {
                    let value = f.word_value(ty, quote!(__word), &display);
                    quote! {
                        #i => {
                            #decline
                            #record
                            #ident = ::core::option::Option::Some(#value);
                            __position += 1;
                            #filled
                            #stop
                        }
                    }
                }
                Kind::Many(ty) => {
                    // An automatic positional's words are all trailing.
                    let delimiter = f.delimiter.filter(|_| {
                        !(dont_delimit_trailing_values && f.double_dash() == DoubleDash::Automatic)
                    });
                    let push = match delimiter {
                        None => f.pushing(|ident| {
                            let value = f.word_value(ty, quote!(__word), &display);
                            // Sized once, for at most every word left: the
                            // usual tail of operands then needs no regrowth.
                            quote! {
                                if #ident.capacity() == 0 {
                                    #ident.reserve_exact(__input.words_left() + 1);
                                }
                                #ident.push(#value);
                            }
                        }),
                        Some(d) => f.pushing(|ident| {
                            let piece = f.word_value(ty, quote!(__piece), &display);
                            let whole = f.word_value(ty, quote!(__word), &display);
                            let whole = dont_delimit_trailing_values.then(|| {
                                quote! {
                                    if __word.after_separator {
                                        #ident.push(#whole);
                                    } else
                                }
                            });
                            quote! {
                                #whole {
                                    for __piece in __word.split(#d) {
                                        #ident.push(#piece);
                                    }
                                }
                            }
                        }),
                    };
                    quote! {
                        #i => {
                            #decline
                            #record
                            #push
                            #filled
                            #stop
                        }
                    }
                }
                Kind::Switch | Kind::Count(_) => {
                    unreachable!("rejected for positionals in `field`")
                }
            };
            quote!(#separator #arm)
        });
        quote! {
            loop {
                match __position {
                    #(#arms)*
                    _ => { #overflow; }
                }
                break;
            }
        }
    };
    let positional_match = match trailing {
        None => positional_match,
        Some(t) => {
            let ident = slot(&t.ident);
            let display = LitStr::new(&t.display(), Span::call_site());
            let store = match &t.kind {
                Kind::Many(ty) => match t.delimiter {
                    None => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__word), &display);
                        quote!(#ident.push(#value);)
                    }),
                    Some(_) if dont_delimit_trailing_values => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__word), &display);
                        quote!(#ident.push(#value);)
                    }),
                    Some(d) => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__piece), &display);
                        quote!(for __piece in __word.split(#d) { #ident.push(#value); })
                    }),
                },
                Kind::Optional(ty) | Kind::Required(ty) => {
                    let value = t.word_value(ty, quote!(__word), &display);
                    quote! {
                        if #ident.is_some() { #unexpected; }
                        #ident = ::core::option::Option::Some(#value);
                    }
                }
                Kind::Switch | Kind::Count(_) => {
                    unreachable!("rejected for positionals in `field`")
                }
            };
            quote! {
                if __word.after_separator {
                    #store
                } else {
                    #positional_match
                }
            }
        }
    };
    // A negative number read for one of this struct's positionals is told
    // apart from one read for the default subcommand.
    let track_number = default_subcommand.is_some()
        && positionals
            .iter()
            .any(|f| f.negative_numbers || f.numeric_numbers);
    // Whether the default subcommand takes a negative number as its first
    // word: a constant, for `NEGATIVE_FIRST` and the lexer.
    let negative_lookup = subcommand
        .zip(default_subcommand.as_ref())
        .map(|(f, name)| {
            let ty = subcommand_type(f);
            let name = LitByteStr::new(name.as_bytes(), Span::call_site());
            quote! {
                ::winnow_args::__private::negative_first(
                    <#ty as ::winnow_args::Subcommand>::NEGATIVE_FIRST,
                    #name,
                )
            }
        });
    // Read as a word where the default subcommand would take it.
    let default_number = negative_lookup.as_ref().map(|lookup| {
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        quote!((#not_filled const { #lookup }))
    });
    // The same, for a default subcommand whose first positional takes a sign.
    let signed_lookup = subcommand
        .zip(default_subcommand.as_ref())
        .map(|(f, name)| {
            let ty = subcommand_type(f);
            let name = LitByteStr::new(name.as_bytes(), Span::call_site());
            quote! {
                ::winnow_args::__private::signed_first(
                    <#ty as ::winnow_args::Subcommand>::SIGNED_FIRST,
                    #name,
                )
            }
        });
    let default_signed = signed_lookup.as_ref().map(|lookup| {
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        quote!((#not_filled const { #lookup }))
    });
    let routes = subcommand.map(|f| {
        let ident = slot(&f.ident);
        let ty = subcommand_type(f);
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        let (global_longs, global_shorts, global_plus) = arms(&Field::is_global, &|f| {
            let record = record_given(f);
            quote!(#record return ::core::result::Result::Ok(__wa::GlobalAns::Bound(true));)
        });
        // The subcommand sees this struct's globals first, those of the structs
        // it flattens, then its ancestors'.
        let flat_globals = flattens.iter().map(|(ident, ty)| {
            let slot = format_ident!("__flat_{}", ident);
            quote! {
                if <#ty as __wa::Flatten>::bind_global(&mut #slot, __arg, __input)? {
                    return ::core::result::Result::Ok(__wa::GlobalAns::Bound(true));
                }
            }
        });
        let flat_lookups = flattens.iter().map(|(ident, ty)| {
            let slot = format_ident!("__flat_{}", ident);
            quote! {
                let __found = <#ty as __wa::Flatten>::global_supplied(&#slot, __long, __short);
                if !__found.name.is_empty() {
                    return ::core::result::Result::Ok(__wa::GlobalAns::Found(__found));
                }
            }
        });
        let flat_shorts = flattens
            .iter()
            .map(|(_, ty)| quote!(.or_else(|| <#ty as __wa::Flatten>::global_short(__c))));
        let (inherit, handler) = if fields.iter().any(Field::is_global) || !flattens.is_empty() {
            let shorts = fields.iter().filter(|f| f.is_global()).flat_map(|f| {
                let takes_value = f.takes_value();
                f.shorts().into_iter().map(move |c| {
                    let c = LitChar::new(c, Span::call_site());
                    quote!((#c, #takes_value))
                })
            });
            // One closure owns the `&mut` to the flattened slots: it binds
            // forwarded flags and answers rule lookups, so the two never
            // borrow a slot at once.
            let setup = quote! {
                let mut __inherit = __wa::inherit(
                    &[#(#shorts),*],
                    |__c| ::core::option::Option::<bool>::None #(#flat_shorts)*,
                    __globals,
                    |__req, __parent| {
                        match __req {
                            __wa::GlobalReq::Bind(__arg, __input) => {
                                match __arg {
                                    __wa::Arg::Long(__flag) => match __flag.name {
                                        #(#global_longs)*
                                        _ => {}
                                    },
                                    __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                                        #(#global_plus)*
                                        _ => {}
                                    },
                                    __wa::Arg::Short(__flag) => match __flag.letter {
                                        #(#global_shorts)*
                                        _ => {}
                                    },
                                    _ => {}
                                }
                                #(#flat_globals)*
                                ::core::result::Result::Ok(
                                    __wa::GlobalAns::Bound(__parent.bind(__arg, __input)?),
                                )
                            }
                            __wa::GlobalReq::Lookup(__long, __short) => {
                                #(#flat_lookups)*
                                ::core::result::Result::Ok(
                                    __wa::GlobalAns::Found(__wa::Supplied::default()),
                                )
                            }
                        }
                    },
                    __SPECS,
                    &__given,
                );
            };
            (setup, quote!(&mut __inherit))
        } else {
            (quote!(), quote!(&mut *__globals))
        };
        // `help a b`: the help of a subcommand, unless one is actually named `help`.
        let help_word = (!disable_help_subcommand).then(|| {
            quote! {
                if &**__word.value == b"help" {
                    return ::core::result::Result::Err(
                        __wa::help_word(<Self as ::winnow_args::Args>::HELP, __input),
                    );
                }
            }
        });
        // This struct's own arguments given so far, each by what the error calls it.
        let conflicts_with = |token: TokenStream2, offset: TokenStream2| {
            let bound = fields
                .iter()
                .filter(|f| !f.is_global() && !f.keywords)
                .filter(|f| matches!(f.role, Role::Flag { .. } | Role::Positional { .. }))
                .map(|f| {
                    let given = if remembers(f, override_self, args_conflicts_with_subcommands) {
                        let state = state_flag(&f.ident);
                        quote!(#state.given())
                    } else {
                        f.has()
                    };
                    let name = f.display();
                    quote! {
                        if #given {
                            return ::core::result::Result::Err(
                                __wa::Error::conflict(#offset, #token, #name),
                            );
                        }
                    }
                });
            quote!(#(#bound)*)
        };
        let conflicts = args_conflicts_with_subcommands.then(|| {
            conflicts_with(
                quote!(::std::string::ToString::to_string(&__word.value)),
                quote!(__word.offset),
            )
        });
        // The default subcommand taken for a line or a flag is a subcommand named too.
        let default_conflicts = |name: &str| {
            args_conflicts_with_subcommands
                .then(|| conflicts_with(quote!(#name), quote!(__input.offset())))
        };
        // Any other word selects the default subcommand, which reads it again as its own.
        let fallback = default_subcommand.as_ref().map(|name| {
            let name = LitByteStr::new(name.as_bytes(), Span::call_site());
            // A generic struct's is checked here; any other's beside it.
            let refused = (!input.generics.params.is_empty()).then(|| {
                let message = DEFAULT_AND_EXTERNAL;
                quote!(const { assert!(!<#ty as __wa::Subcommand>::EXTERNAL, #message) };)
            });
            quote! {
                #refused
                let __sub = {
                    #inherit
                    *__input = __start;
                    <#ty as __wa::Subcommand>::parse_subcommand(#name, __input, #handler)?
                };
                #ident = ::core::option::Option::Some(__sub);
                break;
            }
        });
        // A flag this struct does not take selects it too, and is read again as its own.
        let flag_fallback =
            fallback
                .as_ref()
                .filter(|_| default_subcommand_flags)
                .map(|fallback| {
                    let conflicts = default_subcommand.as_deref().and_then(&default_conflicts);
                    match track_filled {
                        true => quote!(if __filled { #unexpected; } #conflicts #fallback),
                        false => quote!(#conflicts #fallback),
                    }
                });
        // A negative number read for this struct's own positional stays here.
        let number_lookup = match (&negative_lookup, &signed_lookup) {
            (Some(negative), Some(signed)) => quote!(const { #negative || #signed }),
            (Some(negative), None) => quote!(const { #negative }),
            (None, Some(signed)) => quote!(const { #signed }),
            (None, None) => quote!(false),
        };
        let route_fallback =
            if track_number && (negative_lookup.is_some() || signed_lookup.is_some()) {
                quote! {
                    if !__number || #number_lookup {
                        #fallback
                    }
                }
            } else {
                quote!(#fallback)
            };
        let named = quote! {
            if <#ty as __wa::Subcommand>::has(&**__word.value) {
                #conflicts
                let __sub = {
                    #inherit
                    <#ty as __wa::Subcommand>::parse_subcommand(
                        &**__word.value, __input, #handler,
                    )?
                };
                #ident = ::core::option::Option::Some(__sub);
                break;
            }
        };
        let route = if subcommand_precedence_over_arg {
            // A known name wins over a positional already filled, as well as over a flag's values.
            quote! {
                if !__word.after_separator {
                    #named
                    if #not_filled true {
                        #help_word
                        #route_fallback
                    }
                }
            }
        } else {
            quote! {
                if #not_filled !__word.after_separator {
                    #named
                    #help_word
                    #route_fallback
                }
            }
        };
        // A line that took no subcommand, no positional and no `--` runs the
        // default subcommand, with no words: usage's rule.
        let on_empty = default_subcommand
            .as_ref()
            .filter(|_| default_subcommand_on_empty)
            .map(|name| {
                let conflicts = default_conflicts(name);
                let name = LitByteStr::new(name.as_bytes(), Span::call_site());
                let no_positional = track_filled.then(|| quote!(&&!__filled));
                quote! {
                    if #ident.is_none()
                        #no_positional
                        && __input.mode() != ::winnow_args::stream::Mode::Stopped
                    {
                        #conflicts
                        let __sub = {
                            #inherit
                            <#ty as __wa::Subcommand>::parse_subcommand(#name, __input, #handler)?
                        };
                        #ident = ::core::option::Option::Some(__sub);
                    }
                }
            });
        (route, flag_fallback, on_empty)
    });
    let (route, flag_fallback, on_empty) = match routes {
        Some((route, flag_fallback, on_empty)) => (Some(route), flag_fallback, on_empty),
        None => (None, None, None),
    };
    // A new invocation of the same command: positionals start over, flags keep theirs.
    let restart = restart_token.map(|token| {
        let token = LitByteStr::new(token.as_bytes(), Span::call_site());
        let clears = fields.iter().filter(|f| f.is_positional()).map(|f| {
            let slot = slot(&f.ident);
            match f.kind {
                Kind::Many(_) => f.clear(),
                _ => quote!(#slot = ::core::option::Option::None;),
            }
        });
        let position = (!positionals.is_empty()).then(|| quote!(__position = 0;));
        let filled = track_filled.then(|| quote!(__filled = false;));
        quote! {
            if &**__word.value == #token {
                #(#clears)*
                #position
                #filled
                __input.resume_flags();
                continue;
            }
        }
    });
    let sequence_word = sequence_ty.map(|ty| {
        quote! {
            if let ::core::option::Option::Some(__item) =
                <#ty as ::winnow_args::Occurrence>::from_word(&__word)?
            {
                __sequence.push(__item);
                continue;
            }
        }
    });
    let word_arm = quote! {
        __wa::Arg::Word(__word) => {
            #restart
            #route
            #sequence_word
            #positional_match
        }
    };
    let separator_arm = if preserving.is_empty() {
        quote!(__wa::Arg::Separator { .. } => {})
    } else {
        quote! {
            __wa::Arg::Separator { offset: __offset } => {
                if matches!(__position, #(#preserving)|*) {
                    __input.resume_flags();
                    let __word = __wa::Word {
                        value: __wa::BStr::new(b"--"),
                        offset: __offset,
                        after_separator: false,
                    };
                    #positional_match
                }
            }
        }
    };
    let position = (!positionals.is_empty()).then(|| quote!(let mut __position: usize = 0;));
    let filled_slot = track_filled.then(|| quote!(let mut __filled = false;));

    // A negative number is a word where the positional next to fill opts in,
    // unless it spells a declared digit short exactly (`-0` for fd's `--print0`).
    let opted: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.negative_numbers)
        .map(|(i, _)| i)
        .collect();
    let signed_opted: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.numeric_numbers)
        .map(|(i, _)| i)
        .collect();
    let (unknown_slot, unknown_build) = match &unknown {
        Some((ident, ty)) => (
            quote!(let mut __unknown: ::std::vec::Vec<#ty> = ::std::vec::Vec::new();),
            quote!(#ident: __unknown,),
        ),
        None => (quote!(), quote!()),
    };
    let (sequence_slot, sequence_arg, sequence_build) = match &sequence {
        Some((ident, ty)) => (
            // Room for one item a word: a linker's line is mostly inputs.
            quote! {
                let mut __sequence: ::std::vec::Vec<#ty> =
                    ::std::vec::Vec::with_capacity(__input.words_left());
            },
            quote! {
                if let ::core::option::Option::Some(__item) =
                    <#ty as ::winnow_args::Occurrence>::from_arg(&__arg, __input)?
                {
                    __sequence.push(__item);
                } else
            },
            quote!(#ident: __sequence,),
        ),
        None => (quote!(), quote!(), quote!()),
    };
    // A word of several short flags (`-sS`), where the enum wants to know:
    // once its first letter is read, whoever took it, the `bundle` item goes
    // before the items of its letters.
    let bundle_start = sequence_ty.map(|_| {
        quote! {
            let __bundle_word = __input.front();
            let __bundle_start = __input.mode() == ::winnow_args::stream::Mode::Word;
            let __bundle_at = __sequence.len();
        }
    });
    let bundle_end = sequence_ty.map(|ty| {
        quote! {
            if <#ty as ::winnow_args::Occurrence>::BUNDLES
                && __bundle_start
                && matches!(__arg, __wa::Arg::Short(__flag) if !__flag.plus)
                && __input.mode() == ::winnow_args::stream::Mode::Bundle
            {
                let __word = __wa::Word {
                    value: __wa::BStr::new(__bundle_word),
                    offset: __arg.offset(),
                    after_separator: false,
                };
                if let ::core::option::Option::Some(__bundle) =
                    <#ty as ::winnow_args::Occurrence>::from_bundle(&__word)?
                {
                    __sequence.insert(__bundle_at, __bundle);
                }
            }
        }
    });
    // `#[arg(flatten)]` fields: their slots, the flags offered to them after
    // ours, and their values built at the end.
    let flat_slot = |ident: &Ident| format_ident!("__flat_{}", ident);
    let flatten_slots = flattens.iter().map(|(ident, ty)| {
        let slot = flat_slot(ident);
        let guard = quote::quote_spanned! {ty.span()=>
            const _: fn() = ::winnow_args::__private::no_unknown_env::<#ty>;
        };
        quote! {
            #guard
            let mut #slot = <<#ty as __wa::Flatten>::Slots as ::core::default::Default>::default();
        }
    });
    let flatten_arg: TokenStream2 = flattens
        .iter()
        .map(|(ident, ty)| {
            let slot = flat_slot(ident);
            quote!(if <#ty as __wa::Flatten>::bind(&mut #slot, &__arg, __input)? {} else)
        })
        .collect();
    let flatten_build = flattens.iter().map(|(ident, ty)| {
        let slot = flat_slot(ident);
        quote!(#ident: <#ty as __wa::Flatten>::finish(#slot, __input, __globals)?,)
    });
    let flatten_shorts: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| {
            quote! {
                __c if <#ty as __wa::Flatten>::short(__c).is_some() => {
                    <#ty as __wa::Flatten>::short(__c)
                }
            }
        })
        .collect();
    let flatten_longs: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| quote!(|| <#ty as __wa::Flatten>::is_long(__name)))
        .collect();
    // Whether each of our letters takes a value, as `short` answers.
    let own_shorts: Vec<TokenStream2> = fields
        .iter()
        .filter_map(|f| {
            let letters = f.short_pattern()?;
            let takes_value = f.takes_value();
            Some(quote!(#letters => ::core::option::Option::Some(#takes_value),))
        })
        .collect();
    // The long names one dash may spell under `long_only`, and the letters
    // that never start one.
    let own_longs: Vec<String> = fields
        .iter()
        .filter(|f| !f.two_dashes)
        .flat_map(|f| spellings(f).into_iter().map(str::to_owned))
        .collect();
    let prefixes: Vec<u8> = fields
        .iter()
        .filter(|f| f.prefix)
        .filter_map(|f| f.short().map(|c| c as u8))
        .collect();
    let flatten_prefixes = flattens.iter().map(|(_, ty)| {
        quote!(&& !__name.first().is_some_and(|__c| <#ty as __wa::Flatten>::is_prefix(*__c)))
    });
    let lexer = if plus_options {
        quote!(__wa::arg_plus)
    } else {
        quote!(__wa::arg)
    };
    if !plus_options && let Some(f) = fields.iter().find(|f| f.plus.is_some()) {
        return Err(syn::Error::new(
            f.ident.span(),
            "`plus` needs `#[arg(plus_options)]` on the struct",
        ));
    }
    // A `+x` this struct does not take selects the default subcommand as a flag does.
    let plus_unknown = match &flag_fallback {
        Some(fallback) => quote!(#fallback),
        None => quote!(#unexpected;),
    };
    let plus_match = plus_options.then(|| {
        quote! {
            __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                #(#plus_arms)*
                _ => #sequence_arg #flatten_arg if !__globals.bind(&__arg, __input)? { #plus_unknown }
            },
        }
    });
    let own = (!opted.is_empty()).then(|| quote!(matches!(__position, #(#opted)|*)));
    let own_signed =
        (!signed_opted.is_empty()).then(|| quote!(matches!(__position, #(#signed_opted)|*)));
    let use_signed = match (&own_signed, &default_signed) {
        (Some(own), Some(child)) => quote!(#own || #child),
        (Some(own), None) => quote!(#own),
        (None, Some(child)) => quote!(#child),
        (None, None) => quote!(false),
    };
    let opts: Vec<TokenStream2> = own
        .into_iter()
        .chain(default_number)
        .chain(default_signed)
        .chain(own_signed)
        .collect();
    let lex = if opts.is_empty() {
        quote!(#lexer(__input)?)
    } else {
        // Unless it spells a declared short exactly (`-0` for fd's
        // `--print0`): this struct's, a flattened one's or an ancestor's
        // global. A declared `+` digit short wins the same way.
        let digits: Vec<LitChar> = fields
            .iter()
            .filter_map(|f| f.short().filter(char::is_ascii_digit))
            .map(|c| LitChar::new(c, Span::call_site()))
            .collect();
        let plus_digits: Vec<LitChar> = fields
            .iter()
            .filter_map(|f| f.plus.filter(char::is_ascii_digit))
            .map(|c| LitChar::new(c, Span::call_site()))
            .collect();
        let own_digit = (!digits.is_empty()).then(|| quote!(matches!(__digit, #(#digits)|*) ||));
        let own_plus_digit =
            (!plus_digits.is_empty()).then(|| quote!(matches!(__digit, #(#plus_digits)|*) ||));
        let flattened = flattens
            .iter()
            .map(|(_, ty)| quote!(<#ty as __wa::Flatten>::short(__digit).is_some() ||));
        // `__number`: the word was read as a number here, not routed to a
        // default subcommand.
        let found = track_number.then(|| quote!(__number = true;));
        quote! {
            match (#(#opts)||*)
                && !__wa::digit_short(__input.front()).is_some_and(|__digit| {
                    #own_digit #(#flattened)* __globals.short(__digit).is_some()
                })
                && (!(#use_signed)
                    || !__wa::plus_short(__input.front()).is_some_and(|__digit| {
                        #own_plus_digit false
                    }))
            {
                true => match (if #use_signed {
                    __wa::signed_number(__input)
                } else {
                    __wa::number(__input)
                }) {
                    ::core::result::Result::Ok(__word) => {
                        #found
                        __wa::Arg::Word(__word)
                    }
                    ::core::result::Result::Err(_) => #lexer(__input)?,
                },
                false => #lexer(__input)?,
            }
        }
    };
    let start = default_subcommand
        .is_some()
        .then(|| quote!(let __start = *__input;));
    let number_slot = track_number.then(|| quote!(let mut __number = false;));
    let help_on_empty = arg_required_else_help.then(|| {
        quote! {
            if __input.is_empty() {
                return ::core::result::Result::Err(
                    __wa::Error::bare_help(<Self as ::winnow_args::Args>::HELP),
                );
            }
        }
    });
    if default_subcommand.is_some() && subcommand.is_none() {
        return Err(syn::Error::new(
            input.ident.span(),
            "`default_subcommand` needs an `#[arg(subcommand)]` field",
        ));
    }
    if default_subcommand_flags && default_subcommand.is_none() {
        return Err(syn::Error::new(
            input.ident.span(),
            "`default_subcommand_flags` needs `default_subcommand`",
        ));
    }
    if default_subcommand_on_empty && default_subcommand.is_none() {
        return Err(syn::Error::new(
            input.ident.span(),
            "`default_subcommand_on_empty` needs `default_subcommand`",
        ));
    }
    if default_subcommand_on_empty && arg_required_else_help {
        return Err(syn::Error::new(
            input.ident.span(),
            "an empty command line either asks for help or runs the default subcommand, not both",
        ));
    }
    if default_subcommand_help && default_subcommand.is_none() {
        return Err(syn::Error::new(
            input.ident.span(),
            "`default_subcommand_help` needs `default_subcommand`",
        ));
    }
    if flatten_help && subcommand.is_none() {
        return Err(syn::Error::new(
            input.ident.span(),
            "`flatten_help` needs an `#[arg(subcommand)]` field",
        ));
    }
    if dont_delimit_trailing_values
        && !fields
            .iter()
            .any(|f| f.is_positional() && f.delimiter.is_some())
    {
        return Err(syn::Error::new(
            input.ident.span(),
            "`dont_delimit_trailing_values` needs a positional with a `delimiter`",
        ));
    }
    for (set, name) in [
        (subcommand_negates_reqs, "subcommand_negates_reqs"),
        (
            args_conflicts_with_subcommands,
            "args_conflicts_with_subcommands",
        ),
        (
            subcommand_precedence_over_arg,
            "subcommand_precedence_over_arg",
        ),
    ] {
        if set && subcommand.is_none() {
            return Err(syn::Error::new(
                input.ident.span(),
                format!("`{name}` needs an `#[arg(subcommand)]` field"),
            ));
        }
    }
    if subcommand_negates_reqs {
        // Left unset by a subcommand, the field must be able to hold nothing.
        if let Some(f) = fields.iter().find(|f| {
            matches!(f.kind, Kind::Required(_))
                && !matches!(f.role, Role::Subcommand)
                && !f.keywords
                && f.defaults.is_empty()
                && f.default_fn.is_none()
                && f.default_from.is_none()
        }) {
            return Err(syn::Error::new(
                f.ident.span(),
                "with `subcommand_negates_reqs` a required field is an `Option` marked `required`, so a subcommand can leave it unset",
            ));
        }
    }
    if multicall && subcommand.is_none() {
        return Err(syn::Error::new(
            input.ident.span(),
            "`multicall` needs an `#[arg(subcommand)]` field",
        ));
    }
    if default_subcommand_flags && (unknown_flags_value || unknown.is_some() || sequence_unknown) {
        return Err(syn::Error::new(
            input.ident.span(),
            "`default_subcommand_flags` hands an unknown flag to the default subcommand: \
             this struct cannot keep unknown flags too",
        ));
    }
    // `-h`/`--help` and `-V`/`--version`, unless declared or disabled: arms after
    // the struct's own, so a CLI naming its own `--help` keeps it.
    let declares_long = |name: &str| fields.iter().any(|f| f.every_long().contains(&name));
    let declares_short = |c: char| fields.iter().any(|f| f.shorts().contains(&c));
    let help = quote!(<Self as ::winnow_args::Args>::HELP);
    let long_page = !brief_help;
    let help_long = (!disable_help_flag && !declares_long("help")).then(
        || quote!(b"help" => return ::core::result::Result::Err(__wa::Error::help(#help, #long_page)),),
    );
    let help_short = (!disable_help_flag && !disable_help_short && !declares_short('h')).then(
        || quote!('h' => return ::core::result::Result::Err(__wa::Error::help(#help, false)),),
    );
    if long_version.is_some() && version.is_none() {
        return Err(syn::Error::new(
            input.ident.span(),
            "`long_version` needs `version`",
        ));
    }
    let with_version = version.is_some() && !disable_version_flag;
    let version_long = (with_version && !declares_long("version")).then(
        || quote!(b"version" => return ::core::result::Result::Err(__wa::Error::long_version(#help)),),
    );
    let version_short = (with_version && !declares_short('V'))
        .then(|| quote!('V' => return ::core::result::Result::Err(__wa::Error::version(#help)),));
    // The row help prints is `--help`'s: a struct with its own has none.
    let help_flag = help_long.is_some();
    let help_short_flag = help_short.is_some();
    let version_short_flag = version_short.is_some();
    // A flattened struct or a sequence enum may declare `-h`, `--help`, `-V`
    // or `--version` itself (ld's `-h SONAME`): the built-in ones are then
    // tried after them, not as arms before.
    let late = !flattens.is_empty() || sequence.is_some();
    let late_if = |on: bool, test: TokenStream2, error: TokenStream2| {
        (late && on).then(|| quote!(if #test { return ::core::result::Result::Err(#error); } else))
    };
    let late_long: TokenStream2 = [
        late_if(
            help_long.is_some(),
            quote!(__flag.name == b"help"),
            quote!(__wa::Error::help(#help, true)),
        ),
        late_if(
            version_long.is_some(),
            quote!(__flag.name == b"version"),
            quote!(__wa::Error::long_version(#help)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let late_short: TokenStream2 = [
        late_if(
            help_short.is_some(),
            quote!(__flag.letter == 'h'),
            quote!(__wa::Error::help(#help, false)),
        ),
        late_if(
            version_short.is_some(),
            quote!(__flag.letter == 'V'),
            quote!(__wa::Error::version(#help)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let keep = |arm: Option<TokenStream2>| arm.filter(|_| !late);
    let (help_long, help_short) = (keep(help_long), keep(help_short));
    let (version_long, version_short) = (keep(version_long), keep(version_short));

    // An `arg_group` field's members are this struct's flags too: tried in the
    // `_` arms before the sequence, the flattens and the ancestors' globals.
    let group_bind = |long: bool, ret: TokenStream2| -> Vec<TokenStream2> {
        fields
            .iter()
            .filter(|f| f.arg_group.is_some())
            .map(|f| {
                let ety = f.arg_group.as_ref().expect("checked in `field`");
                let slot = slot(&f.ident);
                let seen = seen_flag(&f.ident);
                let many = matches!(f.kind, Kind::Many(_));
                let lookup = if long {
                    quote!(<#ety as ::winnow_args::ArgGroup>::member_by_long(__flag.name))
                } else {
                    quote!(<#ety as ::winnow_args::ArgGroup>::member_by_short(__flag.letter))
                };
                let conflict = (!many).then(|| {
                    quote! {
                        let __bits = #seen & !(1u128 << __i);
                        if __bits != 0 {
                            return ::core::result::Result::Err(__wa::Error::conflict(
                                __input.offset(),
                                __m.display,
                                <#ety as ::winnow_args::ArgGroup>::MEMBERS[__bits.trailing_zeros() as usize].display,
                            ));
                        }
                    }
                });
                let store = |value: TokenStream2| {
                    if many {
                        quote!(#slot.push((__i, __arg.offset(), #value));)
                    } else {
                        quote!(#slot = ::core::option::Option::Some((__i, __arg.offset(), #value));)
                    }
                };
                let store_value = store(quote!(
                    ::core::option::Option::Some(::std::boxed::Box::<[u8]>::from(&**__v))
                ));
                let store_switch = store(quote!(::core::option::Option::None));
                let record_seen = (!many).then(|| quote!(#seen |= 1u128 << __i;));
                quote! {
                    if let ::core::option::Option::Some(__i) = #lookup {
                        let __m = &<#ety as ::winnow_args::ArgGroup>::MEMBERS[__i];
                        if __m.takes_value {
                            let __v = __arg.read_value(__input)?;
                            #conflict
                            #store_value
                        } else {
                            __arg.check_switch()?;
                            #conflict
                            #store_switch
                        }
                        #record_seen
                        #ret
                    } else
                }
            })
            .collect()
    };
    let group_long_binds = group_bind(true, quote!());
    let group_short_binds = group_bind(false, quote!());
    // In a flattened struct's `bind` the match yields `bool`, so a bound
    // member ends its arm with `true`.
    let flat_group_long_binds = group_bind(true, quote!(true));
    let flat_group_short_binds = group_bind(false, quote!(true));

    // `long_only`: `-name` is `--name` for the long names that may take one
    // dash, tried before the word is read as short letters.
    // `unknown_flags = "value"`: a flag-like word naming no flag goes to the
    // positionals whole, never to a subcommand. A bundle of several letters is
    // checked before any binds; a long word or a single letter once no arm or
    // global took it.
    // An `unknown` field takes those words instead of the positionals.
    // Only the first letter of a word reaches the short arm's sink: the bundle
    // check vouched for the letters of a longer one.
    let (lenient_bundle, save_token, unknown_flag) = if unknown_flags_value
        || unknown.is_some()
        || sequence_unknown
    {
        // With nothing to take a word, `positional_match` always returns.
        let next = (!positionals.is_empty() || trailing.is_some()).then(|| quote!(continue;));
        let (sink, sink_next) = match (&unknown, sequence_ty.filter(|_| sequence_unknown)) {
            (_, Some(ty)) => (
                quote! {
                    match <#ty as ::winnow_args::Occurrence>::from_unknown(&__word)? {
                        ::core::option::Option::Some(__item) => __sequence.push(__item),
                        ::core::option::Option::None => {
                            return ::core::result::Result::Err(__wa::Error::unknown_flag(
                                __word.offset,
                                ::std::string::String::from_utf8_lossy(&__word.value),
                            ));
                        }
                    }
                },
                quote!(continue;),
            ),
            (Some((_, ty)), None) => (
                quote!(__unknown.push(__word.convert::<#ty>("<UNKNOWN>")?);),
                quote!(continue;),
            ),
            (None, None) => (
                quote! {
                    let __arg = __wa::Arg::Word(__word);
                    #positional_match
                },
                quote!(#next),
            ),
        };
        let theirs = match sequence_ty {
            Some(ty) => quote! {
                __c => match <#ty as ::winnow_args::Occurrence>::short(__c) {
                    ::core::option::Option::None => __globals.short(__c),
                    __known => __known,
                },
            },
            None => quote!(_ => __globals.short(__c),),
        };
        // Known letters whether their arms come first or late.
        let builtin = help_short_flag
            .then(|| quote!('h' => ::core::option::Option::Some(false),))
            .into_iter()
            .chain(version_short_flag.then(|| quote!('V' => ::core::option::Option::Some(false),)));
        (
            quote! {
                if let ::core::option::Option::Some(__word) = __wa::unknown_bundle(__input, |__c| match __c {
                    #(#own_shorts)*
                    #(#builtin)*
                    #(#flatten_shorts)*
                    #theirs
                }) {
                    #sink
                    #sink_next
                }
            },
            quote!(let __token = __input.front();),
            quote! {
                let __word = __wa::Word {
                    value: __wa::BStr::new(__token),
                    offset: __flag.offset,
                    after_separator: false,
                };
                #sink
            },
        )
    } else {
        let unknown_flag = match &flag_fallback {
            Some(fallback) => quote!(#fallback),
            None => quote!(#unexpected;),
        };
        (quote!(), quote!(), unknown_flag)
    };
    let mut names = Vec::new();
    if long_only {
        names.clone_from(&own_longs);
        names.extend(help_long.is_some().then(|| "help".to_owned()));
        names.extend(version_long.is_some().then(|| "version".to_owned()));
    }
    let long_only_lex =
        long_only && (!names.is_empty() || sequence_ty.is_some() || !flattens.is_empty());
    let lex = if long_only_lex {
        let own = matches_name(&names);
        let (their_names, their_prefixes) = match sequence_ty {
            Some(ty) => (
                quote!(|| <#ty as ::winnow_args::Occurrence>::is_long(__name)),
                quote! {
                    && !__name.first().is_some_and(|__c| {
                        <#ty as ::winnow_args::Occurrence>::PREFIXES.contains(__c)
                    })
                },
            ),
            None => (quote!(), quote!()),
        };
        let not_prefixed = (!prefixes.is_empty()).then(
            || quote!(!matches!(__name.first(), ::core::option::Option::Some(#(#prefixes)|*)) &&),
        );
        quote! {
            match __wa::long_only(__input, |__name| {
                #not_prefixed (#own #their_names #(#flatten_longs)*) #their_prefixes #(#flatten_prefixes)*
            }) {
                ::core::option::Option::Some(__arg) => __arg,
                ::core::option::Option::None => {
                    #lenient_bundle
                    #lex
                }
            }
        }
    } else {
        lex
    };
    let lenient_bundle = if long_only_lex {
        quote!()
    } else {
        lenient_bundle
    };

    let help_version = match &version {
        Some(v) if with_version => quote!(::core::option::Option::Some(#v)),
        _ => quote!(::core::option::Option::None),
    };
    let help_long_version = match &long_version {
        Some(v) if with_version => quote!(::core::option::Option::Some(#v)),
        _ => quote!(::core::option::Option::None),
    };
    let help_items = in_help_order(&fields)
        .into_iter()
        .filter(|f| !matches!(f.role, Role::Subcommand) && f.arg_group.is_none())
        .map(|f| f.help_item());
    let (help_subcommands, subcommand_required, help_external) = match subcommand {
        Some(f) => {
            let ty = subcommand_type(f);
            (
                quote!(<#ty as ::winnow_args::Args>::HELP.subcommands),
                matches!(f.kind, Kind::Required(_)),
                quote!(<#ty as ::winnow_args::Args>::HELP.external_subcommands),
            )
        }
        None => (quote!(&[]), false, quote!(false)),
    };

    let env_fallbacks: Vec<TokenStream2> = fields
        .iter()
        .map(|f| f.fallback(true, rules.is_displaced(&fields, f)))
        .collect();
    let default_fallbacks: Vec<TokenStream2> = fields
        .iter()
        .map(|f| f.fallback(false, rules.is_displaced(&fields, f)))
        .collect();
    let exclusive = rules.exclusive(&fields, &groups, &flattens);
    let supplied = rules.supplied(&fields);
    let default_ifs = rules.default_ifs(&fields);
    let default_froms = default_froms(&fields, &rules, !input.generics.params.is_empty())?;
    let negated = subcommand_negates_reqs
        .then(|| subcommand.map(|f| slot(&f.ident)))
        .flatten()
        .map(|ident| quote!(#ident.is_none()));
    let required = rules.required(&fields, &groups, &flattens, negated.as_ref());
    let build = fields.iter().map(|f| {
        let ident = &f.ident;
        let slot = slot(ident);
        if let Some(ety) = &f.arg_group {
            let build_one = quote! {
                {
                    let __w: ::core::option::Option<&[u8]> = __v.as_deref();
                    <#ety as ::winnow_args::ArgGroup>::from_member(__i, __w).map_err(|__e| {
                        __wa::Error::invalid_value(
                            __o,
                            <#ety as ::winnow_args::ArgGroup>::MEMBERS[__i].display,
                            __w.unwrap_or(b""),
                            __e,
                        )
                    })?
                }
            };
            match &f.kind {
                Kind::Many(_) => quote! {
                    #ident: #slot
                        .into_iter()
                        .map(|(__i, __o, __v)| -> ::core::result::Result<_, __wa::Error> {
                            ::core::result::Result::Ok(#build_one)
                        })
                        .collect::<::core::result::Result<::std::vec::Vec<_>, _>>()?
                },
                Kind::Required(_) => {
                    quote! {
                        #ident: match #slot {
                            ::core::option::Option::Some((__i, __o, __v)) => #build_one,
                            ::core::option::Option::None => {
                                return ::core::result::Result::Err(
                                    __wa::Error::missing_one_of(
                                        __input.offset(),
                                        <#ety as ::winnow_args::ArgGroup>::NAME,
                                        <#ety as ::winnow_args::ArgGroup>::DISPLAYS,
                                    ),
                                );
                            }
                        }
                    }
                }
                _ => quote! {
                    #ident: match #slot {
                        ::core::option::Option::Some((__i, __o, __v)) => {
                            ::core::option::Option::Some(#build_one)
                        }
                        ::core::option::Option::None => ::core::option::Option::None,
                    }
                },
            }
        } else {
            match &f.kind {
                Kind::Required(ty) if f.keywords => {
                    let display = LitStr::new(&f.display(), Span::call_site());
                    quote!(#ident: __wa::keywords::<#ty>(&#slot, #display, __input.offset())?)
                }
                Kind::Switch if f.negate.is_some() => quote!(#ident: #slot.unwrap_or(false)),
                Kind::Switch | Kind::Count(_) | Kind::Optional(_) | Kind::Many(_) => {
                    quote!(#ident: #slot)
                }
                Kind::Required(_) => {
                    let display = LitStr::new(&f.display(), Span::call_site());
                    let error = match f.role {
                        Role::Positional { .. } => {
                            quote!(__wa::Error::missing_argument(__input.offset(), #display))
                        }
                        Role::Flag { .. } => {
                            quote!(__wa::Error::missing_required(__input.offset(), #display))
                        }
                        Role::Subcommand => {
                            quote!(__wa::Error::missing_subcommand(__input.offset()))
                        }
                    };
                    quote! {
                        #ident: match #slot {
                            ::core::option::Option::Some(v) => v,
                            ::core::option::Option::None => {
                                return ::core::result::Result::Err(#error);
                            }
                        }
                    }
                }
            }
        }
    });
    let build: Vec<TokenStream2> = build.collect();
    // Every field read once after building, so a flag accepted and ignored on
    // purpose (`pwd -L`) is not dead code in the user's crate. No runtime work
    // after optimization.
    let field_reads: Vec<TokenStream2> = fields
        .iter()
        .map(|f| &f.ident)
        .chain(skipped.iter().copied())
        .chain(sequence.iter().chain(&unknown).map(|(ident, _)| ident))
        .chain(flattens.iter().map(|(ident, _)| ident))
        .map(|ident| quote!(let _ = &__built.#ident;))
        .collect();
    let flatten_build: Vec<TokenStream2> = flatten_build.collect();
    // Flags only: no positionals, subcommand, `sequence`, `unknown`,
    // keywords or generics.
    let flattenable = positionals.is_empty()
        && trailing.is_none()
        && subcommand.is_none()
        && sequence.is_none()
        && unknown.is_none()
        && !unknown_flags_value
        && input.generics.params.is_empty()
        && !fields.iter().any(|f| f.keywords);
    let flatten_impl = flattenable.then(|| {
        let no_unknown_env_impl = unknown_env_field.is_none().then(|| {
            quote! {
                #[automatically_derived]
                impl ::winnow_args::__private::NoUnknownEnv for #name {}
            }
        });
        let vis = &input.vis;
        let slots_name = format_ident!("__{}WinnowArgsSlots", name);
        let nested: Vec<(Ident, &Type)> = flattens
            .iter()
            .map(|(ident, ty)| (flat_slot(ident), ty))
            .collect();
        let decls = slot_parts.iter().map(|(ident, ty, _)| quote!(#ident: #ty,));
        let inits = slot_parts
            .iter()
            .map(|(ident, _, init)| quote!(#ident: #init,));
        let all: Vec<&Ident> = slot_parts
            .iter()
            .map(|(ident, _, _)| ident)
            .chain(nested.iter().map(|(n, _)| n))
            .collect();
        let names: Vec<TokenStream2> = all.iter().map(|ident| quote!(#ident,)).collect();
        let mutable: Vec<TokenStream2> = all.iter().map(|ident| quote!(mut #ident,)).collect();
        let nested_decls = nested.iter().map(|(n, ty)| {
            quote!(#n: <#ty as ::winnow_args::__private::Flatten>::Slots,)
        });
        let nested_inits = nested.iter().map(
            |(n, _)| quote!(#n: ::core::default::Default::default(),),
        );
        let (bind_long, bind_short, bind_plus) = arms(&|_| true, &|_| quote!(true));
        // The same for the `global` ones alone: what a subcommand of the
        // struct that flattens these is offered.
        let (global_long, global_short, global_plus) = arms(&Field::is_global, &|_| quote!(true));
        let global_nested: TokenStream2 = nested
            .iter()
            .map(|(n, ty)| {
                quote!(if <#ty as __wa::Flatten>::bind_global(&mut #n, &__arg, __input)? { true } else)
            })
            .collect();
        let global_letters = fields.iter().filter(|f| f.is_global()).filter_map(|f| {
            let letters = f.short_pattern()?;
            let takes_value = f.takes_value();
            Some(quote!(#letters => ::core::option::Option::Some(#takes_value),))
        });
        let nested_global_letters = nested
            .iter()
            .map(|(_, ty)| quote!(.or_else(|| <#ty as __wa::Flatten>::global_short(__c))));
        let bind_nested: TokenStream2 = nested
            .iter()
            .map(|(n, ty)| {
                quote!(if <#ty as __wa::Flatten>::bind(&mut #n, &__arg, __input)? { true } else)
            })
            .collect();
        // A `+x` word is offered to the `+` arms only, here and below.
        let plus = if plus_options {
            quote! {
                __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                    #(#bind_plus)*
                    _ => #bind_nested { false }
                },
            }
        } else {
            quote!(__wa::Arg::Short(__flag) if __flag.plus => #bind_nested { false },)
        };
        let own_longs = matches_name(&own_longs);
        let own_prefixes = if prefixes.is_empty() {
            quote!(false)
        } else {
            quote!(matches!(__c, #(#prefixes)|*))
        };
        let nested_prefixes = nested
            .iter()
            .map(|(_, ty)| quote!(|| <#ty as __wa::Flatten>::is_prefix(__c)));
        let supplied_method = flatten_supplied(&fields, &flattens, &slots_name, &rules, false);
        let global_supplied_method = (has_globals || !flattens.is_empty()).then(|| {
            flatten_supplied(&fields, &flattens, &slots_name, &rules, true)
        });
        quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #[allow(clippy::all, clippy::pedantic, clippy::nursery, clippy::restriction)]
            #vis struct #slots_name {
                #(#decls)*
                #(#nested_decls)*
            }

            #[automatically_derived]
            impl ::core::default::Default for #slots_name {
                fn default() -> Self {
                    Self {
                        #(#inits)*
                        #(#nested_inits)*
                    }
                }
            }

            #[allow(
                unused_mut,
                unused_variables,
                unreachable_code,
                clippy::all,
                clippy::pedantic,
                clippy::nursery,
                clippy::restriction
            )]
            #no_unknown_env_impl

            #[automatically_derived]
            impl ::winnow_args::__private::Flatten for #name {
                type Slots = #slots_name;

                #supplied_method
                #global_supplied_method

                fn bind<'__i>(
                    __slots: &mut #slots_name,
                    __arg: &::winnow_args::Arg<'__i>,
                    __input: &mut ::winnow_args::Argv<'__i>,
                ) -> ::core::result::Result<bool, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let __arg = *__arg;
                    let #slots_name { #(#mutable)* } = ::core::mem::take(__slots);
                    let __bound = match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#bind_long)*
                            _ => #(#flat_group_long_binds)* #bind_nested { false }
                        },
                        #plus
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#bind_short)*
                            _ => #(#flat_group_short_binds)* #bind_nested { false }
                        },
                        _ => false,
                    };
                    *__slots = #slots_name { #(#names)* };
                    ::core::result::Result::Ok(__bound)
                }

                fn short(__c: char) -> ::core::option::Option<bool> {
                    use ::winnow_args::__private as __wa;
                    match __c {
                        #(#own_shorts)*
                        #(#flatten_shorts)*
                        _ => ::core::option::Option::None,
                    }
                }

                fn bind_global<'__i>(
                    __slots: &mut #slots_name,
                    __arg: &::winnow_args::Arg<'__i>,
                    __input: &mut ::winnow_args::Argv<'__i>,
                ) -> ::core::result::Result<bool, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let __arg = *__arg;
                    let #slots_name { #(#mutable)* } = ::core::mem::take(__slots);
                    let __bound = match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#global_long)*
                            _ => #global_nested { false }
                        },
                        __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                            #(#global_plus)*
                            _ => #global_nested { false }
                        },
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#global_short)*
                            _ => #global_nested { false }
                        },
                        _ => false,
                    };
                    *__slots = #slots_name { #(#names)* };
                    ::core::result::Result::Ok(__bound)
                }

                fn global_short(__c: char) -> ::core::option::Option<bool> {
                    use ::winnow_args::__private as __wa;
                    let __own = match __c {
                        #(#global_letters)*
                        _ => ::core::option::Option::None,
                    };
                    __own #(#nested_global_letters)*
                }

                fn is_prefix(__c: u8) -> bool {
                    use ::winnow_args::__private as __wa;
                    #own_prefixes #(#nested_prefixes)*
                }

                fn is_long(__name: &[u8]) -> bool {
                    use ::winnow_args::__private as __wa;
                    #own_longs #(#flatten_longs)*
                }

                fn finish(
                    __slots: #slots_name,
                    __input: &::winnow_args::Argv<'_>,
                    __globals: &mut dyn ::winnow_args::Globals,
                ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let #slots_name { #(#mutable)* } = __slots;
                    #(#env_fallbacks)*
                    #exclusive
                    #supplied
                    #default_ifs
                    #(#default_fallbacks)*
                    #default_froms
                    #required
                    let __built = Self {
                        #(#build,)*
                        #(#skipped: ::core::default::Default::default(),)*
                        #(#flatten_build)*
                    };
                    #(#field_reads)*
                    #validate
                    ::core::result::Result::Ok(__built)
                }
            }
        }
    });
    let own_items = quote!(&[#(#help_items),*]);
    // A `+x` variant is read only with `plus_options`.
    let plus_needed = sequence_ty.filter(|_| !plus_options).map(|ty| {
        quote! {
            const _: () = assert!(
                !<#ty as ::winnow_args::Occurrence>::PLUS,
                "the sequence enum has a `plus` variant: `+x` is read only with `#[arg(plus_options)]` on this struct",
            );
        }
    });
    // A sequence enum with a positional variant takes every word.
    let positional_clash = sequence_ty
        .filter(|_| !positionals.is_empty() || trailing.is_some())
        .map(|ty| {
            quote! {
                const _: () = assert!(
                    !<#ty as ::winnow_args::Occurrence>::POSITIONAL,
                    "the sequence enum has a positional variant, which takes every word: this struct's positionals would never be filled",
                );
            }
        });
    // Ours, then the flattened structs', then the sequence enum's.
    let more: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| quote!(<#ty as ::winnow_args::Args>::HELP.items))
        .chain(
            sequence_ty
                .iter()
                .map(|ty| quote!(<#ty as ::winnow_args::Occurrence>::ITEMS)),
        )
        .chain(fields.iter().filter_map(|f| {
            f.arg_group
                .as_ref()
                .map(|ety| quote!(<#ety as ::winnow_args::ArgGroup>::ITEMS))
        }))
        .collect();
    let items = if more.is_empty() {
        own_items
    } else {
        quote!({
            const __OWN: &[::winnow_args::help::Item] = #own_items;
            const _: () = assert!(
                !::winnow_args::help::items_clash(&[__OWN, #(#more),*]),
                "a flattened struct, the sequence enum or an `arg_group` member declares a flag that this struct, or another of them, also declares",
            );
            #positional_clash
            #plus_needed
            const __N: usize = __OWN.len() #(+ #more.len())*;
            const __ALL: [::winnow_args::help::Item; __N] = ::winnow_args::__private::concat_items::<__N>(
                &[__OWN, #(#more),*],
            );
            &__ALL
        })
    };
    let help_default = opt_str(default_subcommand.as_deref());
    let help_examples = examples.iter().map(|[code, header, help]| {
        let (header, help) = (text(header), text(help));
        quote!(::winnow_args::help::Example { code: #code, header: #header, help: #help })
    });
    let help_examples: Vec<TokenStream2> = help_examples.collect();
    let help_env_vars = env_vars.iter().map(|env| {
        // The name and the choices are not prose: `env_var!` finds and checks
        // a variable by them, with or without `help-text`.
        let name = &env.name;
        let help = text(&env.help);
        let long_help = text(&env.long_help);
        let default_note = text(&env.default_note);
        let deprecated = match &env.deprecated {
            None => quote!(::core::option::Option::None),
            Some((message, warn_at, remove_at)) => {
                let message = text(message);
                let warn_at = opt_str(warn_at.as_deref());
                let remove_at = opt_str(remove_at.as_deref());
                quote! {
                    ::core::option::Option::Some({
                        const __DEPRECATION: ::winnow_args::warn::Deprecation =
                            ::winnow_args::warn::Deprecation::new(#message, #warn_at, #remove_at);
                        &__DEPRECATION
                    })
                }
            }
        };
        let hide = env.hide;
        let in_short_help = env.in_short_help;
        let choices = &env.choices;
        let choice_help = env.choice_help.iter().map(|h| text(h)).collect::<Vec<_>>();
        let hide_choices = env.hide_choices;
        quote! {
            ::winnow_args::help::EnvVar {
                name: #name,
                help: #help,
                long_help: #long_help,
                default_note: #default_note,
                deprecated: #deprecated,
                hide: #hide,
                in_short_help: #in_short_help,
                choices: &[#(#choices),*],
                choice_help: &[#(#choice_help),*],
                hide_choices: #hide_choices,
            }
        }
    });
    let help_env_vars: Vec<TokenStream2> = help_env_vars.collect();
    // The default `parse_words` judges the variables, decided at compile
    // time. Only a struct with an `unknown_env` field writes its own, to fill
    // it; a policy, its own or a flattened struct's, must give it something.
    let judge_unknown = unknown_env_field.map(|(ident, ty)| {
        let kept = quote::quote_spanned! {ty.span()=>
            ::core::iter::FromIterator::from_iter(
                ::winnow_args::__private::unknown_env(<Self as ::winnow_args::Args>::help_data())?,
            )
        };
        let assert_policy = unknown_env.is_none().then(|| {
            quote::quote_spanned! {ident.span()=>
                const {
                    ::core::assert!(
                        !<Self as ::winnow_args::Args>::HELP.unknown_env.is_empty(),
                        "an `unknown_env` field needs `#[arg(unknown_env(prefix = \"…\"))]` on the struct or a struct it flattens",
                    )
                };
            }
        });
        quote! {
            fn parse_words(
                words: &[&::winnow_args::BStr],
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                #assert_policy
                let mut parsed = <Self as ::winnow_args::Args>::parse_argv(
                    &mut ::winnow_args::Argv::new(words),
                )
                .map_err(|error| {
                    error.suggested(<Self as ::winnow_args::Args>::help_data())
                })?;
                parsed.#ident = #kept;
                ::core::result::Result::Ok(parsed)
            }
        }
    });
    let help_unknown_env = match &unknown_env {
        Some((prefix, check)) => {
            // A closure becomes a `fn` only where the type is stated.
            let check = match check {
                Some(check) => quote!(::core::option::Option::Some({
                    const __CHECK: fn(&str, &::std::ffi::OsStr) -> ::winnow_args::env::Verdict = #check;
                    __CHECK
                })),
                None => quote!(::core::option::Option::None),
            };
            quote!(&[::winnow_args::help::UnknownEnv {
                prefix: #prefix,
                check: #check,
            }])
        }
        None => quote!(&[]),
    };
    // Ours first: of two policies with one prefix, the first judges.
    let help_unknown_env = with_flattened(
        help_unknown_env,
        &flattens,
        quote!(unknown_env),
        quote!(::winnow_args::help::UnknownEnv),
        quote!(concat_unknown_env),
    );
    let help_env_vars = with_flattened(
        quote!(&[#(#help_env_vars),*]),
        &flattens,
        quote!(env_vars),
        quote!(::winnow_args::help::EnvVar),
        quote!(concat_env_vars),
    );
    // Ours first: what this struct says of a heading is what is read.
    let own_headings = headings.iter().map(|(title, help)| {
        let help = text(help);
        quote!(::winnow_args::help::Heading { title: #title, help: #help })
    });
    let own_headings = quote!(&[#(#own_headings),*]);
    let help_headings = with_flattened(
        own_headings,
        &flattens,
        quote!(headings),
        quote!(::winnow_args::help::Heading),
        quote!(concat_headings),
    );
    let mut spec_checks = Vec::new();
    if let Some(f) = subcommand.filter(|_| default_subcommand.is_some())
        && input.generics.params.is_empty()
    {
        let (ty, message) = (subcommand_type(f), DEFAULT_AND_EXTERNAL);
        spec_checks.push(quote! {
            const _: () = assert!(!<#ty as ::winnow_args::Subcommand>::EXTERNAL, #message);
        });
    }
    spec_checks.extend(
        fields
            .iter()
            .filter(|field| field.choices_open)
            .filter_map(|field| {
                let ty = value_type(field)?;
                let names_parameter = |tokens: TokenStream2| {
                    let text = tokens.to_string();
                    input.generics.type_params().any(|p| {
                        text.split(|c: char| !(c.is_alphanumeric() || c == '_'))
                            .any(|word| p.ident == word)
                    })
                };
                if names_parameter(quote!(#ty)) {
                    return None;
                }
                Some(quote::quote_spanned! {ty.span()=>
                    const _: () = ::core::assert!(
                        <#ty as ::winnow_args::FromArg>::CHOICES.is_empty(),
                        "`choices_strict = false` is for a type that takes any text: this one has choices of its own",
                    );
                })
            }),
    );
    // Its first word takes a negative number where its first positional opts
    // in, or where its default subcommand's first word does, at any depth.
    let own_negative = positionals.first().is_some_and(|f| f.negative_numbers);
    let negative_first = match (own_negative, negative_lookup) {
        (true, _) => Some(quote!(
            const NEGATIVE_FIRST: bool = true;
        )),
        (false, Some(default)) => Some(quote!(const NEGATIVE_FIRST: bool = #default;)),
        (false, None) => None,
    };
    let own_signed = positionals.first().is_some_and(|f| f.numeric_numbers);
    let signed_first = match (own_signed, signed_lookup) {
        (true, _) => Some(quote!(
            const SIGNED_FIRST: bool = true;
        )),
        (false, Some(default)) => Some(quote!(const SIGNED_FIRST: bool = #default;)),
        (false, None) => None,
    };
    let filed = filed(input)?;
    let identity = spec::identity(input.ident.span(), &filed);
    if spec::enabled() {
        spec_checks.extend(
            fields
                .iter()
                .filter(|field| field.arg_group.is_none())
                .filter_map(|field| {
                    spec_check(&input.generics, choices_type(field), field.spec.as_ref())
                        .or_else(|| spec_check_stated(&input.generics, field))
                }),
        );
        // The name stated on a `flatten` or `sequence` field, which `field`
        // does not read.
        let stated = |ident: &Ident| {
            let field = named.iter().find(|f| f.ident.as_ref() == Some(ident));
            field.map_or(Ok(None), |f| spec_name(&f.attrs))
        };
        let mut link = |kind: TokenStream2, stated: Option<String>, ty: &Type| {
            let name = spec_type(stated, ty)?;
            spec_checks.extend(spec_filed(&input.generics, kind, ty, &name));
            syn::Result::Ok(name)
        };
        for field in fields.iter().filter(|field| field.keywords) {
            if let Kind::Required(ty) = &field.kind {
                link(quote!(Args), field.spec.clone(), ty)?;
            }
        }
        let mut items = Vec::new();
        let mut groups = Vec::new();
        for field in in_help_order(&fields) {
            if matches!(field.role, Role::Subcommand) {
                continue;
            }
            if let Some(ty) = &field.arg_group {
                // Its members go after the own items, as in help.
                groups.push(link(quote!(ArgGroup), field.spec.clone(), ty)?);
                continue;
            }
            items.push(spec_item(field)?);
        }
        let flatten = flattens
            .iter()
            .map(|(ident, ty)| link(quote!(Args), stated(ident)?, ty))
            .collect::<syn::Result<Vec<_>>>()?;
        let sequence = sequence
            .as_ref()
            .map(|(ident, ty)| link(quote!(Occurrence), stated(ident)?, ty))
            .transpose()?;
        let subcommand_ty = subcommand
            .map(|field| {
                link(
                    quote!(Subcommand),
                    field.spec.clone(),
                    subcommand_type(field),
                )
            })
            .transpose()?;
        spec::write_args(
            input.ident.span(),
            &spec::ArgsDoc {
                ident: filed.clone(),
                name: program_name.clone(),
                about: about_text,
                long_about: long_about_text,
                after_help: after_text,
                after_long_help: after_long_text,
                before_help: before_text,
                before_long_help: before_long_text,
                usage: usage_text,
                surface: surface.clone(),
                available_if: available_if.clone(),
                package_version: with_version.then(|| version_text.clone()),
                author: author.clone(),
                items,
                flatten,
                groups,
                sequence,
                subcommand: subcommand_ty,
                subcommand_required,
                help_flag,
                help_short: help_short_flag,
                brief_help,
                long_only,
                unknown_flags_value,
                multicall,
                default_subcommand,
                examples,
                headings,
                effect,
                outputs,
                exit_codes,
                env_vars,
            },
        )?;
    }

    Ok(quote! {
        #(#spec_checks)*
        #(#cross_checks)*
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Args for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;
            #negative_first
            #signed_first

            // Compiled here and never inlined, so a program in another crate has
            // no copy of the help.
            #[inline(never)]
            fn help_data() -> &'static ::winnow_args::help::Command {
                <Self as ::winnow_args::Args>::HELP
            }

            const HELP: &'static ::winnow_args::help::Command = &::winnow_args::help::Command {
                name: #program_name,
                about: #about,
                long_about: #long_about,
                after_help: #after_help,
                after_long_help: #after_long_help,
                before_help: #before_help,
                before_long_help: #before_long_help,
                usage: #usage,
                items: #items,
                subcommands: #help_subcommands,
                subcommand_required: #subcommand_required,
                help_flag: #help_flag,
                help_short: #help_short_flag,
                version: #help_version,
                long_version: #help_long_version,
                default_subcommand: #help_default,
                default_subcommand_flags: #default_subcommand_flags,
                default_subcommand_help: #default_subcommand_help,
                flatten_help: #flatten_help,
                examples: &[#(#help_examples),*],
                headings: #help_headings,
                env_vars: #help_env_vars,
                multicall: #multicall,
                external_subcommands: #help_external,
                brief_help: #brief_help,
                unknown_env: #help_unknown_env,
            };

            #judge_unknown

            fn parse_argv_with(
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                #specs_const
                #global_cap
                #given_decl
                #(#slots)*
                #sequence_slot
                #unknown_slot
                #(#flatten_slots)*
                #position
                #filled_slot
                #help_on_empty
                while !__input.is_empty() {
                    #start
                    #lenient_bundle
                    #save_token
                    #bundle_start
                    #number_slot
                    let __arg = #lex;
                    match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#long_arms)*
                            #help_long
                            #version_long
                            _ => #(#group_long_binds)* #sequence_arg #flatten_arg #late_long if !__globals.bind(&__arg, __input)? { #unknown_flag },
                        },
                        #plus_match
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#short_arms)*
                            #help_short
                            #version_short
                            _ => #(#group_short_binds)* #sequence_arg #flatten_arg #late_short if !__globals.bind(&__arg, __input)? { #unknown_flag },
                        },
                        #separator_arm
                        #word_arm
                    }
                    #bundle_end
                }
                #on_empty
                #(#env_fallbacks)*
                #exclusive
                #supplied
                #default_ifs
                #(#default_fallbacks)*
                #default_froms
                #required
                let __built = Self {
                    #(#build,)*
                    #(#skipped: ::core::default::Default::default(),)*
                    #sequence_build
                    #unknown_build
                    #(#flatten_build)*
                };
                #(#field_reads)*
                #validate
                ::core::result::Result::Ok(__built)
            }
        }

        #flatten_impl
    })
}

/// A struct-level `group("name", required, multiple)`.
struct Group {
    name: String,
    required: bool,
    multiple: bool,
    /// Said in place of the default message: `{0}` and `{1}` are two members
    /// given, or the group's name and its members when none was.
    message: Option<String>,
}

/// What a flag given twice does.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum OverrideSelf {
    #[default]
    Last,
    First,
    Error,
}

impl OverrideSelf {
    fn parse(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<OverrideSelf> {
        let lit = lit_text(meta.value()?)?;
        match lit.value().as_str() {
            "last" => Ok(OverrideSelf::Last),
            "first" => Ok(OverrideSelf::First),
            "error" => Ok(OverrideSelf::Error),
            _ => Err(syn::Error::new(
                lit.span(),
                "expected \"last\", \"first\" or \"error\"",
            )),
        }
    }
}

/// `#[arg(...)]` on the struct: options declared there rather than on a field.
#[derive(Default)]
struct StructOptions {
    /// What a flag of this struct given twice does, unless it says.
    override_self: Option<OverrideSelf>,
    /// A subcommand being chosen leaves this struct's requirements unmet.
    subcommand_negates_reqs: bool,
    /// This struct's own flags and positionals exclude a subcommand.
    args_conflicts_with_subcommands: bool,
    /// A word naming a subcommand ends a variadic flag or positional.
    subcommand_precedence_over_arg: bool,
    /// A positional's `delimiter` splits nothing after `--`.
    dont_delimit_trailing_values: bool,
    groups: Vec<Group>,
    /// The word that starts a new invocation of this command.
    restart_token: Option<String>,
    /// The subcommand a word naming none selects.
    default_subcommand: Option<String>,
    /// A flag this struct does not take selects it too.
    default_subcommand_flags: bool,
    /// Its page follows this struct's.
    default_subcommand_help: bool,
    /// An empty command line runs it.
    default_subcommand_on_empty: bool,
    /// Each subcommand's usage, description and arguments replace the list.
    flatten_help: bool,
    /// The heading of the fields that name none.
    next_help_heading: Option<String>,
    /// What is said under a heading: its title and the paragraph.
    headings: Vec<(String, String)>,
    /// The audience this command is for, as the program's own name for it.
    surface: Option<String>,
    /// Conditions under which the command is available.
    available_if: Vec<String>,
    /// Command lines to try: the line, its header and what it does.
    examples: Vec<[String; 3]>,
    /// What running it does, for the documentation.
    effect: Option<String>,
    /// The forms its output takes, for the documentation.
    outputs: Vec<spec::OutputDoc>,
    /// What each exit status means, for the documentation.
    exit_codes: Vec<(u8, String)>,
    /// Each an environment variable the command documents but no flag reads.
    env_vars: Vec<spec::EnvDoc>,
    /// A bare invocation asks for help.
    arg_required_else_help: bool,
    /// Called with the built struct, before it is returned.
    validate: Option<syn::Expr>,
    /// The program name for the usage line; `argv[0]` when empty.
    name: String,
    /// `-V`/`--version` text: a constant, or `CARGO_PKG_VERSION`.
    version: Option<TokenStream2>,
    /// `version` for the pages: empty when it is a constant they cannot read.
    version_text: String,
    /// The authors, for the pages: a literal, or `CARGO_PKG_AUTHORS`.
    author: Option<String>,
    /// Help text around the lists; `about`/`long_about` default to the doc comment.
    about: Option<Said>,
    long_about: Option<Said>,
    after_help: Said,
    after_long_help: Said,
    before_help: Said,
    before_long_help: Said,
    /// Usage lines in place of the made one.
    usage: Said,
    /// What `--version` prints in place of `version`: a constant.
    long_version: Option<TokenStream2>,
    disable_help_flag: bool,
    /// Help is `--help` alone, `-h` left undeclared (bash's builtins).
    disable_help_short: bool,
    /// `--help` prints the short page, as `-h` does.
    brief_help: bool,
    disable_version_flag: bool,
    disable_help_subcommand: bool,
    /// An unknown flag-like word is a positional value.
    unknown_flags_value: bool,
    /// GNU's `getopt_long_only`: a long name may be spelled with one dash.
    long_only: bool,
    /// `+abc` is a bundle of `+` options (`set +eu`), for fields with `plus`.
    plus_options: bool,
    /// Run under a subcommand's name, the program is that subcommand.
    multicall: bool,
    /// `unknown_env(prefix = "…", check = …)`: the prefix and the check.
    unknown_env: Option<(String, Option<syn::Expr>)>,
}

fn struct_options(input: &DeriveInput) -> syn::Result<StructOptions> {
    let mut options = StructOptions::default();
    for attr in input.attrs.iter().filter(|a| is_ours(a)) {
        attr.parse_nested_meta(|meta| {
            if skip_spec(&meta)? {
                return Ok(());
            }
            if meta.path.is_ident("restart_token") {
                options.restart_token = Some(lit_text(meta.value()?)?.value());
                return Ok(());
            }
            if meta.path.is_ident("default_subcommand") {
                options.default_subcommand = Some(lit_text(meta.value()?)?.value());
                return Ok(());
            }
            if meta.path.is_ident("default_subcommand_flags") {
                options.default_subcommand_flags = true;
                return Ok(());
            }
            if meta.path.is_ident("default_subcommand_on_empty") {
                options.default_subcommand_on_empty = true;
                return Ok(());
            }
            if meta.path.is_ident("default_subcommand_help") {
                options.default_subcommand_help = true;
                return Ok(());
            }
            if meta.path.is_ident("flatten_help") {
                options.flatten_help = true;
                return Ok(());
            }
            if meta.path.is_ident("verbatim_doc_comment") {
                return Ok(());
            }
            if meta.path.is_ident("next_help_heading") {
                options.next_help_heading = Some(lit_text(meta.value()?)?.value());
                return Ok(());
            }
            if meta.path.is_ident("heading") {
                let (title, [help]) = titled(&meta, ["help"])?;
                options.headings.push((title, help));
                return Ok(());
            }
            if meta.path.is_ident("surface") {
                options.surface = Some(lit_text(meta.value()?)?.value());
                return Ok(());
            }
            if meta.path.is_ident("available_if") {
                options.available_if.extend(aliases(&meta)?);
                return Ok(());
            }
            if meta.path.is_ident("effect") {
                options.effect = Some(effect_name(&meta)?);
                return Ok(());
            }
            if meta.path.is_ident("output") {
                let content;
                syn::parenthesized!(content in meta.input);
                let mut output = spec::OutputDoc {
                    name: lit_text(&content)?.value(),
                    default: false,
                    framing: String::new(),
                    help: String::new(),
                };
                while !content.is_empty() {
                    content.parse::<syn::Token![,]>()?;
                    if content.is_empty() {
                        break;
                    }
                    let key = content.parse::<Ident>()?;
                    if key == "default" {
                        output.default = true;
                        continue;
                    }
                    let slot = match key.to_string().as_str() {
                        "framing" => &mut output.framing,
                        "help" => &mut output.help,
                        _ => {
                            return Err(syn::Error::new(
                                key.span(),
                                "expected `default`, `framing` or `help`",
                            ));
                        }
                    };
                    content.parse::<syn::Token![=]>()?;
                    *slot = lit_text(&content)?.value();
                }
                options.outputs.push(output);
                return Ok(());
            }
            if meta.path.is_ident("exit_code") {
                let content;
                syn::parenthesized!(content in meta.input);
                let code = content.parse::<syn::LitInt>()?.base10_parse::<u8>()?;
                content.parse::<syn::Token![,]>()?;
                let help = lit_text(&content)?.value();
                options.exit_codes.push((code, help));
                return Ok(());
            }
            if meta.path.is_ident("example") {
                let example = if meta.input.peek(syn::Token![=]) {
                    [lit_text(meta.value()?)?.value(), String::new(), String::new()]
                } else {
                    let (code, [header, help]) = titled(&meta, ["header", "help"])?;
                    [code, header, help]
                };
                options.examples.push(example);
                return Ok(());
            }
            if meta.path.is_ident("env") {
                options.env_vars.push(env_doc(&meta)?);
                return Ok(());
            }
            if meta.path.is_ident("unknown_env") {
                options.unknown_env = Some(unknown_env(&meta)?);
                return Ok(());
            }
            if meta.path.is_ident("validate") {
                if options.validate.is_some() {
                    return Err(meta.error("`validate` is given twice"));
                }
                options.validate = Some(meta.value()?.parse::<syn::Expr>()?);
                return Ok(());
            }
            if meta.path.is_ident("arg_required_else_help") {
                options.arg_required_else_help = true;
                return Ok(());
            }
            if meta.path.is_ident("override_self") {
                options.override_self = Some(OverrideSelf::parse(&meta)?);
                return Ok(());
            }
            if meta.path.is_ident("subcommand_negates_reqs") {
                options.subcommand_negates_reqs = true;
                return Ok(());
            }
            if meta.path.is_ident("args_conflicts_with_subcommands") {
                options.args_conflicts_with_subcommands = true;
                return Ok(());
            }
            if meta.path.is_ident("subcommand_precedence_over_arg") {
                options.subcommand_precedence_over_arg = true;
                return Ok(());
            }
            if meta.path.is_ident("dont_delimit_trailing_values") {
                options.dont_delimit_trailing_values = true;
                return Ok(());
            }
            if meta.path.is_ident("long_only") {
                options.long_only = true;
                return Ok(());
            }
            if meta.path.is_ident("plus_options") {
                options.plus_options = true;
                return Ok(());
            }
            if meta.path.is_ident("multicall") {
                options.multicall = true;
                return Ok(());
            }
            if meta.path.is_ident("unknown_flags") {
                let mode = lit_text(meta.value()?)?;
                options.unknown_flags_value = match mode.value().as_str() {
                    "value" => true,
                    "error" => false,
                    _ => {
                        return Err(syn::Error::new(
                            mode.span(),
                            "expected \"value\" or \"error\"",
                        ));
                    }
                };
                return Ok(());
            }
            let text = |meta: &syn::meta::ParseNestedMeta<'_>| -> syn::Result<String> {
                Ok(lit_text(meta.value()?)?.value())
            };
            if meta.path.is_ident("name") {
                options.name = text(&meta)?;
                return Ok(());
            }
            if meta.path.is_ident("author") {
                // Read here, from the crate being built: only the pages show it.
                options.author = if meta.input.peek(syn::Token![=]) {
                    Some(lit_text(meta.value()?)?.value())
                } else {
                    std::env::var("CARGO_PKG_AUTHORS").ok()
                }
                .filter(|author| !author.is_empty());
                return Ok(());
            }
            if meta.path.is_ident("version") {
                let (version, text) = if meta.input.peek(syn::Token![=]) {
                    const_text(meta.value()?)?
                } else {
                    // Cargo has set it for the crate being compiled.
                    let text = std::env::var("CARGO_PKG_VERSION").ok();
                    (quote!(::core::env!("CARGO_PKG_VERSION")), text)
                };
                options.version = Some(version);
                options.version_text = text.unwrap_or_default();
                return Ok(());
            }
            for (key, slot) in [
                ("about", &mut options.about),
                ("long_about", &mut options.long_about),
            ] {
                if meta.path.is_ident(key) {
                    *slot = Some(Said::read(meta.value()?)?);
                    return Ok(());
                }
            }
            if meta.path.is_ident("long_version") {
                options.long_version = Some(const_text(meta.value()?)?.0);
                return Ok(());
            }
            for (key, slot) in [
                ("after_help", &mut options.after_help),
                ("after_long_help", &mut options.after_long_help),
                ("before_help", &mut options.before_help),
                ("before_long_help", &mut options.before_long_help),
                ("usage", &mut options.usage),
            ] {
                if meta.path.is_ident(key) {
                    *slot = Said::read(meta.value()?)?;
                    return Ok(());
                }
            }
            for (key, slot) in [
                ("disable_help_flag", &mut options.disable_help_flag),
                ("disable_help_short", &mut options.disable_help_short),
                ("brief_help", &mut options.brief_help),
                ("disable_version_flag", &mut options.disable_version_flag),
                (
                    "disable_help_subcommand",
                    &mut options.disable_help_subcommand,
                ),
            ] {
                if meta.path.is_ident(key) {
                    *slot = true;
                    return Ok(());
                }
            }
            if !meta.path.is_ident("group") {
                return Err(meta.error(
                    "expected `group(\"name\", ...)`, `restart_token`, `default_subcommand`, \
                     `default_subcommand_flags`, `default_subcommand_help`, `default_subcommand_on_empty`, `arg_required_else_help`, `override_self`, `subcommand_negates_reqs`, `args_conflicts_with_subcommands`, `subcommand_precedence_over_arg`, `dont_delimit_trailing_values`, `unknown_flags`, `long_only`, \
                     `plus_options`, `multicall`, `unknown_env`, `validate`, `name`, `version`, `author`, `about`, `long_about`, `verbatim_doc_comment`, `after_help`, `after_long_help`, `before_help`, `before_long_help`, `usage`, \
                     `long_version`, `brief_help`, `example`, \
                     `heading(\"title\", help = ...)`, `next_help_heading`, `flatten_help`, `surface`, `available_if`, \
                     `effect`, `output(\"name\", ...)`, `exit_code(n, \"meaning\")` or a `disable_*` option",
                ));
            }
            let content;
            syn::parenthesized!(content in meta.input);
            let name = lit_text(&content)?.value();
            let (mut required, mut multiple, mut message) = (false, false, None);
            while !content.is_empty() {
                content.parse::<syn::Token![,]>()?;
                let flag = content.parse::<Ident>()?;
                match flag.to_string().as_str() {
                    "required" => required = true,
                    "multiple" => multiple = true,
                    "message" => {
                        content.parse::<syn::Token![=]>()?;
                        message = Some(lit_text(&content)?.value());
                    }
                    _ => {
                        return Err(syn::Error::new(
                            flag.span(),
                            "expected `required`, `multiple` or `message`",
                        ));
                    }
                }
            }
            options.groups.push(Group {
                name,
                required,
                multiple,
                message,
            });
            Ok(())
        })?;
    }
    Ok(options)
}

/// `effect = "…"`: what a command or a flag does to what it works on.
fn effect_name(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<String> {
    let name = lit_text(meta.value()?)?;
    match name.value().as_str() {
        "read" | "write" | "destructive" => Ok(name.value()),
        _ => Err(syn::Error::new(
            name.span(),
            "expected \"read\", \"write\" or \"destructive\"",
        )),
    }
}

/// `own`, a `&'static [elem]` of the help data, then `field` of each
/// flattened struct's help, joined at compile time by the `concat` helper.
fn with_flattened(
    own: TokenStream2,
    flattens: &[(Ident, Type)],
    field: TokenStream2,
    elem: TokenStream2,
    concat: TokenStream2,
) -> TokenStream2 {
    if flattens.is_empty() {
        return own;
    }
    let more = flattens
        .iter()
        .map(|(_, ty)| quote!(<#ty as ::winnow_args::Args>::HELP.#field));
    let more: Vec<TokenStream2> = more.collect();
    quote!({
        const __OWN: &[#elem] = #own;
        const __N: usize = __OWN.len() #(+ #more.len())*;
        const __ALL: [#elem; __N] =
            ::winnow_args::__private::#concat::<__N>(&[__OWN, #(#more),*]);
        &__ALL
    })
}

/// One `env("NAME", …)`: an environment variable the command documents but
/// no flag reads. Nothing is read at run time; the entry is help and pages
/// data only.
fn env_doc(meta: &syn::meta::ParseNestedMeta<'_>) -> syn::Result<spec::EnvDoc> {
    let content;
    syn::parenthesized!(content in meta.input);
    let mut doc = spec::EnvDoc {
        name: lit_text(&content)?.value(),
        ..spec::EnvDoc::default()
    };
    while !content.is_empty() {
        content.parse::<syn::Token![,]>()?;
        if content.is_empty() {
            break;
        }
        let key = content.parse::<Ident>()?;
        if content.peek(syn::Token![=]) {
            content.parse::<syn::Token![=]>()?;
            let text = lit_text(&content)?.value();
            match key.to_string().as_str() {
                "help" => doc.help = text,
                "long_help" => doc.long_help = text,
                "default_note" => doc.default_note = text,
                "deprecated" => doc.deprecated = Some((text, None, None)),
                other => return Err(unknown_env_option(&key, other)),
            }
        } else if content.peek(syn::token::Paren) {
            if key != "choices" {
                let name = key.to_string();
                if matches!(
                    name.as_str(),
                    "help" | "long_help" | "default_note" | "deprecated"
                ) {
                    let message = format!("`{name}` takes text: `{name} = \"…\"`");
                    return Err(syn::Error::new(key.span(), message));
                }
                return Err(unknown_env_option(&key, &name));
            }
            let list;
            syn::parenthesized!(list in content);
            let choices =
                syn::punctuated::Punctuated::<Choice, syn::Token![,]>::parse_terminated(&list)?;
            doc.choices = choices.iter().map(|choice| choice.name.value()).collect();
            let helps: Vec<String> = choices
                .iter()
                .map(|choice| choice.help.as_ref().map(LitStr::value).unwrap_or_default())
                .collect();
            if helps.iter().any(|help| !help.is_empty()) {
                doc.choice_help = helps;
            }
        } else {
            match key.to_string().as_str() {
                "hide" => doc.hide = true,
                "in_short_help" => doc.in_short_help = true,
                "hide_choices" => doc.hide_choices = true,
                other => return Err(unknown_env_option(&key, other)),
            }
        }
    }
    Ok(doc)
}

/// The error for an `env(…)` option the derive does not know.
fn unknown_env_option(key: &Ident, name: &str) -> syn::Error {
    syn::Error::new(
        key.span(),
        format!(
            "unknown `env` option `{name}`; expected `help`, `long_help`, `default_note`, \
             `deprecated`, `choices(…)`, `hide`, `in_short_help` or `hide_choices`"
        ),
    )
}

/// `key("text", name = "…", …)`: the text, and what each of `names` is
/// given, empty when it is not.
fn titled<const N: usize>(
    meta: &syn::meta::ParseNestedMeta<'_>,
    names: [&str; N],
) -> syn::Result<(String, [String; N])> {
    let content;
    syn::parenthesized!(content in meta.input);
    let text = lit_text(&content)?.value();
    let mut given = [const { String::new() }; N];
    while !content.is_empty() {
        content.parse::<syn::Token![,]>()?;
        if content.is_empty() {
            break;
        }
        let key = content.parse::<Ident>()?;
        let Some(at) = names.iter().position(|name| key == name) else {
            let names = names.map(|name| format!("`{name}`")).join(" or ");
            return Err(syn::Error::new(key.span(), format!("expected {names}")));
        };
        content.parse::<syn::Token![=]>()?;
        given[at] = lit_text(&content)?.value();
    }
    Ok((text, given))
}

/// What a supplied field requires: one field, or one member of a group.
/// A selector that names a flag of a flattened struct.
#[derive(Clone)]
enum Cross {
    Long(String),
    Short(char),
}

fn cross(selector: &str) -> Option<Cross> {
    if let Some(long) = selector.strip_prefix("--") {
        (!long.is_empty()).then(|| Cross::Long(long.to_owned()))
    } else {
        let mut short = selector.strip_prefix('-')?.chars();
        match (short.next(), short.next()) {
            (Some(c), None) => Some(Cross::Short(c)),
            _ => None,
        }
    }
}

/// The selector as written, for an error message.
fn cross_spelling(cross: &Cross) -> String {
    match cross {
        Cross::Long(long) => format!("--{long}"),
        Cross::Short(short) => format!("-{short}"),
    }
}

fn cross_tokens(cross: &Cross) -> (TokenStream2, TokenStream2) {
    match cross {
        Cross::Long(long) => (quote!(::core::option::Option::Some(#long)), quote!(None)),
        Cross::Short(short) => (quote!(None), quote!(::core::option::Option::Some(#short))),
    }
}

/// Bind `__cross` to what every flattened struct answers for one spelling.
fn cross_query(flattens: &[(Ident, Type)]) -> TokenStream2 {
    let children = flattens.iter().map(|(ident, ty)| {
        let slot = format_ident!("__flat_{}", ident);
        quote! {
            let __child = <#ty as __wa::Flatten>::supplied(&#slot, __long, __short);
            if __cross.name.is_empty() {
                __cross.name = __child.name;
            }
            __cross.given |= __child.given;
            __cross.satisfied |= __child.satisfied;
        }
    });
    quote! {
        let mut __cross: __wa::Supplied = ::core::default::Default::default();
        #(#children)*
    }
}

/// The `Flatten::supplied` method of a derived struct, or with `global_only`
/// its `Flatten::global_supplied`: find a flag by its spelling and report what
/// its slot holds, then ask each flatten in turn.
fn flatten_supplied(
    fields: &[Field],
    flattens: &[(Ident, Type)],
    slots_name: &Ident,
    rules: &Rules,
    global_only: bool,
) -> TokenStream2 {
    let names = fields.iter().map(|f| slot(&f.ident));
    let flat_names = flattens
        .iter()
        .map(|(ident, _)| format_ident!("__flat_{}", ident));
    let displaced_names: Vec<_> = fields
        .iter()
        .filter(|f| rules.is_displaced(fields, f))
        .map(|f| state_flag(&f.ident))
        .collect();
    let checks = fields
        .iter()
        .filter(|f| matches!(f.role, Role::Flag { .. }))
        .filter(|f| !global_only || f.is_global())
        .filter_map(|f| {
            let longs: Vec<_> = f
                .every_long()
                .into_iter()
                .map(|l| LitStr::new(l, Span::call_site()))
                .collect();
            let shorts: Vec<_> = f
                .shorts()
                .into_iter()
                .map(|c| LitChar::new(c, Span::call_site()))
                .collect();
            let by_long = (!longs.is_empty())
                .then(|| quote!(__long.is_some_and(|l: &str| matches!(l, #(#longs)|*))));
            let by_short = (!shorts.is_empty())
                .then(|| quote!(__short.is_some_and(|c: char| matches!(c, #(#shorts)|*))));
            let matches = match (by_long, by_short) {
                (Some(a), Some(b)) => quote!(#a || #b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => return None,
            };
            let has = f.has_ref();
            let envs: Vec<_> = f
                .env
                .iter()
                .chain(&f.env_fallback)
                .chain(&f.deprecated_env)
                .map(|name| LitStr::new(name, Span::call_site()))
                .collect();
            let from_env = (!envs.is_empty()).then(|| {
                let switch = matches!(f.kind, Kind::Switch);
                let steps = envs.iter().map(|name| {
                    let closure = if switch {
                        quote!(|__value| __wa::env::truthy(&__value))
                    } else {
                        quote!(|_| true)
                    };
                    quote!(.or_else(|| __wa::env::var(#name).map(#closure)))
                });
                let env = quote!(::core::option::Option::<bool>::None #(#steps)* .unwrap_or(false));
                if rules.is_displaced(fields, f) {
                    let state = state_flag(&f.ident);
                    quote!((#env && !#state.displaced()))
                } else {
                    env
                }
            });
            let given = match from_env {
                Some(env) => quote!((#has) || #env),
                None => quote!(#has),
            };
            let default =
                !f.defaults.is_empty() || f.default_fn.is_some() || f.default_from.is_some();
            let name = f.display();
            Some(quote! {
                if #matches {
                    let __given = #given;
                    return __wa::Supplied {
                        given: __given,
                        satisfied: __given || #default,
                        name: #name,
                    };
                }
            })
        });
    let method = if global_only {
        quote!(global_supplied)
    } else {
        quote!(supplied)
    };
    let nested = flattens.iter().map(|(ident, ty)| {
        let slot = format_ident!("__flat_{}", ident);
        quote! {
            let child = <#ty as __wa::Flatten>::#method(&#slot, __long, __short);
            if child.given || child.satisfied {
                return child;
            }
        }
    });
    quote! {
        fn #method(
            __slots: &Self::Slots,
            __long: Option<&str>,
            __short: Option<char>,
        ) -> ::winnow_args::__private::Supplied {
            use ::winnow_args::__private as __wa;
            let #slots_name {
                #(#names,)*
                #(#flat_names,)*
                #(#displaced_names,)*
                ..
            } = __slots;
            #(#checks)*
            #(#nested)*
            __wa::Supplied::default()
        }
    }
}

/// A field's place in the struct's `fields`, so a rule's field index cannot
/// be read as a group's.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct FieldId(usize);

/// A group's place in the struct's `groups`.
#[derive(Clone, Copy, PartialEq, Eq)]
struct GroupId(usize);

#[derive(Clone)]
enum Need {
    Field(FieldId),
    Group(GroupId),
    Flattened(Cross),
    /// A flag of an ancestor, declared `global` there: resolved at runtime
    /// through the `Globals` the parent hands down.
    Global(Cross),
}

/// A field given, or given this value.
type Condition = (FieldId, Option<String>);

/// The relations between fields, resolved to field and group ids.
struct Rules {
    /// Pairs `(a, b)` that may not both be supplied, each unordered pair once,
    /// with the message `a` gives in place of the default one.
    conflicts: Vec<(FieldId, FieldId, Option<String>)>,
    /// For each field, the fields it displaces when bound (symmetric).
    beats: Vec<Vec<FieldId>>,
    /// `(field, what it needs, message)`: `field` supplied needs that to have a value.
    requires: Vec<(FieldId, Need, Option<String>)>,
    /// `(field, flattened flag, message)`: `field` conflicts with that flag.
    cross_conflicts: Vec<(FieldId, Cross, Option<String>)>,
    /// `(field, an ancestor's global flag, message)`: `field` conflicts with
    /// that flag, asked of the globals at runtime.
    global_conflicts: Vec<(FieldId, Cross, Option<String>)>,
    /// `(field, others)`: `field` needs a value unless one of `others` has one.
    required_unless: Vec<(FieldId, Vec<FieldId>)>,
    /// `(field, others)`: `field` needs a value unless every one of `others` has one.
    required_unless_all: Vec<(FieldId, Vec<FieldId>)>,
    /// `(field, other, the value `other` must have)`: `field` needs a value when it holds.
    required_ifs: Vec<(FieldId, FieldId, Option<String>)>,
    /// `(field, conditions)`: `field` needs a value when every `(other, value)` holds.
    required_if_all: Vec<(FieldId, Vec<Condition>)>,
    /// `(field, its value, target)`: `target` needs a value when `field` was given that one.
    requires_ifs: Vec<(FieldId, String, FieldId)>,
    /// Fields given only alone.
    exclusives: Vec<FieldId>,
    /// Members of each struct-level group, in `groups` order.
    members: Vec<Vec<FieldId>>,
    /// `(field, other, the value `other` must have, the field's default then)`.
    default_ifs: Vec<(FieldId, FieldId, Option<String>, String)>,
}

impl Rules {
    fn new(fields: &[Field], groups: &[Group], flattens: &[(Ident, Type)]) -> syn::Result<Self> {
        let resolve = |from: &Field, selector: &str| -> syn::Result<FieldId> {
            fields
                .iter()
                .position(
                    |f| match (selector.strip_prefix("--"), selector.strip_prefix('-')) {
                        (Some(long), _) => f.every_long().contains(&long),
                        (None, Some(short)) => {
                            let mut chars = short.chars();
                            chars
                                .next()
                                .is_some_and(|c| chars.next().is_none() && f.shorts().contains(&c))
                        }
                        (None, None) => {
                            matches!(&f.role, Role::Positional { name, .. } if name == selector)
                                || f.ident == selector
                        }
                    },
                )
                .map(FieldId)
                .ok_or_else(|| {
                    // A rule is about a flag having a value, whichever way it was spelled.
                    let negated = selector
                        .strip_prefix("--")
                        .and_then(|long| fields.iter().find(|f| f.negate.as_deref() == Some(long)));
                    let message = match negated {
                        Some(f) => format!(
                            "`{selector}` is the negation of `{}`: name that flag instead",
                            f.display()
                        ),
                        None => format!("`{selector}` names no flag or positional of this struct"),
                    };
                    syn::Error::new(from.ident.span(), message)
                })
        };
        // A selector no local field answers may name a flag of a flatten.
        // Negations and groups keep their local diagnostics.
        let flattened = |selector: &str| -> Option<Cross> {
            if flattens.is_empty() {
                return None;
            }
            if selector
                .strip_prefix("--")
                .is_some_and(|long| fields.iter().any(|f| f.negate.as_deref() == Some(long)))
            {
                return None;
            }
            cross(selector)
        };
        let mut rules = Rules {
            conflicts: Vec::new(),
            beats: vec![Vec::new(); fields.len()],
            requires: Vec::new(),
            cross_conflicts: Vec::new(),
            global_conflicts: Vec::new(),
            required_unless: Vec::new(),
            required_unless_all: Vec::new(),
            required_ifs: Vec::new(),
            required_if_all: Vec::new(),
            requires_ifs: Vec::new(),
            exclusives: Vec::new(),
            members: vec![Vec::new(); groups.len()],
            default_ifs: Vec::new(),
        };
        for (i, f) in fields.iter().enumerate() {
            let i = FieldId(i);
            for (selector, message) in &f.conflicts {
                if let Some(spelling) = selector.strip_prefix(GLOBAL_MARK) {
                    let Some(c) = cross(spelling) else {
                        return Err(syn::Error::new(
                            f.ident.span(),
                            format!(
                                "`global({spelling})` names a `--long` or `-s` spelling \
                                 of an ancestor's global flag"
                            ),
                        ));
                    };
                    rules.global_conflicts.push((i, c, message.clone()));
                    continue;
                }
                match resolve(f, selector) {
                    Ok(j) => {
                        let same = |&(a, b, _): &(FieldId, FieldId, _)| {
                            (a, b) == (i, j) || (a, b) == (j, i)
                        };
                        match rules.conflicts.iter_mut().find(|pair| same(pair)) {
                            Some(pair) if message.is_some() && pair.2.is_none() => {
                                *pair = (i, j, message.clone());
                            }
                            Some(_) => {}
                            None if message.is_some() => {
                                rules.conflicts.push((i, j, message.clone()))
                            }
                            None => rules.conflicts.push((i.min(j), i.max(j), None)),
                        }
                    }
                    Err(error) => match flattened(selector) {
                        Some(cross) => {
                            rules.cross_conflicts.push((i, cross, message.clone()));
                        }
                        None => return Err(error),
                    },
                }
            }
            for selector in &f.overrides {
                let j = resolve(f, selector)?;
                if !rules.beats[i.0].contains(&j) {
                    rules.beats[i.0].push(j);
                }
                if !rules.beats[j.0].contains(&i) {
                    rules.beats[j.0].push(i);
                }
            }
            for (selector, message) in &f.requires {
                if let Some(spelling) = selector.strip_prefix(GLOBAL_MARK) {
                    let Some(c) = cross(spelling) else {
                        return Err(syn::Error::new(
                            f.ident.span(),
                            format!(
                                "`global({spelling})` names a `--long` or `-s` spelling \
                                 of an ancestor's global flag"
                            ),
                        ));
                    };
                    rules.requires.push((i, Need::Global(c), message.clone()));
                    continue;
                }
                let need = match resolve(f, selector) {
                    Ok(j) => Need::Field(j),
                    Err(error) => match groups.iter().position(|g| &g.name == selector) {
                        Some(g) => Need::Group(GroupId(g)),
                        None if !selector.starts_with('-') => {
                            return Err(syn::Error::new(
                                f.ident.span(),
                                format!(
                                    "`{selector}` names no field, positional or group of this struct"
                                ),
                            ));
                        }
                        None => match flattened(selector) {
                            Some(cross) => Need::Flattened(cross),
                            None => return Err(error),
                        },
                    },
                };
                rules.requires.push((i, need, message.clone()));
            }
            // A condition on another field: given, or given a value it can compare.
            // `instead` is the spelling without the comparison.
            // A condition, or what a requirement depends on, is another field.
            let other_than_self = |selector: &str| {
                let other = resolve(f, selector)?;
                if other == i {
                    return Err(syn::Error::new(
                        f.ident.span(),
                        format!("`{selector}` is this field: name another one"),
                    ));
                }
                Ok(other)
            };
            let condition = |selector: &str, equals: &Option<String>, instead: &str| {
                let other = other_than_self(selector)?;
                let comparable = match &fields[other.0].kind {
                    Kind::Count(_) => false,
                    Kind::Switch => equals.as_deref().is_none_or(is_bool_word),
                    _ => !fields[other.0].keywords,
                };
                if equals.is_some() && !comparable {
                    return Err(syn::Error::new(
                        f.ident.span(),
                        format!("`{selector}` has no value to compare: use `{instead}`"),
                    ));
                }
                Ok(other)
            };
            for (selector, equals, value) in &f.default_ifs {
                let instead = format!("default_if(\"{selector}\", \"…\")");
                let other = condition(selector, equals, &instead)?;
                rules
                    .default_ifs
                    .push((i, other, equals.clone(), value.clone()));
            }
            for (selector, equals) in &f.required_ifs {
                let instead = format!("required_if(\"{selector}\")");
                let other = condition(selector, equals, &instead)?;
                rules.required_ifs.push((i, other, equals.clone()));
            }
            if !f.required_if_all.is_empty() {
                let mut all = Vec::new();
                for (selector, equals) in &f.required_if_all {
                    let instead = format!("required_if_all(\"{selector}\")");
                    all.push((condition(selector, equals, &instead)?, equals.clone()));
                }
                rules.required_if_all.push((i, all));
            }
            for (equals, selector) in &f.requires_ifs {
                let target = other_than_self(selector)?;
                let comparable = match &f.kind {
                    Kind::Count(_) => false,
                    Kind::Switch => is_bool_word(equals),
                    _ => !f.keywords,
                };
                if !comparable {
                    let message = match &f.kind {
                        Kind::Switch => {
                            format!("a switch's value is `true` or `false`, not `{equals}`")
                        }
                        _ => format!(
                            "this field has no value to compare: use `requires = \"{selector}\"`"
                        ),
                    };
                    return Err(syn::Error::new(f.ident.span(), message));
                }
                rules.requires_ifs.push((i, equals.clone(), target));
            }
            if f.exclusive {
                rules.exclusives.push(i);
            }
            if !f.required_unless_all.is_empty() {
                let others = f
                    .required_unless_all
                    .iter()
                    .map(|selector| other_than_self(selector))
                    .collect::<syn::Result<_>>()?;
                rules.required_unless_all.push((i, others));
            }
            if !f.required_unless.is_empty() {
                let others = f
                    .required_unless
                    .iter()
                    .map(|selector| other_than_self(selector))
                    .collect::<syn::Result<_>>()?;
                rules.required_unless.push((i, others));
            }
            if let Some(group) = &f.group {
                let g = groups
                    .iter()
                    .position(|g| &g.name == group)
                    .ok_or_else(|| {
                        syn::Error::new(
                            f.ident.span(),
                            format!("no `#[arg(group(\"{group}\"))]` on the struct"),
                        )
                    })?;
                rules.members[g].push(i);
            }
        }
        for (i, need, _) in &rules.requires {
            let Need::Group(g) = need else {
                continue;
            };
            let g = *g;
            if rules.members[g.0].is_empty() {
                return Err(syn::Error::new(
                    fields[i.0].ident.span(),
                    format!("group `{}` has no member", groups[g.0].name),
                ));
            }
        }
        if let Some((g, _)) = groups
            .iter()
            .zip(&rules.members)
            .find(|(g, members)| g.required && members.is_empty())
        {
            return Err(syn::Error::new(
                Span::call_site(),
                format!("group `{}` is required, but no field is in it", g.name),
            ));
        }
        Ok(rules)
    }

    /// Whether an `overrides` can unset `f`, so its fallbacks must check.
    fn is_displaced(&self, fields: &[Field], f: &Field) -> bool {
        !self.beats[index_of(fields, f).0].is_empty()
    }

    /// After binding `f`: unset what it beats, and mark `f` as standing.
    fn displace(&self, fields: &[Field], f: &Field) -> TokenStream2 {
        let i = index_of(fields, f);
        if self.beats[i.0].is_empty() {
            return quote!();
        }
        let standing = state_flag(&f.ident);
        let clears = self.beats[i.0].iter().map(|&j| {
            let other = &fields[j.0];
            let slot = slot(&other.ident);
            let state = state_flag(&other.ident);
            let clear = match &other.kind {
                _ if other.keywords => quote!(#slot.clear();),
                Kind::Switch if other.negate.is_some() => {
                    quote!(#slot = ::core::option::Option::None;)
                }
                Kind::Switch => quote!(#slot = false;),
                Kind::Count(_) => quote!(#slot = 0;),
                Kind::Optional(_) | Kind::Required(_) => {
                    quote!(#slot = ::core::option::Option::None;)
                }
                Kind::Many(_) => other.clear(),
            };
            quote!(#clear #state.displace();)
        });
        quote!(#standing.clear_displaced(); #(#clears)*)
    }

    /// Conflicts and at-most-one groups, judged on what was supplied.
    fn exclusive(
        &self,
        fields: &[Field],
        groups: &[Group],
        flattens: &[(Ident, Type)],
    ) -> TokenStream2 {
        let pairs = self.conflicts.iter().map(|(a, b, message)| {
            let (fa, fb) = (&fields[a.0], &fields[b.0]);
            let (has_a, has_b) = (fa.has(), fb.has());
            let (name_a, name_b) = (fa.display(), fb.display());
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name_a, #name_b)),
                message.as_deref(),
            );
            quote! {
                if #has_a && #has_b {
                    return ::core::result::Result::Err(#error);
                }
            }
        });
        let at_most_one = groups.iter().zip(&self.members).filter(|(g, _)| !g.multiple).map(|(g, members)| {
            let checks = members.iter().map(|&m| {
                let has = fields[m.0].has();
                let name = fields[m.0].display();
                let error = worded(
                    quote!(__wa::Error::conflict(__input.offset(), __first, #name)),
                    g.message.as_deref(),
                );
                quote! {
                    if #has {
                        if let ::core::option::Option::Some(__first) = __first {
                            return ::core::result::Result::Err(#error);
                        }
                        __first = ::core::option::Option::Some(#name);
                    }
                }
            });
            quote! {{
                let mut __first: ::core::option::Option<&'static str> = ::core::option::Option::None;
                #(#checks)*
            }}
        });
        let cross = self.cross_conflicts.iter().map(|(i, selector, message)| {
            let f = &fields[i.0];
            let has = f.has();
            let name = f.display();
            let (long, short) = cross_tokens(selector);
            let query = cross_query(flattens);
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name, __cross.name)),
                message.as_deref(),
            );
            quote! {{
                let (__long, __short) = (#long, #short);
                #query
                if #has && __cross.given {
                    return ::core::result::Result::Err(#error);
                }
            }}
        });
        let global = self.global_conflicts.iter().map(|(i, selector, message)| {
            let f = &fields[i.0];
            let has = f.has();
            let name = f.display();
            let (long, short) = cross_tokens(selector);
            let unknown = format!(
                "`{}` names no flag or positional of this struct, nor a global flag of an ancestor",
                cross_spelling(selector)
            );
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name, __g.name)),
                message.as_deref(),
            );
            quote! {{
                let (__long, __short) = (#long, #short);
                let __g = __globals.supplied(__long, __short);
                if __g.name.is_empty() {
                    return ::core::result::Result::Err(__wa::Error::invalid(#unknown));
                }
                if #has && __g.given {
                    return ::core::result::Result::Err(#error);
                }
            }}
        });
        quote!(#(#pairs)* #(#cross)* #(#global)* #(#at_most_one)*)
    }

    /// `default_if`: each condition judged on what was supplied, then the first
    /// that holds for a field still without a value gives it one.
    fn default_ifs(&self, fields: &[Field]) -> TokenStream2 {
        let (mut conditions, mut fills) = (Vec::new(), Vec::new());
        // `required_if` is judged on the same snapshot, and checked with the
        // other requirements.
        for (n, (_, other, equals)) in self.required_ifs.iter().enumerate() {
            let holds = format_ident!("__required_if_{n}");
            let condition = condition(&fields[other.0], equals.as_deref());
            conditions.push(quote!(let #holds = #condition;));
        }
        for (n, (_, all)) in self.required_if_all.iter().enumerate() {
            let holds = format_ident!("__required_if_all_{n}");
            let each = all
                .iter()
                .map(|(other, equals)| condition(&fields[other.0], equals.as_deref()));
            conditions.push(quote!(let #holds = #(#each)&&*;));
        }
        for (n, (field, equals, _)) in self.requires_ifs.iter().enumerate() {
            let holds = format_ident!("__requires_if_{n}");
            let condition = condition(&fields[field.0], Some(equals));
            conditions.push(quote!(let #holds = #condition;));
        }
        // An `exclusive` field given with any other, before defaults fill them.
        for &i in &self.exclusives {
            let (has, name) = (fields[i.0].has(), fields[i.0].display());
            let others = fields
                .iter()
                .enumerate()
                .filter(|&(j, _)| FieldId(j) != i)
                .map(|(_, other)| {
                    let (other_has, other_name) = (other.has(), other.display());
                    quote! {
                        if #other_has {
                            return ::core::result::Result::Err(
                                __wa::Error::conflict(__input.offset(), #name, #other_name),
                            );
                        }
                    }
                });
            conditions.push(quote!(if #has { #(#others)* }));
        }
        for (n, (field, other, equals, value)) in self.default_ifs.iter().enumerate() {
            let f = &fields[field.0];
            let holds = format_ident!("__default_if_{n}");
            let condition = condition(&fields[other.0], equals.as_deref());
            conditions.push(quote!(let #holds = #condition;));
            let unset = f.unset(self.is_displaced(fields, f));
            let slot = slot(&f.ident);
            let fill = match &f.kind {
                Kind::Switch => {
                    let value = value == "true";
                    match f.negate {
                        Some(_) => quote!(#slot = ::core::option::Option::Some(#value);),
                        None => quote!(#slot = #value;),
                    }
                }
                _ => {
                    let bytes = LitByteStr::new(value.as_bytes(), Span::call_site());
                    f.assign(quote!(__wa::BStr::new(#bytes)), &f.display())
                }
            };
            fills.push(quote!(if #holds && #unset { #fill }));
        }
        quote!(#(#conditions)* #(#fills)*)
    }

    /// Whether each `requires`-declaring field was supplied, before defaults fill it.
    fn supplied(&self, fields: &[Field]) -> TokenStream2 {
        let mut seen = Vec::new();
        let snapshots = self.requires.iter().filter_map(|&(i, _, _)| {
            if seen.contains(&i) {
                return None;
            }
            seen.push(i);
            let supplied = format_ident!("__supplied_{}", fields[i.0].ident);
            let has = fields[i.0].has();
            Some(quote!(let #supplied = #has;))
        });
        quote!(#(#snapshots)*)
    }

    /// `required`, `required_unless`, required groups and `requires`, judged on
    /// what has a value, defaults included.
    /// The checks of what must be given. With `negated`, a condition that holds
    /// when a subcommand was chosen, the requirements are checked only while it
    /// does not; what a given argument needs (`requires`) stays checked.
    fn required(
        &self,
        fields: &[Field],
        groups: &[Group],
        flattens: &[(Ident, Type)],
        negated: Option<&TokenStream2>,
    ) -> TokenStream2 {
        let unless_negated = |checks: TokenStream2| match negated {
            Some(negated) => quote!(if #negated { #checks }),
            None => checks,
        };
        let missing = |f: &Field| {
            let name = f.display();
            if let Some(ety) = &f.arg_group {
                return quote!(
                    __wa::Error::missing_one_of(
                        __input.offset(),
                        <#ety as ::winnow_args::ArgGroup>::NAME,
                        <#ety as ::winnow_args::ArgGroup>::DISPLAYS,
                    )
                );
            }
            match f.role {
                Role::Positional { .. } => {
                    quote!(__wa::Error::missing_argument(__input.offset(), #name))
                }
                _ => quote!(__wa::Error::missing_required(__input.offset(), #name)),
            }
        };
        // A flag another one overrode was given its answer: it is not missing.
        let displaced = |f: &Field| {
            self.is_displaced(fields, f).then(|| {
                let state = state_flag(&f.ident);
                quote!(&& !#state.displaced())
            })
        };
        // Every one left without a value is reported together, a field of a
        // type that is not an `Option` included: building it would fail.
        let conditional = |i: FieldId| {
            let mut unless = self.required_unless.iter().chain(&self.required_unless_all);
            unless.any(|(j, _)| *j == i)
        };
        let built = |i: FieldId, f: &Field| {
            matches!(f.kind, Kind::Required(_))
                && !f.keywords
                && !matches!(f.role, Role::Subcommand)
                && !conditional(i)
        };
        let plain = fields
            .iter()
            .enumerate()
            .filter(|&(i, f)| f.required || built(FieldId(i), f));
        let plain = plain.map(|(_, f)| {
            let (has, displaced) = (f.has(), displaced(f));
            let error = missing(f);
            quote!(if !#has #displaced { __wa::missing(&mut __missing, #error); })
        });
        let unless = self.required_unless.iter().map(|(i, others)| {
            let (has, displaced) = (fields[i.0].has(), displaced(&fields[i.0]));
            let others = others.iter().map(|&j| fields[j.0].has());
            let error = missing(&fields[i.0]);
            quote! {
                if !#has #displaced #(&& !#others)* {
                    __wa::missing(&mut __missing, #error);
                }
            }
        });
        let one_of = groups
            .iter()
            .zip(&self.members)
            .filter(|(g, _)| g.required)
            .map(|(g, members)| {
                let name = &g.name;
                let has = members.iter().map(|&m| fields[m.0].has());
                let names = members.iter().map(|&m| fields[m.0].display());
                let error = worded(
                    quote!(__wa::Error::missing_one_of(__input.offset(), #name, &[#(#names),*])),
                    g.message.as_deref(),
                );
                quote! {
                    if #(!#has)&&* {
                        return ::core::result::Result::Err(#error);
                    }
                }
            });
        let requires = self.requires.iter().map(|(i, need, message)| {
            let supplied = format_ident!("__supplied_{}", fields[i.0].ident);
            let by = fields[i.0].display();
            match need {
                Need::Field(j) => {
                    let target = fields[j.0].display();
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), #target, #by)),
                        message.as_deref(),
                    );
                    let satisfied = fields[j.0].has();
                    quote! {
                        if #supplied && !(#satisfied) {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
                Need::Group(g) => {
                    let members = &self.members[g.0];
                    let has = members.iter().map(|&m| fields[m.0].has());
                    let names = members.iter().map(|&m| fields[m.0].display());
                    let group = &groups[g.0].name;
                    let error = worded(
                        quote!(__wa::Error::one_of_required_by(
                            __input.offset(),
                            #group,
                            &[#(#names),*],
                            #by,
                        )),
                        message.as_deref(),
                    );
                    quote! {
                        if #supplied && !(#(#has)||*) {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
                Need::Flattened(selector) => {
                    let (long, short) = cross_tokens(selector);
                    let query = cross_query(flattens);
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), __cross.name, #by)),
                        message.as_deref(),
                    );
                    quote! {{
                        let (__long, __short) = (#long, #short);
                        #query
                        if #supplied && !__cross.satisfied {
                            return ::core::result::Result::Err(#error);
                        }
                    }}
                }
                Need::Global(selector) => {
                    let (long, short) = cross_tokens(selector);
                    let unknown = format!(
                        "`{}` names no flag or positional of this struct, nor a global flag of an ancestor",
                        cross_spelling(selector)
                    );
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), __g.name, #by)),
                        message.as_deref(),
                    );
                    quote! {{
                        let (__long, __short) = (#long, #short);
                        let __g = __globals.supplied(__long, __short);
                        if __g.name.is_empty() {
                            return ::core::result::Result::Err(__wa::Error::invalid(#unknown));
                        }
                        if #supplied && !__g.satisfied {
                            return ::core::result::Result::Err(#error);
                        }
                    }}
                }
            }
        });
        let unless_all = self.required_unless_all.iter().map(|(i, others)| {
            let (has, displaced) = (fields[i.0].has(), displaced(&fields[i.0]));
            let others = others.iter().map(|&j| fields[j.0].has());
            let error = missing(&fields[i.0]);
            quote! {
                if !#has #displaced && !(#(#others)&&*) {
                    __wa::missing(&mut __missing, #error);
                }
            }
        });
        let missing: Vec<TokenStream2> = plain.chain(unless).chain(unless_all).collect();
        let missing = (!missing.is_empty()).then(|| {
            unless_negated(quote! {
                let mut __missing = ::core::option::Option::None;
                #(#missing)*
                if let ::core::option::Option::Some(__error) = __missing {
                    return ::core::result::Result::Err(__error);
                }
            })
        });
        let required_ifs = self
            .required_ifs
            .iter()
            .enumerate()
            .map(|(n, (i, j, equals))| {
                let holds = format_ident!("__required_if_{n}");
                let (has, displaced) = (fields[i.0].has(), displaced(&fields[i.0]));
                let target = fields[i.0].display();
                let by = match equals {
                    Some(equals) => format!("{}={equals}", fields[j.0].display()),
                    None => fields[j.0].display(),
                };
                quote! {
                    if #holds && !#has #displaced {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let required_if_all = self
            .required_if_all
            .iter()
            .enumerate()
            .map(|(n, (i, all))| {
                let holds = format_ident!("__required_if_all_{n}");
                let (has, displaced) = (fields[i.0].has(), displaced(&fields[i.0]));
                let target = fields[i.0].display();
                let by: Vec<String> = all
                    .iter()
                    .map(|(j, equals)| match equals {
                        Some(equals) => format!("{}={equals}", fields[j.0].display()),
                        None => fields[j.0].display(),
                    })
                    .collect();
                let by = by.join(", ");
                quote! {
                    if #holds && !#has #displaced {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let requires_ifs = self
            .requires_ifs
            .iter()
            .enumerate()
            .map(|(n, (i, equals, j))| {
                let holds = format_ident!("__requires_if_{n}");
                let has = fields[j.0].has();
                let target = fields[j.0].display();
                let by = format!("{}={equals}", fields[i.0].display());
                quote! {
                    if #holds && !#has {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let required_ifs = unless_negated(quote!(#(#required_ifs)*));
        let required_if_all = unless_negated(quote!(#(#required_if_all)*));
        let one_of = unless_negated(quote!(#(#one_of)*));
        quote!(#missing #required_ifs #required_if_all #(#requires_ifs)* #one_of #(#requires)*)
    }
}

/// The `default_from` fields, each computed once the fields it is made from
/// have their values, computed ones included: a field comes after those it
/// is made from, and a cycle is a compile error.
fn default_froms(fields: &[Field], rules: &Rules, generic: bool) -> syn::Result<TokenStream2> {
    let index = |f: &Field, name: &Ident| -> syn::Result<usize> {
        let i = fields
            .iter()
            .position(|other| other.ident == *name)
            .ok_or_else(|| {
                syn::Error::new(
                    name.span(),
                    format!("`{name}` is not a field of this struct"),
                )
            })?;
        let other = &fields[i];
        if other.ident == f.ident {
            return Err(syn::Error::new(
                name.span(),
                "a default cannot be made from its own field",
            ));
        }
        if other.keywords || matches!(other.role, Role::Subcommand) {
            return Err(syn::Error::new(
                name.span(),
                format!("`{name}` is a subcommand or `keywords`: a default is made from values"),
            ));
        }
        Ok(i)
    };
    let mut order: Vec<usize> = Vec::new();
    let mut visiting: Vec<usize> = Vec::new();
    fn visit(
        i: usize,
        fields: &[Field],
        index: &dyn Fn(&Field, &Ident) -> syn::Result<usize>,
        order: &mut Vec<usize>,
        visiting: &mut Vec<usize>,
    ) -> syn::Result<()> {
        let Some((names, _)) = &fields[i].default_from else {
            return Ok(());
        };
        if order.contains(&i) {
            return Ok(());
        }
        if visiting.contains(&i) {
            return Err(syn::Error::new(
                fields[i].ident.span(),
                "these `default_from` fields are made from each other",
            ));
        }
        visiting.push(i);
        for name in names {
            visit(index(&fields[i], name)?, fields, index, order, visiting)?;
        }
        visiting.pop();
        order.push(i);
        Ok(())
    }
    for i in 0..fields.len() {
        visit(i, fields, &index, &mut order, &mut visiting)?;
    }
    let mut out = Vec::new();
    for i in order {
        let f = &fields[i];
        let (names, function) = f.default_from.as_ref().expect("in the order only with one");
        let args: Vec<Ident> = (0..names.len())
            .map(|n| format_ident!("__from_{n}"))
            .collect();
        // Called through a function that states the types, so a closure needs
        // none of its own: `|input| input.with_extension("out")`. A generic
        // struct's types cannot be named there, and its closures state theirs.
        let value = if generic {
            quote!((#function)(#(#args),*))
        } else {
            let mut taken = Vec::new();
            for name in names {
                taken.push(fields[index(f, name)?].given_type());
            }
            let made = f.made_type();
            quote!({
                fn __typed<__F: ::core::ops::FnOnce(#(&#taken),*) -> #made>(f: __F) -> __F {
                    f
                }
                __typed(#function)(#(#args),*)
            })
        };
        let mut body = f.set(value);
        // Each field as declared. A required one still without a value leaves
        // this one unset, and the requirements then report it.
        for (name, arg) in names.iter().zip(&args).rev() {
            let other = &fields[index(f, name)?];
            let source = slot(&other.ident);
            body = match &other.kind {
                Kind::Required(_) => {
                    quote!(if let ::core::option::Option::Some(#arg) = #source.as_ref() { #body })
                }
                Kind::Switch if other.negate.is_some() => {
                    quote!({ let #arg = &#source.unwrap_or(false); #body })
                }
                _ => quote!({ let #arg = &#source; #body }),
            };
        }
        let unset = f.unset(rules.is_displaced(fields, f));
        out.push(quote!(if #unset { #body }));
    }
    Ok(quote!(#(#out)*))
}

/// The fields in the order help lists them: by `display_order` where one is
/// given, else by their place among the fields, counted from 0. A field given
/// place `n` comes before the field that is at `n`.
fn in_help_order(fields: &[Field]) -> Vec<&Field> {
    let mut ordered: Vec<((usize, bool), &Field)> = fields
        .iter()
        .enumerate()
        .map(|(i, f)| ((f.display_order.unwrap_or(i), f.display_order.is_none()), f))
        .collect();
    ordered.sort_by_key(|&(key, _)| key);
    ordered.into_iter().map(|(_, f)| f).collect()
}

/// Whether `other` has a value, or `equals` when it is given: the condition
/// of a `default_if` or a `required_if`, judged before the defaults.
fn condition(other: &Field, equals: Option<&str>) -> TokenStream2 {
    let other_slot = slot(&other.ident);
    let is = |ty: &Type, equals: &str| {
        let literal = LitByteStr::new(equals.as_bytes(), Span::call_site());
        if let Some(parse) = &other.parse_with {
            return quote! {
                |__v| __wa::parse_with(__wa::BStr::new(#literal), #parse)
                    .is_ok_and(|__literal| __literal == *__v)
            };
        }
        let (ty, unwrap) = other.parsed(ty);
        quote! {
            |__v| <#ty as ::winnow_args::FromArg>::from_arg(__wa::BStr::new(#literal))
                .is_ok_and(|__literal| __literal #unwrap == *__v)
        }
    };
    match (equals, &other.kind) {
        (None, _) => other.has(),
        (Some(equals), Kind::Switch) => {
            let equals = equals == "true";
            match other.negate {
                Some(_) => quote!((#other_slot == ::core::option::Option::Some(#equals))),
                None => quote!((#other_slot == #equals)),
            }
        }
        (Some(equals), Kind::Optional(ty)) if other.shape == Shape::MaybeValue => {
            let is = is(ty, equals);
            quote!(#other_slot.as_ref().and_then(::core::option::Option::as_ref).is_some_and(#is))
        }
        (Some(equals), Kind::Optional(ty) | Kind::Required(ty)) => {
            let is = is(ty, equals);
            quote!(#other_slot.as_ref().is_some_and(#is))
        }
        (Some(equals), Kind::Many(ty)) if other.shape == Shape::Plain => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().any(#is))
        }
        (Some(equals), Kind::Many(ty)) if other.shape == Shape::Signed => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().map(|(_, __v)| __v).any(#is))
        }
        (Some(equals), Kind::Many(ty)) => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().flatten().any(#is))
        }
        (Some(_), Kind::Count(_)) => unreachable!("refused when the rules were read"),
    }
}

/// A `Vec<T>` field's name and `T`; `shape` is the error for any other type.
fn vec_field(f: Option<&syn::Field>, shape: &str) -> syn::Result<Option<(Ident, Type)>> {
    let Some(f) = f else {
        return Ok(None);
    };
    let ty = last_segment(&f.ty)
        .filter(|s| s.ident == "Vec")
        .and_then(inner)
        .ok_or_else(|| syn::Error::new(f.ty.span(), shape))?;
    Ok(Some((f.ident.clone().expect("named field"), ty.clone())))
}

/// The enum of a subcommand field.
fn subcommand_type(f: &Field) -> &Type {
    match &f.kind {
        Kind::Optional(ty) | Kind::Required(ty) => ty,
        _ => unreachable!("rejected for subcommands in `field`"),
    }
}

fn state_flag(ident: &Ident) -> Ident {
    format_ident!("__state_{}", ident)
}

fn index_of(fields: &[Field], f: &Field) -> FieldId {
    fields
        .iter()
        .position(|g| g.ident == f.ident)
        .map(FieldId)
        .expect("a field of this struct")
}

/// The variable a field's value is collected in. A leading `_` of the field's name is
/// spelled `u`, after a `slotu` that no other field's variable starts with, so the name
/// stays snake case (`_args` gives `__slotu_args`, not `__slot__args`).
fn slot(ident: &Ident) -> Ident {
    let name = ident.to_string();
    let name = name.trim_start_matches("r#");
    let bare = name.trim_start_matches('_');
    let underscores = name.len() - bare.len();
    if underscores == 0 {
        format_ident!("__slot_{}", bare)
    } else {
        format_ident!("__slot{}_{}", "u".repeat(underscores), bare)
    }
}

/// An `arg_group` field's seen-member bitmask slot, so a flattened struct's
/// `bind` can detect a conflicting second member too.
fn seen_flag(ident: &Ident) -> Ident {
    format_ident!(
        "__seen_{}",
        slot(ident).to_string().trim_start_matches("__slot_")
    )
}

/// `deprecated`, `deprecated = "…"`, `deprecated_warn_at = "…"` and
/// `deprecated_remove_at = "…"`: the last two imply the first.
#[derive(Clone, Default)]
struct DeprecationDoc {
    message: Said,
    warn_at: Option<String>,
    remove_at: Option<String>,
}

impl DeprecationDoc {
    /// Read one of the options into `slot`; `false` when `meta` is none.
    fn option(
        meta: &syn::meta::ParseNestedMeta<'_>,
        slot: &mut Option<DeprecationDoc>,
    ) -> syn::Result<bool> {
        let key = ["deprecated", "deprecated_warn_at", "deprecated_remove_at"]
            .into_iter()
            .find(|key| meta.path.is_ident(key));
        let Some(key) = key else {
            return Ok(false);
        };
        let doc = slot.get_or_insert_with(Self::default);
        let text = |meta: &syn::meta::ParseNestedMeta<'_>| -> syn::Result<String> {
            Ok(lit_text(meta.value()?)?.value())
        };
        match key {
            "deprecated" if meta.input.peek(syn::Token![=]) => {
                doc.message = Said::read(meta.value()?)?;
            }
            "deprecated" => {}
            "deprecated_warn_at" => doc.warn_at = Some(text(meta)?),
            _ => doc.remove_at = Some(text(meta)?),
        }
        Ok(true)
    }

    /// The help data's `Option<&'static Deprecation>`.
    fn tokens(doc: Option<&Self>) -> TokenStream2 {
        let Some(doc) = doc else {
            return quote!(::core::option::Option::None);
        };
        let message = &doc.message;
        let message = message.constant.clone().unwrap_or_else(|| {
            let text = &message.text;
            quote!(#text)
        });
        let (warn_at, remove_at) = (
            opt_str(doc.warn_at.as_deref()),
            opt_str(doc.remove_at.as_deref()),
        );
        quote!(::core::option::Option::Some({
            const __DEPRECATION: ::winnow_args::warn::Deprecation =
                ::winnow_args::warn::Deprecation::new(#message, #warn_at, #remove_at);
            &__DEPRECATION
        }))
    }

    /// What the fragments write: `(message, warn_at, remove_at)`.
    fn spec(&self) -> (String, Option<String>, Option<String>) {
        (
            self.message.page(""),
            self.warn_at.clone(),
            self.remove_at.clone(),
        )
    }

    /// The statement that records a use, `name` being what help calls it.
    fn record_argument(doc: Option<&Self>, name: &str) -> TokenStream2 {
        let Some(doc) = doc else {
            return quote!();
        };
        let deprecation = Self::tokens(Some(doc));
        quote! {
            if let ::core::option::Option::Some(__deprecation) = #deprecation {
                __wa::deprecated_argument(#name, __deprecation);
            }
        }
    }
}

/// One of `choices(…)`: `"fast"`, or `"fast" = "what it means"`.
struct Choice {
    name: LitStr,
    help: Option<LitStr>,
}

impl syn::parse::Parse for Choice {
    fn parse(input: syn::parse::ParseStream<'_>) -> syn::Result<Self> {
        let name = lit_text(input)?;
        let help = if input.peek(syn::Token![=]) {
            input.parse::<syn::Token![=]>()?;
            Some(lit_text(input)?)
        } else {
            None
        };
        Ok(Self { name, help })
    }
}

/// What one field's `#[arg(...)]` options say, gathered by [`arg_option`]
/// before `field` derives the `Kind`, `Shape` and `Role` and checks the combinations.
#[derive(Default)]
struct FieldAttrs {
    short: Option<char>,
    long: Option<String>,
    positional: bool,
    count: bool,
    subcommand: bool,
    global: bool,
    arg_group: bool,
    alias: Vec<String>,
    delimiter: Option<u8>,
    choices: Option<Vec<String>>,
    choice_help: Vec<String>,
    hide_choices: bool,
    choices_open: bool,
    help_expr: Option<TokenStream2>,
    long_help_expr: Option<TokenStream2>,
    deprecation: Option<DeprecationDoc>,
    env_fallback: Vec<String>,
    deprecated_env: Vec<String>,
    env: Option<String>,
    defaults: Vec<String>,
    double_dash: Option<DoubleDash>,
    default_missing: Option<String>,
    negative_numbers: bool,
    numeric_numbers: bool,
    hyphen_values: bool,
    require_equals: bool,
    keep_equals: bool,
    detached_only: bool,
    two_dashes: bool,
    prefix: bool,
    values: usize,
    values_max: Option<usize>,
    value_terminator: Option<String>,
    default_fn: Option<syn::ExprPath>,
    default_note: Option<Said>,
    default_ifs: Vec<(String, Option<String>, String)>,
    default_from: Option<(Vec<Ident>, syn::Expr)>,
    stop_flags: bool,
    plus: Option<char>,
    keywords: bool,
    short_aliases: Vec<char>,
    visible: Vec<String>,
    negate: Option<Option<String>>,
    help: Option<String>,
    long_help: Option<String>,
    heading: Option<String>,
    hide: bool,
    surface: Option<String>,
    available_if: Vec<String>,
    admonitions: Vec<(Admonition, Said)>,
    hide_default_value: bool,
    hide_env: bool,
    display_order: Option<usize>,
    from_str: bool,
    parse_with: Option<syn::Expr>,
    bool_value: bool,
    value_names: Vec<String>,
    effect: Option<String>,
    conflicts: Vec<(String, Option<String>)>,
    overrides: Vec<String>,
    requires: Vec<(String, Option<String>)>,
    override_self: Option<OverrideSelf>,
    required: bool,
    required_unless: Vec<String>,
    group: Option<String>,
    required_unless_all: Vec<String>,
    required_ifs: Vec<(String, Option<String>)>,
    required_if_all: Vec<(String, Option<String>)>,
    requires_ifs: Vec<(String, String)>,
    exclusive: bool,
    value_name: Option<String>,
    hint: Option<syn::Ident>,
    complete: Option<syn::Path>,
    /// Read from `env` only: no word sets it.
    no_flag: bool,
}

fn field(f: &syn::Field) -> syn::Result<Field> {
    let ident = f.ident.clone().expect("named field");
    let bare = ident.to_string().trim_start_matches("r#").to_owned();
    let mut opt = FieldAttrs {
        values: 1,
        ..FieldAttrs::default()
    };
    let (doc_help, doc_long_help) = docs(&f.attrs)?;
    for attr in f.attrs.iter().filter(|a| is_ours(a)) {
        attr.parse_nested_meta(|meta| arg_option(&mut opt, &meta, &bare))?;
    }
    let FieldAttrs {
        no_flag,
        short,
        mut long,
        positional,
        count,
        subcommand,
        global,
        alias,
        delimiter,
        choices,
        choice_help,
        hide_choices,
        choices_open,
        help_expr,
        long_help_expr,
        deprecation,
        mut env_fallback,
        deprecated_env,
        mut env,
        defaults,
        double_dash,
        default_missing,
        negative_numbers,
        numeric_numbers,
        hyphen_values,
        require_equals,
        keep_equals,
        detached_only,
        two_dashes,
        prefix,
        mut values,
        values_max,
        value_terminator,
        default_fn,
        default_note,
        default_ifs,
        default_from,
        stop_flags,
        plus,
        keywords,
        short_aliases,
        visible,
        negate,
        help,
        long_help,
        heading,
        hide,
        surface,
        available_if,
        admonitions,
        hide_default_value,
        hide_env,
        display_order,
        from_str,
        parse_with,
        bool_value,
        value_names,
        effect,
        conflicts,
        overrides,
        requires,
        override_self,
        required,
        required_unless,
        group,
        arg_group,
        required_unless_all,
        required_ifs,
        required_if_all,
        requires_ifs,
        exclusive,
        value_name,
        hint,
        complete,
    } = opt;

    let error = |msg: String| Err(syn::Error::new(f.span(), msg));
    let kind = if count {
        Kind::Count(f.ty.clone())
    } else {
        kind(&f.ty)
    };
    // `Option<Option<T>>`, kept as `Optional(T)`; `Option<Vec<T>>`,
    // `Vec<Vec<T>>` and `Vec<Option<T>>`, kept as `Many(T)`. `Vec<u8>` is one
    // value, its bytes: `Option<Vec<u8>>` and `Vec<Vec<u8>>` mean what they
    // did before these shapes.
    let wrapped = |ty: &Type, outer: &str| {
        last_segment(ty)
            .filter(|last| last.ident == outer)
            .and_then(inner)
            .filter(|value| outer != "Vec" || !is_bytes(value))
            .cloned()
    };
    let (kind, shape) = match kind {
        Kind::Optional(ty) => match (wrapped(&ty, "Option"), wrapped(&ty, "Vec")) {
            (Some(value), _) => (Kind::Optional(value), Shape::MaybeValue),
            (None, Some(value)) => (Kind::Many(value), Shape::OptionalVec),
            (None, None) => (Kind::Optional(ty), Shape::Plain),
        },
        Kind::Many(ty) => match (wrapped(&ty, "Vec"), wrapped(&ty, "Option"), signed(&ty)) {
            (Some(value), _, _) => (Kind::Many(value), Shape::Grouped),
            (None, Some(value), _) => (Kind::Many(value), Shape::Each),
            (None, None, Some(value)) => (Kind::Many(value), Shape::Signed),
            (None, None, None) => (Kind::Many(ty), Shape::Plain),
        },
        kind => (kind, Shape::Plain),
    };
    if shape == Shape::Signed
        && (plus.is_none()
            || plus != short
            || positional
            || subcommand
            || values != 1
            || values_max.is_some()
            || keywords)
    {
        return error(
            "a `Vec<(bool, T)>` is a flag with `plus` equal to `short`, one value each time: \
             not a positional, and not with `values` or `keywords`"
                .into(),
        );
    }
    if delimiter.is_some() && (count || !matches!(kind, Kind::Many(_)) || shape == Shape::Each) {
        return error(
            "`delimiter` needs a `Vec<T>`, `Option<Vec<T>>`, `Vec<Vec<T>>` or `Vec<(bool, T)>` field to put the pieces in"
                .into(),
        );
    }
    if matches!(shape, Shape::Grouped | Shape::Each) && (positional || subcommand) {
        return error(
            "`Vec<Vec<T>>` and `Vec<Option<T>>` hold each occurrence of a flag: not a positional or a subcommand"
                .into(),
        );
    }
    if shape == Shape::Each
        && (default_missing.is_some() || values != 1 || values_max.is_some() || plus.is_some())
    {
        return error(
            "`Vec<Option<T>>` takes one value or none each time: not with `default_missing`, \
             `values` or `plus`"
                .into(),
        );
    }
    if shape == Shape::MaybeValue
        && (positional || subcommand || plus.is_some() || default_missing.is_some())
    {
        return error(
            "`Option<Option<T>>` is a flag whose value may be left out: \
             not a positional or a subcommand, and not with `plus` or `default_missing`"
                .into(),
        );
    }
    if default_missing.is_some()
        && (positional || subcommand || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`default_missing` is for flags that take a value".into());
    }
    if (hyphen_values || require_equals)
        && (positional || subcommand || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error(
            "`allow_hyphen_values` and `require_equals` are for flags that take a value".into(),
        );
    }
    if detached_only
        && (require_equals
            || (short.is_none() && plus.is_none())
            || positional
            || subcommand
            || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error(
            "`detached_only` is for a `-x` or `+x` flag that takes a value, not with `require_equals`"
                .into(),
        );
    }
    if negative_numbers && (subcommand || matches!(kind, Kind::Switch | Kind::Count(_))) {
        return error("`allow_negative_numbers` is for fields that take a value".into());
    }
    if numeric_numbers && (subcommand || matches!(kind, Kind::Switch | Kind::Count(_))) {
        return error("`numeric` is for fields that take a value".into());
    }
    if numeric_numbers && negative_numbers {
        return error(
            "`numeric` takes negative numbers too: not with `allow_negative_numbers`".into(),
        );
    }
    if numeric_numbers && double_dash == Some(DoubleDash::Required) {
        return error(
            "`numeric` is for words before `--`: not on a `double_dash = \"required\"` positional"
                .into(),
        );
    }
    let tristate = plus.is_some()
        && plus == short
        && shape == Shape::Plain
        && matches!(&kind, Kind::Optional(ty) | Kind::Many(ty) if is_bool(ty));
    if plus.is_some()
        && (positional || subcommand || !tristate && matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error(
            "`plus` is for a flag taking a value, or an `Option<bool>` or `Vec<bool>` with the same `short` letter"
                .into(),
        );
    }
    if tristate
        && (delimiter.is_some() || values != 1 || values_max.is_some() || parse_with.is_some())
    {
        return error(
            "a `+x` tri-state takes no value: not with `delimiter`, `values` or `parse_with`"
                .into(),
        );
    }
    if parse_with.is_some()
        && (subcommand || from_str || keywords || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error(
            "`parse_with` is for a field that takes a value: not a switch, a count or a subcommand, \
             and not with `from_str` or `keywords`"
                .into(),
        );
    }
    if keywords
        && (positional
            || subcommand
            || !matches!(kind, Kind::Required(_))
            || env.is_some()
            || !defaults.is_empty()
            || default_missing.is_some()
            || choices.is_some()
            || delimiter.is_some())
    {
        return error(
            "`keywords` is for a flag whose type derives `Args`, without `env`, `default`, \
             `default_missing`, `choices` or `delimiter`"
                .into(),
        );
    }
    if stop_flags && !positional {
        return error("`stop_flags` is for positional fields".into());
    }
    if double_dash.is_some() && !positional {
        return error("`double_dash` is for positional fields".into());
    }
    if !value_names.is_empty() {
        if value_names.len() < 2 || value_name.is_some() {
            return error(
                "`value_names` names two values or more, in place of `value_name`".into(),
            );
        }
        if values_max.is_some() || values != 1 && values != value_names.len() {
            return error("`value_names` names each of the `values = N` a flag takes".into());
        }
        values = value_names.len();
    }
    if (values > 1 || values_max.is_some())
        && (positional
            || subcommand
            || !matches!(kind, Kind::Many(_))
            || delimiter.is_some()
            || default_missing.is_some())
    {
        return error(
            "`values` is for a `Vec<T>` flag, without `delimiter` or `default_missing`".into(),
        );
    }
    if values_max.is_some() && require_equals {
        return error("a range of `values` takes detached words: not with `require_equals`".into());
    }
    if value_terminator.is_some() && values_max.is_none() {
        return error("`value_terminator` ends a range of `values` (`values = 1..`)".into());
    }
    let valueless = matches!(kind, Kind::Switch | Kind::Count(_)) && negate.is_none();
    if default_fn.is_some() && (!defaults.is_empty() || subcommand || keywords || valueless) {
        return error(
            "`default_fn` is for a field that takes a value, or `negate`, without `default`".into(),
        );
    }
    if default_from.is_some()
        && (!defaults.is_empty() || default_fn.is_some() || subcommand || keywords || tristate)
    {
        return error(
            "`default_from` is for a field that takes a value, a switch or a count, without `default` or `default_fn`"
                .into(),
        );
    }
    if display_order.is_some() && positional {
        return error(
            "`display_order` is for a flag: positionals are listed in the order they are taken"
                .into(),
        );
    }
    if default_note.is_some() && default_fn.is_none() && default_from.is_none() {
        return error("`default_note` describes a `default_fn` or a `default_from`".into());
    }
    if !default_ifs.is_empty() && (subcommand || keywords || matches!(kind, Kind::Count(_))) {
        return error("`default_if` is for a switch or a field that takes a value".into());
    }
    if let (Kind::Switch, Some((.., value))) =
        (&kind, default_ifs.iter().find(|d| !is_bool_word(&d.2)))
    {
        return error(format!(
            "a switch's `default_if` value is `true` or `false`, not `{value}`"
        ));
    }
    if two_dashes
        && (long.is_none() && alias.is_empty() && visible.is_empty() || positional || subcommand)
    {
        return error("`two_dashes` is for flags with a long name".into());
    }
    if prefix
        && (short.is_none_or(|c| !c.is_ascii())
            || positional
            || subcommand
            || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`prefix` is for a value-taking flag with an ASCII `short` letter".into());
    }
    let flag_value_name =
        (!positional && !subcommand && !matches!(kind, Kind::Switch | Kind::Count(_)))
            .then(|| value_name.clone().unwrap_or_else(|| bare.to_uppercase()));
    // `#[arg(arg_group)]`: the field holds an enum whose variants are the
    // group's member flags; the field itself names no flag.
    let arg_group_ty = if arg_group {
        if positional
            || subcommand
            || count
            || global
            || negate.is_some()
            || short.is_some()
            || long.is_some()
            || !alias.is_empty()
            || !visible.is_empty()
            || exclusive
            || override_self.is_some()
            || !overrides.is_empty()
            || group.is_some()
            || env.is_some()
            || !env_fallback.is_empty()
            || !deprecated_env.is_empty()
            || !defaults.is_empty()
            || default_missing.is_some()
            || default_fn.is_some()
            || default_from.is_some()
            || !default_ifs.is_empty()
            || choices.is_some()
            || delimiter.is_some()
            || keywords
            || parse_with.is_some()
            || from_str
            || value_name.is_some()
            || !value_names.is_empty()
            || plus.is_some()
            || two_dashes
            || prefix
            || stop_flags
            || bool_value
            || help.is_some()
            || long_help.is_some()
            || heading.is_some()
            || hide
            || !admonitions.is_empty()
            || deprecation.is_some()
            || surface.is_some()
            || !available_if.is_empty()
            || effect.is_some()
            || hint.is_some()
            || complete.is_some()
            || !required_unless.is_empty()
            || !required_unless_all.is_empty()
            || !required_ifs.is_empty()
            || !required_if_all.is_empty()
            || !requires_ifs.is_empty()
        {
            return error(
                "`arg_group` is alone on its field: the enum's variants are the flags, \
                 and what they say goes on them"
                    .into(),
            );
        }
        match (&kind, shape) {
            (Kind::Optional(ty) | Kind::Required(ty) | Kind::Many(ty), Shape::Plain)
            | (Kind::Many(ty), Shape::OptionalVec) => Some(ty.clone()),
            _ => {
                return error(
                    "an `arg_group` field holds the enum, `Option<enum>` or `Vec<enum>`".into(),
                );
            }
        }
    } else {
        None
    };
    if no_flag
        && (positional
            || subcommand
            || arg_group
            || global
            || short.is_some()
            || long.is_some()
            || !alias.is_empty()
            || !visible.is_empty()
            || !short_aliases.is_empty()
            || negate.is_some()
            || plus.is_some()
            || default_missing.is_some()
            || negative_numbers
            || numeric_numbers
            || hyphen_values
            || require_equals
            || keep_equals
            || detached_only
            || two_dashes
            || prefix
            || values != 1
            || values_max.is_some()
            || value_terminator.is_some()
            || stop_flags
            || keywords
            || count
            || hide_env)
    {
        return error(
            "a `no_flag` field is read from `env` only: not a positional or a subcommand, \
             no name, no `count`, no `global`, `negate`, `plus` or `hide_env`, and nothing \
             about how a word is read"
                .into(),
        );
    }
    let role = if arg_group {
        Role::Flag {
            short: None,
            long: None,
            aliases: Vec::new(),
            global: false,
        }
    } else if subcommand {
        if positional
            || count
            || global
            || short.is_some()
            || long.is_some()
            || !alias.is_empty()
            || !visible.is_empty()
        {
            return error("a subcommand field takes no other `arg` options".into());
        }
        if !matches!(kind, Kind::Optional(_) | Kind::Required(_)) {
            return error("a subcommand field is `E` or `Option<E>`".into());
        }
        Role::Subcommand
    } else if positional {
        if short.is_some() || long.is_some() || global || !alias.is_empty() || !visible.is_empty() {
            return error(
                "a positional field has no `short`, `long`, `alias`, `visible_alias` or `global`"
                    .into(),
            );
        }
        if matches!(kind, Kind::Switch | Kind::Count(_)) {
            return error("a positional field cannot be `bool` or `count`".into());
        }
        Role::Positional {
            double_dash: double_dash.unwrap_or(DoubleDash::Optional),
            name: value_name.clone().unwrap_or_else(|| bare.to_uppercase()),
        }
    } else {
        // Like bpaf: a flag with no names is `--field-name` (unless it is
        // spelled only `+c`).
        if short.is_none() && long.is_none() && plus.is_none() && !no_flag {
            long = Some(bare.replace('_', "-"));
        }
        let mut seen_longs = Vec::new();
        for l in long.iter().chain(&alias).chain(&visible) {
            if l.is_empty() || l.starts_with('-') || l.contains('=') {
                return error(format!("`{l}` is not a usable long name"));
            }
            if seen_longs.contains(&l.as_str()) {
                return error(format!("`{l}` is already a name of this field"));
            }
            seen_longs.push(l);
        }
        if let Some(c) = short
            && (c == '-' || c == '=')
        {
            return error(format!("`{c}` is not a usable short name"));
        }
        Role::Flag {
            short,
            long,
            aliases: alias,
            global,
        }
    };

    if choices.is_some()
        && (matches!(kind, Kind::Switch | Kind::Count(_)) || matches!(role, Role::Subcommand))
    {
        return error("`choices` needs a field that takes a value".into());
    }
    if (env.is_some() || !defaults.is_empty()) && matches!(role, Role::Subcommand) {
        return error("a subcommand field takes no `env` or `default`".into());
    }
    let negate = match negate {
        None => None,
        Some(_) if !matches!(kind, Kind::Switch) || !matches!(role, Role::Flag { .. }) => {
            return error("`negate` is for `bool` flags".into());
        }
        Some(Some(name)) => Some(name),
        Some(None) => match &role {
            Role::Flag { long: Some(l), .. } => Some(format!("no-{l}")),
            _ => return error("`negate` without a name needs a `long` to prefix".into()),
        },
    };
    if let Some(no) = &negate
        && (no.is_empty() || no.starts_with('-') || no.contains('='))
    {
        return error(format!("`{no}` is not a usable long name"));
    }
    if defaults.len() > 1 && !matches!(kind, Kind::Many(_)) {
        return error("`default` is given once, except on a `Vec`".into());
    }
    match (defaults.first(), &negate) {
        (Some(d), Some(_)) if d != "true" && d != "false" => {
            return error("a negatable flag's `default` is \"true\" or \"false\"".into());
        }
        (Some(_), None) if matches!(kind, Kind::Switch | Kind::Count(_)) => {
            return error("`default` needs a field that takes a value, or `negate`".into());
        }
        _ => {}
    }
    if (hint.is_some() || complete.is_some())
        && (matches!(kind, Kind::Switch | Kind::Count(_))
            || !matches!(role, Role::Flag { .. } | Role::Positional { .. }))
    {
        return error("`hint` and `complete` are for a field that takes a value".into());
    }
    if hint.is_some() && complete.is_some() {
        return error("`complete` answers alone: `hint` beside it would never be asked".into());
    }
    if bool_value
        && (!matches!(kind, Kind::Switch)
            || tristate
            || !matches!(&role, Role::Flag { long: Some(_), .. }))
    {
        return error("`bool_value` is for a `bool` flag with a long name".into());
    }
    // Help and the pages show it as `--flag[=<BOOL>]`, a value of two choices.
    let (flag_value_name, require_equals, choices) = if bool_value {
        let name = value_name.clone().unwrap_or_else(|| "BOOL".to_owned());
        (
            Some(name),
            true,
            Some(vec!["true".to_owned(), "false".to_owned()]),
        )
    } else {
        (flag_value_name, require_equals, choices)
    };
    if override_self.is_some()
        && (!matches!(role, Role::Flag { .. })
            || keywords
            || tristate
            || !matches!(kind, Kind::Switch | Kind::Optional(_) | Kind::Required(_)))
    {
        return error("`override_self` is for a flag that holds one value, or a switch".into());
    }
    if short.is_none() && !short_aliases.is_empty() {
        return error("`short_alias` is another letter beside a `short`, which this lacks".into());
    }
    let spec = spec_name(&f.attrs)?;
    if spec.is_some() && matches!(kind, Kind::Switch | Kind::Count(_)) {
        return error("`spec` names the type of a field's value, and this field has none".into());
    }
    if help_expr.is_some() && (long_help.is_some() || long_help_expr.is_some()) {
        return error(
            "`help = …` with a constant is the long help too: `long_help` beside it is unused"
                .into(),
        );
    }
    if choices_open && bool_value {
        return error(
            "`choices_strict = false` is not for `bool_value`, whose values are `true` and `false`"
                .into(),
        );
    }
    if choices_open && choices.is_none() {
        return error("`choices_strict = false` is for a value with `choices`".into());
    }
    if hide_choices && choices.is_none() && matches!(kind, Kind::Switch | Kind::Count(_)) {
        return error("`hide_choices` is for a value with choices".into());
    }
    // With no `env`, the first fallback is the name the variable has now.
    if env.is_none() && !env_fallback.is_empty() {
        env = Some(env_fallback.remove(0));
    }
    if env.is_none() && !deprecated_env.is_empty() {
        return error(
            "`deprecated_env` names the old names of `env`, which this field has none of".into(),
        );
    }
    if no_flag && env.is_none() {
        return error("a `no_flag` field is read from `env`: name the variable".into());
    }
    if deprecation.is_some() && matches!(role, Role::Subcommand) {
        return error("`deprecated` is for a flag, a positional or a subcommand variant".into());
    }
    Ok(Field {
        ident,
        no_flag,
        spec,
        kind,
        role,
        delimiter,
        choices,
        choice_help,
        hide_choices,
        choices_open,
        help_expr,
        long_help_expr,
        deprecation,
        env_fallback,
        deprecated_env,
        env,
        defaults,
        conflicts,
        overrides,
        override_self,
        requires,
        required,
        required_unless,
        required_unless_all,
        required_ifs,
        required_if_all,
        requires_ifs,
        exclusive,
        group,
        arg_group: arg_group_ty,
        default_missing,
        long_help: long_help.or_else(|| help.clone()).unwrap_or(doc_long_help),
        help: help.unwrap_or(doc_help),
        heading,
        surface,
        available_if,
        hide,
        value_name: if tristate { None } else { flag_value_name },
        hint,
        complete,
        admonitions,
        hide_default_value,
        hide_env,
        display_order,
        from_str,
        parse_with,
        effect,
        negative_numbers,
        numeric_numbers,
        hyphen_values,
        require_equals,
        keep_equals,
        detached_only,
        negate,
        two_dashes,
        prefix,
        values,
        values_max,
        value_terminator,
        default_fn,
        default_from,
        default_note,
        default_ifs,
        stop_flags,
        plus,
        tristate,
        shape,
        bool_value,
        keywords,
        short_aliases,
        visible_aliases: visible,
        value_names,
    })
}

/// One option of a field's `#[arg(...)]`, parsed into `opt`. `bare` is the
/// field's name without `r#`, for the names inferred from it.
fn arg_option(
    opt: &mut FieldAttrs,
    meta: &syn::meta::ParseNestedMeta<'_>,
    bare: &str,
) -> syn::Result<()> {
    if meta.path.is_ident("hint") {
        let name = lit_text(meta.value()?)?;
        let variant = match name.value().as_str() {
            "file" => "Files",
            "dir" => "Dirs",
            "command" => "Commands",
            "none" => "Nothing",
            _ => {
                return Err(syn::Error::new(
                    name.span(),
                    "a hint is \"file\", \"dir\", \"command\" or \"none\"",
                ));
            }
        };
        opt.hint = Some(syn::Ident::new(variant, name.span()));
    } else if meta.path.is_ident("complete") {
        opt.complete = Some(meta.value()?.parse::<syn::Path>()?);
    } else if meta.path.is_ident("short") {
        let c = if meta.input.peek(syn::Token![=]) {
            meta.value()?.parse::<LitChar>()?.value()
        } else {
            bare.chars()
                .next()
                .ok_or_else(|| meta.error("cannot infer a short name"))?
        };
        // A second `short` is another letter, as `long` is another name.
        match opt.short {
            None => opt.short = Some(c),
            Some(_) => opt.short_aliases.push(c),
        }
    } else if meta.path.is_ident("long") {
        let name = if meta.input.peek(syn::Token![=]) {
            lit_text(meta.value()?)?.value()
        } else {
            bare.replace('_', "-")
        };
        // A second `long` is another spelling.
        match opt.long {
            None => opt.long = Some(name),
            Some(_) => opt.alias.push(name),
        }
    } else if meta.path.is_ident("positional") {
        opt.positional = true;
    } else if meta.path.is_ident("count") {
        opt.count = true;
    } else if meta.path.is_ident("subcommand") {
        opt.subcommand = true;
    } else if meta.path.is_ident("global") {
        opt.global = true;
    } else if meta.path.is_ident("alias") {
        opt.alias.extend(aliases(meta)?);
    } else if meta.path.is_ident("visible_alias") {
        opt.visible.extend(aliases(meta)?);
    } else if meta.path.is_ident("help") {
        match const_text(meta.value()?)? {
            (_, Some(text)) => opt.help = Some(text),
            (expr, None) => opt.help_expr = Some(expr),
        }
    } else if meta.path.is_ident("long_help") {
        match const_text(meta.value()?)? {
            (_, Some(text)) => opt.long_help = Some(text),
            (expr, None) => opt.long_help_expr = Some(expr),
        }
    } else if meta.path.is_ident("help_heading") {
        opt.heading = Some(lit_text(meta.value()?)?.value());
    } else if meta.path.is_ident("surface") {
        opt.surface = Some(lit_text(meta.value()?)?.value());
    } else if meta.path.is_ident("available_if") {
        opt.available_if.extend(aliases(meta)?);
    } else if meta.path.is_ident("hide") {
        opt.hide = true;
    } else if meta.path.is_ident("hide_choices") {
        opt.hide_choices = true;
    } else if meta.path.is_ident("choices_strict") {
        opt.choices_open = !meta.value()?.parse::<syn::LitBool>()?.value;
    } else if DeprecationDoc::option(meta, &mut opt.deprecation)? {
    } else if meta.path.is_ident("env_fallback") {
        opt.env_fallback.extend(aliases(meta)?);
    } else if meta.path.is_ident("deprecated_env") {
        opt.deprecated_env.extend(aliases(meta)?);
    } else if meta.path.is_ident("from_str") {
        opt.from_str = true;
    } else if meta.path.is_ident("parse_with") {
        opt.parse_with = Some(meta.value()?.parse::<syn::Expr>()?);
    } else if meta.path.is_ident("hide_default_value") {
        opt.hide_default_value = true;
    } else if meta.path.is_ident("hide_env") {
        opt.hide_env = true;
    } else if meta.path.is_ident("no_flag") {
        opt.no_flag = true;
    } else if meta.path.is_ident("display_order") {
        opt.display_order = Some(
            meta.value()?
                .parse::<syn::LitInt>()?
                .base10_parse::<usize>()?,
        );
    } else if meta.path.is_ident("note") {
        opt.admonitions
            .push((Admonition::Note, Said::read(meta.value()?)?));
    } else if meta.path.is_ident("warning") {
        opt.admonitions
            .push((Admonition::Warning, Said::read(meta.value()?)?));
    } else if meta.path.is_ident("effect") {
        opt.effect = Some(effect_name(meta)?);
    } else if meta.path.is_ident("negate") {
        opt.negate = Some(if meta.input.peek(syn::Token![=]) {
            let name = lit_text(meta.value()?)?.value();
            // A leading `--` is not part of the name.
            Some(name.strip_prefix("--").unwrap_or(&name).to_owned())
        } else {
            None
        });
    } else if meta.path.is_ident("keywords") {
        opt.keywords = true;
    } else if skip_spec(meta)? || meta.path.is_ident("verbatim_doc_comment") {
    } else if meta.path.is_ident("short_alias") {
        opt.short_aliases.extend(letters(meta)?);
    } else if meta.path.is_ident("plus") {
        opt.plus = Some(meta.value()?.parse::<LitChar>()?.value());
    } else if meta.path.is_ident("stop_flags") {
        opt.stop_flags = true;
    } else if meta.path.is_ident("values") {
        let n = meta.value()?.parse::<syn::Expr>()?;
        (opt.values, opt.values_max) = value_count(&n)?;
    } else if meta.path.is_ident("value_terminator") {
        opt.value_terminator = Some(lit_text(meta.value()?)?.value());
    } else if meta.path.is_ident("default_from") {
        let content;
        syn::parenthesized!(content in meta.input);
        let mut list: Vec<syn::Expr> =
            syn::punctuated::Punctuated::<syn::Expr, syn::Token![,]>::parse_terminated(&content)?
                .into_iter()
                .collect();
        let (Some(function), false) = (list.pop(), list.is_empty()) else {
            return Err(meta.error(
                    "expected `default_from(field, …, function)`: the fields it is made from, then a function or a closure",
                ));
        };
        let names = list
            .iter()
            .map(|name| match name {
                syn::Expr::Path(path) if path.path.get_ident().is_some() => {
                    Ok(path.path.get_ident().expect("checked").clone())
                }
                other => Err(syn::Error::new(
                    other.span(),
                    "expected the name of a field",
                )),
            })
            .collect::<syn::Result<Vec<_>>>()?;
        opt.default_from = Some((names, function));
    } else if meta.path.is_ident("default_fn") {
        opt.default_fn = Some(meta.value()?.parse::<syn::ExprPath>()?);
    } else if meta.path.is_ident("default_note") {
        opt.default_note = Some(Said::read(meta.value()?)?);
    } else if meta.path.is_ident("default_if") {
        let content;
        syn::parenthesized!(content in meta.input);
        let list = syn::punctuated::Punctuated::<LitStr, syn::Token![,]>::parse_terminated_with(
            &content, lit_text,
        )?;
        let mut words = list.iter().map(LitStr::value);
        opt.default_ifs.push(
            match (words.next(), words.next(), words.next(), words.next()) {
                (Some(selector), Some(value), None, _) => (selector, None, value),
                (Some(selector), Some(equals), Some(value), None) => {
                    (selector, Some(equals), value)
                }
                _ => {
                    return Err(meta.error(
                        "expected `default_if(\"--flag\", \"value\")` or \
                         `default_if(\"--flag\", \"its value\", \"value\")`",
                    ));
                }
            },
        );
    } else if meta.path.is_ident("two_dashes") {
        opt.two_dashes = true;
    } else if meta.path.is_ident("prefix") {
        opt.prefix = true;
    } else if meta.path.is_ident("require_equals") {
        opt.require_equals = true;
    } else if meta.path.is_ident("keep_equals") {
        opt.keep_equals = true;
    } else if meta.path.is_ident("detached_only") {
        opt.detached_only = true;
    } else if meta.path.is_ident("allow_hyphen_values") {
        opt.hyphen_values = true;
    } else if meta.path.is_ident("allow_negative_numbers") {
        opt.negative_numbers = true;
    } else if meta.path.is_ident("numeric") {
        opt.numeric_numbers = true;
    } else if meta.path.is_ident("default_missing") {
        opt.default_missing = Some(lit_text(meta.value()?)?.value());
    } else if meta.path.is_ident("double_dash") {
        let mode = lit_text(meta.value()?)?;
        opt.double_dash = Some(match mode.value().as_str() {
            "required" => DoubleDash::Required,
            "automatic" => DoubleDash::Automatic,
            "optional" => DoubleDash::Optional,
            "preserve" => DoubleDash::Preserve,
            _ => {
                return Err(syn::Error::new(
                    mode.span(),
                    "expected \"opt.required\", \"automatic\", \"optional\" or \"preserve\"",
                ));
            }
        });
    } else if meta.path.is_ident("conflicts") {
        opt.conflicts.extend(related(meta)?);
    } else if meta.path.is_ident("override_self") {
        opt.override_self = Some(OverrideSelf::parse(meta)?);
    } else if meta.path.is_ident("overrides") {
        opt.overrides.extend(aliases(meta)?);
    } else if meta.path.is_ident("requires") {
        opt.requires.extend(related(meta)?);
    } else if meta.path.is_ident("required_unless") || meta.path.is_ident("required_unless_all") {
        let others = aliases(meta)?;
        if others.is_empty() {
            return Err(meta.error("name the fields it depends on"));
        }
        if meta.path.is_ident("required_unless") {
            opt.required_unless.extend(others);
        } else {
            opt.required_unless_all.extend(others);
        }
    } else if meta.path.is_ident("required_if") || meta.path.is_ident("required_if_all") {
        let all = meta.path.is_ident("required_if_all");
        let content;
        syn::parenthesized!(content in meta.input);
        let list = syn::punctuated::Punctuated::<LitStr, syn::Token![,]>::parse_terminated_with(
            &content, lit_text,
        )?;
        let mut words = list.iter().map(LitStr::value);
        let condition = match (words.next(), words.next(), words.next()) {
            (Some(selector), equals, None) => (selector, equals),
            _ => {
                let key = if all {
                    "required_if_all"
                } else {
                    "required_if"
                };
                return Err(meta.error(format!(
                    "expected `{key}(\"--flag\")` or `{key}(\"--flag\", \"its value\")`",
                )));
            }
        };
        if all {
            opt.required_if_all.push(condition);
        } else {
            opt.required_ifs.push(condition);
        }
    } else if meta.path.is_ident("requires_if") {
        let content;
        syn::parenthesized!(content in meta.input);
        let list = syn::punctuated::Punctuated::<LitStr, syn::Token![,]>::parse_terminated_with(
            &content, lit_text,
        )?;
        let mut words = list.iter().map(LitStr::value);
        opt.requires_ifs
            .push(match (words.next(), words.next(), words.next()) {
                (Some(equals), Some(selector), None) => (equals, selector),
                _ => {
                    return Err(
                        meta.error("expected `requires_if(\"this field's value\", \"--flag\")`")
                    );
                }
            });
    } else if meta.path.is_ident("value_names") {
        opt.value_names.extend(aliases(meta)?);
    } else if meta.path.is_ident("bool_value") {
        opt.bool_value = true;
    } else if meta.path.is_ident("exclusive") {
        opt.exclusive = true;
    } else if meta.path.is_ident("required") {
        opt.required = true;
    } else if meta.path.is_ident("group") {
        opt.group = Some(lit_text(meta.value()?)?.value());
    } else if meta.path.is_ident("arg_group") {
        opt.arg_group = true;
    } else if meta.path.is_ident("env") {
        opt.env = Some(if meta.input.peek(syn::Token![=]) {
            lit_text(meta.value()?)?.value()
        } else {
            bare.to_uppercase()
        });
    } else if meta.path.is_ident("default") {
        opt.defaults.push(lit_text(meta.value()?)?.value());
    } else if meta.path.is_ident("choices") {
        let content;
        syn::parenthesized!(content in meta.input);
        let list =
            syn::punctuated::Punctuated::<Choice, syn::Token![,]>::parse_terminated(&content)?;
        opt.choices = Some(list.iter().map(|choice| choice.name.value()).collect());
        if list.iter().any(|choice| choice.help.is_some()) {
            opt.choice_help = list
                .iter()
                .map(|choice| choice.help.as_ref().map(LitStr::value).unwrap_or_default())
                .collect();
        }
    } else if meta.path.is_ident("delimiter") {
        let c = meta.value()?.parse::<LitChar>()?;
        if !c.value().is_ascii() {
            return Err(syn::Error::new(
                c.span(),
                "a delimiter is one ASCII character",
            ));
        }
        opt.delimiter = Some(c.value() as u8);
    } else if meta.path.is_ident("value_name") {
        opt.value_name = Some(lit_text(meta.value()?)?.value());
    } else {
        return Err(meta.error(
                "unknown `arg` option; expected one of `short`, `long`, `alias`, `visible_alias`, `global`, `count`, \
                 `positional`, `value_name`, `double_dash`, `subcommand`, `flatten`, `sequence`, `unknown`, `skip`, \
                 `delimiter`, `choices`, `choices_strict`, `hide_choices`, `env`, `env_fallback`, `deprecated_env`, `no_flag`, `default`, `default_missing`, `allow_negative_numbers`, `numeric`, \
                 `allow_hyphen_values`, `require_equals`, `keep_equals`, `detached_only`, `negate`, `bool_value`, `two_dashes`, `prefix`, `values`, `value_names`, \
                 `value_terminator`, `default_fn`, `default_from`, `default_note`, `default_if`, `from_str`, `parse_with`, \
                 `stop_flags`, `plus`, `keywords`, `conflicts`, `overrides`, `override_self`, `requires`, `required`, `required_unless`, `required_unless_all`, `required_if`, `required_if_all`, `requires_if`, `exclusive`, \
                 `group`, `arg_group`, `help`, `long_help`, `verbatim_doc_comment`, `help_heading`, `surface`, `available_if`, `note`, `warning`, `effect`, `hide`, `hide_default_value`, `hide_env`, `display_order`, `deprecated`, `deprecated_warn_at`, `deprecated_remove_at`, `hint`, `complete`",
            ));
    }
    Ok(())
}

fn is_bool_word(word: &str) -> bool {
    matches!(word, "true" | "false")
}

/// `values = 3`, `values = 1..`, `values = 1..=3`: the least, and for a range
/// the most (`usize::MAX` when open).
fn value_count(count: &syn::Expr) -> syn::Result<(usize, Option<usize>)> {
    let number = |e: &syn::Expr| match e {
        syn::Expr::Lit(syn::ExprLit {
            lit: syn::Lit::Int(n),
            ..
        }) => n.base10_parse::<usize>(),
        _ => Err(syn::Error::new(e.span(), "expected a number")),
    };
    let (min, max) = match count {
        syn::Expr::Range(range) => {
            let min = range.start.as_deref().map(number).transpose()?.unwrap_or(1);
            let max = match (&range.end, &range.limits) {
                (None, _) => usize::MAX,
                (Some(end), syn::RangeLimits::Closed(_)) => number(end)?,
                (Some(end), syn::RangeLimits::HalfOpen(_)) => number(end)?.saturating_sub(1),
            };
            (min, Some(max))
        }
        exact => (number(exact)?, None),
    };
    if min == 0 || max.is_some_and(|max| max < min) {
        return Err(syn::Error::new(
            count.span(),
            "`values` is at least 1, and a range does not end below its start",
        ));
    }
    Ok((min, max))
}

/// Every long spelling of `f`, its negation included.
fn spellings(f: &Field) -> Vec<&str> {
    let mut longs = f.every_long();
    longs.extend(f.negate.as_deref());
    longs
}

fn check_duplicates(fields: &[Field]) -> syn::Result<()> {
    for (i, a) in fields.iter().enumerate() {
        for b in &fields[..i] {
            let theirs = b.shorts();
            let clash = a
                .shorts()
                .into_iter()
                .find(|c| theirs.contains(c))
                .map(|c| format!("-{c}"))
                .or_else(|| {
                    let longs = spellings(b);
                    spellings(a)
                        .into_iter()
                        .find(|l| longs.contains(l))
                        .map(|l| format!("--{l}"))
                });
            if let Some(name) = clash {
                return Err(syn::Error::new(
                    a.ident.span(),
                    format!("`{name}` is already used by `{}`", b.ident),
                ));
            }
        }
    }
    Ok(())
}

/// Required positionals come first, then optional ones, then at most one `Vec`,
/// last: otherwise which word fills which field would depend on lookahead.
fn check_positional_order(positionals: &[&Field]) -> syn::Result<()> {
    let rank = |f: &Field| match f.kind {
        Kind::Required(_) => 0,
        Kind::Optional(_) => 1,
        Kind::Many(_) | Kind::Switch | Kind::Count(_) => 2,
    };
    for pair in positionals.windows(2) {
        if rank(pair[1]) < rank(pair[0]) || rank(pair[0]) == 2 {
            return Err(syn::Error::new(
                pair[1].ident.span(),
                "positionals must be required, then optional, then one `Vec` last",
            ));
        }
    }
    Ok(())
}

fn last_segment(ty: &Type) -> Option<&syn::PathSegment> {
    match ty {
        Type::Path(path) if path.qself.is_none() => path.path.segments.last(),
        _ => None,
    }
}

fn inner(segment: &syn::PathSegment) -> Option<&Type> {
    match &segment.arguments {
        PathArguments::AngleBracketed(args) => match args.args.first()? {
            GenericArgument::Type(inner) => Some(inner),
            _ => None,
        },
        _ => None,
    }
}

fn kind(ty: &Type) -> Kind {
    if is_bool(ty) {
        return Kind::Switch;
    }
    if let Some(last) = last_segment(ty)
        && let Some(inner) = inner(last)
    {
        if last.ident == "Option" {
            return Kind::Optional(inner.clone());
        }
        if last.ident == "Vec" {
            return Kind::Many(inner.clone());
        }
    }
    Kind::Required(ty.clone())
}
