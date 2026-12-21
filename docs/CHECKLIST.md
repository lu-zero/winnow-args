# winnow-args checklist

What winnow-args does, what it does not yet, and where we chose a side. The
grammar follows usage's argv spec (`docs/spec/argv.md` in
[usage](https://github.com/jdx/usage)) unless a **decision** says otherwise.
Two programs were ported to check it: [brush](https://github.com/reubeno/brush)'s
bash builtins and [mold](https://github.com/rui314/mold)'s GNU `ld` command
line. Measurements are in [PERF.md](./PERF.md), not here.

Legend: `[x]` done, covered by a test · `[~]` partly · `[ ]` not yet.

## Done

### Foundations

- [x] Input is `&[&BStr]`: words borrowed, never copied, joined or re-split;
      they may hold spaces, NUL or non-UTF-8 bytes
- [x] `Argv` is a winnow `Stream` whose checkpoint is the whole lexer state
      (word start, inside a bundle, after `--`, flags stopped), so `alt`
      backtracking is sound; offsets count bytes plus one per word
- [x] `Error` implements `ParserError` + `ModalError` itself; backtracking
      errors do not allocate
- [x] No `unsafe`

### Flags

- [x] `--name`, `--name=value` (first `=` splits), `--name value`, `--name=`
      (present but empty); exact names, no abbreviation
- [x] A detached value is not flag-like; `-` alone is a value; a missing value
      at the end is an error
- [x] `-v`, bundles `-vq`, `-p value`, `-pvalue`, `-p=value`; a value letter
      ends the bundle; multi-byte letters
- [x] Several names: `alias` (hidden), `visible_alias` (shown),
      `short_alias` (shown, or a second `short`) on a flag; a second `long`
      (hidden) on a flag and an `Occurrence` variant
- [x] `allow_negative_numbers`, `allow_hyphen_values`, `require_equals`,
      `keep_equals`, `prefix` (`-lfoo`), `two_dashes`
- [x] `--no-name` negation (`negate`): last spelling wins
- [x] `+x` options (`plus_options`, `plus`): `Option<bool>` tri-state, bundles,
      `+o NAME`; `-x` and `+x` in order, as `Vec<bool>`, as `Vec<(bool, T)>`
      with a value, or as `plus` variants of a `sequence` enum, one holding
      the sign of both
- [x] GNU dash rules (`long_only`): one dash or two, a single-dash word tried
      as a long name before a short takes the rest of it
- [x] Unknown flags kept as words (`unknown_flags = "value"`), collected
      whole (`unknown`), or errors (the default)

### Values

- [x] `FromArg`: `String`, `PathBuf`, `OsString` (lossless on Unix), integers,
      floats, `char`; `Parsed<T>` (any `FromStr`), `CInt<T>` (C-syntax
      numbers), `KeyValue<K, V>`, `Spanned<T>` (with its offset)
- [x] Switch, `count` (saturating), `Option<T>`, required `T`, `Vec<T>` one
      value per occurrence; a repeated single value keeps the last;
      `bool_value` (`--flag=false`)
- [x] `Option<Option<T>>` (a bare flag is `Some(None)`), `Option<Vec<T>>`
      (`None` where never given), `Vec<Vec<T>>` (each occurrence's values),
      `Vec<Option<T>>` (each occurrence's value or none)
- [x] `delimiter`, `values = N` (with `value_names`), `values = 1..` /
      `a..=b` with `value_terminator`, `choices(…)`, `ValueEnum` (`name`,
      `alias`, `alias_hidden`, `hide`, `rename_all`); a variant's `name()`
      and `names()`, every one in `variants()`
- [x] Command line > `env` > `default_if` > `default` or `default_fn` (with
      `default_note`); `default_missing` for an optional value; an `Option`
      field with `require_equals` holds `None` for a bare flag; a bare `env`
      named after the field; `default` repeated on a `Vec`
- [x] `keywords`: `-z now` is `--now` of a nested `Args` type, in order
- [x] `@file` response files (`response`): nested 10 deep, 4096 files, GNU quoting
- [x] `response::split`: the same quoting rules on one string, borrowing the
      words with nothing to unquote; an unclosed quote or trailing `\` is an error

### Positionals and subcommands

- [x] `--` stops flags (only the first); positionals in declaration order,
      interleaved with flags; required, optional, then one trailing `Vec`
- [x] `double_dash = "required" | "automatic" | "preserve"`, `stop_flags`
- [x] `restart_token`: positionals restart, flags keep their values
- [x] `Subcommand` enums, nested, `Option<E>`, unit and `Box<T>` variants,
      aliases (visible or hidden); `default_subcommand`,
      `default_subcommand_flags`, `arg_required_else_help`
- [x] `run` and `run_async` on a `Subcommand` enum: it runs the command it
      holds, through `run::Run` or `run::RunAsync`
- [x] `global` flags at any depth, bundles included, and those of a
      flattened struct
- [x] `flatten` (flags-only structs, nested; a clash is a compile error)
- [x] `sequence` of an `Occurrence` enum: flags and words kept in order, with
      `unknown` and `bundle` variants

### Rules

- [x] `conflicts`, `overrides`, `requires` (a field or a group), `required`,
      `required_unless`, struct-level `group("name", required, multiple)`
- [x] `validate = function`: the program's own check of the built struct
- [x] `default_from(field, …, function)`: a default made from other fields
- [x] `requires_if("value", "--flag")`, `exclusive`
- [x] `required_if("--flag")`, `required_if("--flag", "value")`, repeatable;
      `required_if_all` (every condition); `required_unless_all`

### Help, errors, completion

- [x] `-h/--help`, `-V/--version`, `help <cmd…>`, each can be disabled
- [x] Help from doc comments and `help`, `long_help`, `help_heading`, `hide`,
      `about`, `long_about`, `after_help`, `after_long_help`, `before_help`,
      `before_long_help`, `usage`, `long_version`; `[possible values]`,
      defaults and env shown
- [x] What each choice means, listed one a line in the long help and the
      pages; `hide_choices`; `help` from a constant; `brief_help`
- [x] `env!("VAR")`, read by the derive, wherever an option takes a string
      and in a doc comment; help text, `version` and `long_version` from a
      constant, the pages saying what they would without it
- [x] `env("VAR", …)` on a command: an environment variable it documents but
      no flag reads — an Environment section of `--help`, the spec data, and
      the man (`.SH ENVIRONMENT`) and markdown pages. Nothing is read, no
      default applied, subcommands do not inherit, a flattened struct's are
      included; `choices` shown as possible
      values, never enforced
- [x] Wrapping to `COLUMNS`, else the terminal (`terminal-size`), else 100;
      in terminal columns with `unicode`, else a column a character
- [x] Colour: `help::Style`, `color::Theme` per depth (16, 256, 24-bit),
      chosen by `NO_COLOR`, `FORCE_COLOR`, `CLICOLOR_FORCE` and the stream
- [x] `` `quoted` ``, `*emphasized*` and `**strong**` spans of a description
      painted, backticks kept and stars dropped; stars that wrap nothing
      (`*.rs`, `2*3*4`, a bullet) are text; in a heading, over the heading's
      own paint; in `before_help`, `after_help` and their long forms
- [x] Prose painted before wrapping, so a span crossing a line break still
      pairs; trailing whitespace stays outside the paint for wrapping to trim
- [x] Marks in a four-space or tab-indented line stay literal, so a command
      example keeps its stars; a glob elsewhere is text unless backticked
- [x] `help-text` feature: help keeps its structure without the prose
- [x] Error kinds after usage's codes, with the offending word's offset;
      `report` maps them to output and exit status
- [x] A tip with the flag, subcommand or choice that was probably meant
      (Jaro at 0.7, as clap), found only once a parse has failed
- [x] Completion scripts for bash, zsh, fish, elvish, PowerShell, answered by
      the program from its help data; the answers are tested, the scripts
      tried by hand in each shell
- [x] A value's completion by `hint` (file, dir, command, none), which its
      type gives when the field does not (`FromArg::HINT`: a file for a
      `PathBuf`, a `String` or an `OsString`, nothing for any other), or by a
      function of the program
      (`complete`), for a value attached to its flag too (`--dir=sr`); tried
      in bash, zsh, fish, elvish and PowerShell. PowerShell offers files where
      nothing is known, as it does for any command that answers nothing
- [x] Man and markdown pages, one per command, from TOML fragments the derive
      writes when `WINNOW_ARGS_SPEC` is set: the program is checked, not run,
      so the pages describe any installed target
- [x] A documentation build fails where a value's choices are out of the
      derive's sight (a type alias, a hand-written `FromArg`), until the field
      states them
- [x] Two types of one name in those pages: told apart by their modules (the
      source file's, and those written in it) and the path a field writes, and
      by a name of their own (`spec`) where that is not enough; a field whose
      path does not lead to its type fails the documentation build
- [x] A bare name is the path its file's `use` brings it in by; one nothing
      accounts for is refused where a `ValueEnum` of another file has it,
      rather than given that enum's choices
- [x] In those pages: a `use` inside a function is the function's, not
      its module's; a type derived in it sees it, and the module's
- [x] In those pages: a `use` inside a macro's braces at module level
      (`cfg_if! { … }`) is not the module's
- [x] In a man page: a description's code and strong spans are bold, its
      emphasized ones italic, without their stars; in Markdown, they are
      Markdown's own spans; both read the same marks grammar as `--help`, so
      the same prose string is marked the same way
- [x] A `multicall` program's commands paged under their own names, with
      the usage under both; a man page for each shown alias, by `.so`
- [x] The derive's compile errors pinned by compile-fail cases (`tests/ui/`)
- [x] Derives read every built field, so a flag accepted and ignored is not
      dead code in the user's crate

### Conformance and the ports

- [x] `benchmarks/`: one CLI and mise's whole CLI in winnow-args, usage, bpaf and
      clap, measured as usage measures (`just perf`); mise's results checked
      for agreement (`benchmarks/tests/mise.rs`)
- [x] brush (local branch `winnow-port`, on brush's engine-neutral builtin
      contracts): every builtin and the shell's command line, no clap code in
      the binary. The compat suite passes what the clap and usage builds pass,
      0 failed. Covered there: option zones that stop at the first operand
      (`echo`, `printf`), `--` kept as data, `+x` bundles (`set`, `declare`),
      declaration operands, negative numbers (`exit -1`, `history -d -1`),
      signal options (`kill -TERM`), `ulimit`'s optional values, `test` and
      `getopts` taking their words raw
- [x] mold (local branch `winnow-args-cmdline`, behind a feature): every
      option spelling one variant of an `Occurrence` enum, folded in order
      through mold's own handling; generated by `just gen mold`. Its test suite
      gives the same results either way. Covered there: GNU dash rules, `-z`
      keywords and pairs, order-dependent state (`--as-needed`,
      `--push-state`), response files, `--lto-*` forwarding, grouped shorts
      accepted with GNU ld's warning

## Decisions

- **A bare `require_equals` flag on an `Option` field** is `None`, not a
  missing-value error (usage's corpus has no optional-argument flag; this is
  getopt's `optional_argument`, which mold's port needs).
- **`--verbose=x` on a switch** is an error (clap, bpaf), not dropped (usage).
- **An unknown letter in a bundle** fails the whole bundle before any letter
  applies; lenient structs check a bundle of two or more letters whole.
- **`numeric` differs from usage's `sigil="+"`**: the sign is part of the value
  and survives conversion, and `--` leaves `+N` as a literal word, as bash's
  directory stack builtins need. usage strips the prefix and forbids a
  required `double_dash`.
- **Positionals** are required, then optional, then one `Vec`, checked at
  compile time; usage lets an optional before a required one reserve the last
  word, which needs lookahead.
- **Unknown flags are errors** by default (usage treats them as values).
- **`unknown_env` takes a `check`, not usage's `allow(…)` list**: a function
  given each unknown variable's name and value ignores it, warns, or refuses
  it in its own words. A variable the program documents is known through
  `env(…)` already, so a list of names would only repeat it.
- **`override_self`** counts `--x` and `--no-x` as one flag, where usage
  tracks each spelling apart, and a global flag given before and after a
  subcommand as a repeat, where usage restarts its tracking there. A repeat
  is a repeat wherever it comes; a restart would let `error` pass it.
- **Help and errors** use winnow-args' own layout and wording, not bash's or
  GNU ld's.
- **Windows** is out of scope: no console API, no Windows-only detection.
- **brush keeps clap in its dependency graph** through uucore (`printf`'s
  formatter), which requires it; none of it reaches the binary.

## Open

### Grammar and values

- [ ] A variadic positional that is not last; `allow_missing_positional`
- [x] A `ValueEnum` matched ignoring case (clap's `ignore_case`): `#[arg(ignore_case)]`
- [x] A negative number routed into a default subcommand's positional
      where it opts in, at any depth, and kept by the root's where only
      that one does
- [x] `numeric`: `+N` and `-N` as values on a flag or positional, with the sign
      kept by `value::Signed<T>`; a plain word declines to the next positional,
      a malformed `+` word is an invalid value, digit shorts and `--` win,
      and the rule follows a default subcommand's first positional
- [x] `choices_strict = false`: choices as suggestions only, on a field whose
      type takes any text; the enum form, a catch-all variant, waits for 0.7
      (see DESIGN.md)
- [x] Custom value parsers in the derive (`parse_with`)
- [ ] Lossless non-UTF-8 on Windows without `unsafe`
- [x] Non-UTF-8 flag names rejected cleanly: an unknown flag, matched as bytes
      and reported with a lossy token
- [x] A short flag whose value is only the next word, never attached
      (`detached_only`): bash's `set -oe` is a bare `-o` (list), then `-e`
- [x] An unreadable `@file` kept as a word, as GNU ld does; a parse error or
      a depth or count limit still fails the expansion
- [~] GNU ld's extras: errors spelling a single-dash long option as written,
      unambiguous abbreviations (`--whole-arch`). Both wait for 0.7: keeping
      the dash style grows `Arg`, a measured regression, and abbreviations
      conflict with exact names

### Defaults and rules

- [x] `env_fallback`, `deprecated_env`
- [x] A group as an enum (usage's `ArgGroup`): derives `ArgGroup` +
      `#[arg(arg_group)]`, flattenable, `Vec` keeps order; the spec pages list
      the members after the other options, as in help (shipped in 0.6.6)
- [x] `validate` expressions: a function or closure, written inline
- [x] Selectors naming an ancestor's global flag: `global("--long")` /
      `global("-s")` in `conflicts`/`requires` resolves at runtime against the
      ancestors' `global` flags, own or of a flattened struct, given on the
      command line, from `env`, or satisfied by a default; a root parses with
      no ancestors, so there it is a runtime error. Any other selector that
      names nothing stays a compile error
- [x] Relations on positionals within one struct: a positional can name a
      conflict or a requirement
- [x] Relations across `flatten`: `conflicts` and `requires` on the parent
      name a flattened flag by spelling, at any depth; the other rules stay
      local
- [x] A field read from the environment only: `#[arg(env = "VAR",
      no_flag)]`, parsed and checked as a flag's variable is, listed in the
      Environment section instead of the options (0.6.7)
- [x] A documented variable read on demand: `env_var!(Cli, "NAME")`, the name
      checked against the command's `env("NAME", …)` at compile time, the
      value converted and its `choices` enforced as a flag's are, the same
      error naming `$NAME` (0.6.7)
- [x] Unknown variables under the program's prefix refused (usage's
      `unknown_env(prefix = "…", allow(…))`): every field's `env`,
      `env_fallback`, `deprecated_env` and every documented `env(…)` known,
      across the whole tree, after help and version and a parse that
      succeeded; a `check` ignores, warns or refuses each (see Decisions),
      and an `#[arg(unknown_env)]` field holds those that pass. A flattened
      struct's runs beside the parsed struct's, the longest prefix judging;
      a subcommand that sets it is a compile error until those compose

### Commands

- [x] `override_self = "last" | "first" | "error"` (usage's
      `args_override_self`, with `first` beyond it), per field or per struct
- [x] `subcommand_negates_reqs`, `args_conflicts_with_subcommands`,
      `subcommand_precedence_over_arg`
- [x] `dont_delimit_trailing_values`: per struct, not inherited by subcommands
- [x] `default_subcommand_help`; completion of the default subcommand's flags
      before it is named
- [x] `default_subcommand_on_empty`
- [x] External subcommands (`cargo foo`), multicall (`argv[0]` selects)
- [ ] Executable views
- [ ] Sigil arguments (`+node@22`), clauses (repeated groups split by `:::`)
- [ ] Mounts: subcommands from a plugin's spec at runtime
- [x] Deprecation: `deprecated` flags, commands and variables, with a warnings
      channel and `deprecated_warn_at` / `deprecated_remove_at`

### Help and errors

- [x] A subcommand's help lists the global flags it inherits
- [x] Examples, a paragraph under a heading, `next_help_heading`,
      `flatten_help`, `warning`
- [x] `effect`, output formats and exit codes in the man and markdown pages
- [x] `hide_default_value`, `hide_env`, `display_order`
- [x] A doc comment's paragraph wrapped to the terminal, an indented line
      kept; `verbatim_doc_comment` keeps every line
- [x] `note = "…"` on a flag or positional (usage's `note`), beside `warning`,
      in the order written
- [x] `help <topic>`: a last word naming a heading shows just its paragraph,
      after following any subcommand names; a heading with no paragraph shows
      the command's page
- [ ] A logo in help
- [x] A doc comment from `include_str!` or `concat!`, left out with a warning
- [x] A `ValueEnum` variant's help from the value, beside `name()`
- [x] Rendered diagnostics with the command line and a caret:
      `Error::render_with_line` and `report_argv`/`report_with_argv`, without
      changing `Error::render` or what `report` prints
- [x] A user palette from the environment (as `GCC_COLORS`): `Palette::with_env`

### Completion

- [ ] A hint that keeps to some extensions. Waits for 0.7: the filter needs
      data in `help::Item` and a new mark in all five completion scripts,
      with a `PERF.md` entry
- [x] A candidate of `complete` with a space or a shell character in it,
      quoted for each shell; clap and usage leave it split in bash
- [x] On an empty word, with no positional to fill and no subcommand to name,
      completion offers the command's visible flags, as usage 7.5 does

### Program surface

- [ ] `update_from`: merge another command line into a held value
- [ ] Testing helpers, declared outputs and exit codes
- [ ] Config-file settings (`setting = "key"`), between env and default
- [ ] Emit usage's KDL spec, so its tools (SDKs, spec diff, completion from
      a spec) work from a winnow-args program
- [x] Metadata usage carries: `surface`, `available_if`, on commands and
      their flags and positionals in the documentation data, and on
      subcommand variants (a variant's `surface` replaces its type's, its
      conditions add to them)
- [x] `no_std` + `alloc` (`std` is a default feature; without it the parser,
      help, errors and completions build, and what needs the operating
      system is left out)

### Conformance, size, ports

- [ ] usage's `binding` corpus run as tests
- [ ] Binary size: mise is 72 % over usage's (1 678 048 bytes against
      974 824, `release-lto`, aarch64; PERF.md step 60). The lexer inlined
      into each struct is 1.4 KB of it, but out of line it costs 5–15 %
      (step 32). `help::Item`'s and `Command`'s rare fields behind one
      pointer saved 106 KB, but a relocation for each pointer made start-up
      7 % more instructions and parsing 1–3 % slower, so it was not done
- [ ] mise's shadow from usage's KDL spec rather than from usage's shadow
- [ ] wild: its parser and integration tests, as for mold
- [ ] brush: `dirs`/`pushd`/`popd` `+N` indices (parsed; brush implements them
      in no engine), `help -m`; brush's `getopts` on winnow-args' lexer, if it pays

## Not gaps

- Prefix inference: usage and winnow-args both refuse it.
- Help templates and clap's styles: `help::Style` and `Theme` instead.
- usage's `flagset`: `flatten`, checked at compile time.
- usage's `value_enum` and `var`: the field's type says both.
