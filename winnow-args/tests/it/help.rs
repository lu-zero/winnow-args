//! Help and version: rendered from doc comments and attributes, requested with
//! `-h`, `--help`, `help <command>`, `-V`, or a bare `arg_required_else_help` call.
//! The text is prose, so these need the `help-text` feature (see
//! `no_help_text.rs` for help without it).

use winnow_args::color::{Ansi, Color, Depth, Paint, Palette, Theme};
use winnow_args::help::Style;
use winnow_args::{Args, Error, ErrorKind, Subcommand, ValueEnum, report, with_env};

/// Dev tools, env vars, and tasks in one CLI
///
/// mise prepares your development environment before each command runs.
#[derive(Args, Debug)]
#[arg(
    name = "mise",
    version = "2026.9.0",
    after_help = "Examples:\n    $ mise use -g node@20"
)]
struct Cli {
    /// Show extra output (repeat for more)
    #[arg(short, long, count, global)]
    verbose: u8,
    /// Change to this directory before executing the command
    #[arg(short = 'C', long, value_name = "DIR", env = "MISE_CD")]
    cd: Option<String>,
    /// Number of jobs to run in parallel
    ///
    /// Defaults to the number of CPUs.
    #[arg(short, long, default = "4", help_heading = "Performance")]
    jobs: Option<u32>,
    /// Internal
    #[arg(long, hide)]
    debug_internal: bool,
    #[arg(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Installs a tool and adds the version to mise.toml
    #[arg(alias = "u")]
    Use(UseArgs),
    /// Replaced by the `help` attribute in the listing.
    #[arg(
        name = "ls",
        alias = "list",
        alias_hidden = "l",
        help = "List installed tools"
    )]
    Ls,
}

#[derive(ValueEnum, Debug)]
enum When {
    Auto,
    Always,
    Never,
    /// Not for users.
    #[arg(hide)]
    Debug,
}

/// Installs a tool and adds the version to mise.toml.
#[derive(Args, Debug)]
#[arg(arg_required_else_help)]
struct UseArgs {
    /// Use the global config file
    #[arg(short, long)]
    global: bool,
    /// Output format
    #[arg(long, choices("json", "toml"))]
    format: Option<String>,
    /// When to use color
    #[arg(long)]
    color: Option<When>,
    /// Tool(s) to add
    #[arg(positional, value_name = "TOOL@VERSION")]
    tools: Vec<String>,
}

fn parse<T: Args>(line: &[&str]) -> Result<T, Error> {
    T::parse_from(line)
}

/// Help at the default width: `COLUMNS` unset whatever the test runner has.
fn help(line: &[&str]) -> String {
    help_at(line, &[])
}

fn help_at(line: &[&str], env: &[(&str, &str)]) -> String {
    let e = parse::<Cli>(line).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::HelpRequested, "{line:?}");
    with_env(env, || e.render_help("mise").unwrap())
}

#[test]
fn short_help_lists_what_is_visible() {
    assert_eq!(
        help(&["-h"]),
        "\
Dev tools, env vars, and tasks in one CLI

Usage: mise [OPTIONS] [COMMAND]

Commands:
  use, u    Installs a tool and adds the version to mise.toml
  ls, list  List installed tools

Options:
  -v, --verbose...  Show extra output (repeat for more)
  -C, --cd <DIR>    Change to this directory before executing the command [env: MISE_CD]
  -h, --help        Print help (see more with '--help')
  -V, --version     Print version

Performance:
  -j, --jobs <JOBS>  Number of jobs to run in parallel [default: 4]

Examples:
    $ mise use -g node@20
"
    );
}

#[test]
fn long_help_has_the_whole_descriptions() {
    let long = help(&["--help"]);
    assert!(long.contains("mise prepares your development environment"));
    assert!(long.contains("          Defaults to the number of CPUs.\n          [default: 4]"));
    assert!(!long.contains("debug-internal"), "hidden flags stay hidden");
}

#[test]
fn a_subcommand_help_names_its_path() {
    let text = help(&["use", "-h"]);
    assert!(text.starts_with("Installs a tool and adds the version to mise.toml.\n\nUsage: mise use [OPTIONS] [TOOL@VERSION]...\n"));
    assert!(text.contains("--format <FORMAT>  Output format [possible values: json, toml]"));
    // A `ValueEnum`'s visible variants, without being declared again.
    assert!(
        text.contains(
            "--color <COLOR>    When to use color [possible values: auto, always, never]"
        ),
        "{text}"
    );
    // A bundle can ask for help too.
    assert!(help(&["-vh"]).starts_with("Dev tools"));
}

#[test]
fn the_help_word_follows_subcommand_names() {
    // Through an alias to the canonical name, and in the long form.
    assert!(help(&["help", "list"]).contains("Usage: mise ls [OPTIONS]"));
    assert!(help(&["help", "u"]).contains("Usage: mise use [OPTIONS]"));
    assert!(help(&["help"]).contains("mise prepares your development environment"));
}

#[derive(Args, Debug)]
#[arg(
    name = "topics",
    heading("Speed", help = "How fast to go.\n\nTuning for parallel work.")
)]
struct TopicCli {
    /// How many jobs to run.
    #[arg(long, help_heading = "Speed")]
    jobs: Option<u32>,
    #[arg(subcommand)]
    command: Option<TopicCommand>,
}

#[derive(Subcommand, Debug)]
enum TopicCommand {
    /// Run it.
    Run,
}

#[test]
fn the_help_word_finds_a_topic() {
    let error = TopicCli::parse_words(&crate::words(&["help", "Speed"])).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::HelpRequested);
    assert_eq!(
        error.render_help("topics").unwrap(),
        "Speed:\n  How fast to go.\n\n  Tuning for parallel work.\n"
    );
    // A word that names no heading still shows the whole page.
    let error = TopicCli::parse_words(&crate::words(&["help", "Nope"])).unwrap_err();
    assert!(
        error
            .render_help("topics")
            .unwrap()
            .contains("Usage: topics")
    );
}

#[derive(Args, Debug)]
#[arg(name = "empty-topics", heading("Empty"), heading("Blank", help = ""))]
struct EmptyTopicCli {
    #[arg(subcommand)]
    command: Option<EmptyTopicCommand>,
}

#[derive(Subcommand, Debug)]
enum EmptyTopicCommand {
    /// Run it.
    Run,
}

#[test]
fn a_topic_with_no_paragraph_shows_the_whole_page() {
    for topic in ["Empty", "Blank"] {
        let error = EmptyTopicCli::parse_words(&crate::words(&["help", topic])).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::HelpRequested);
        assert!(
            error
                .render_help("empty-topics")
                .unwrap()
                .contains("Usage: empty-topics"),
            "{topic}"
        );
    }
}

#[test]
fn a_visible_long_alias_is_listed_and_a_hidden_one_is_not() {
    #[derive(Args, Debug)]
    #[arg(name = "tool", version = "1")]
    struct Tool {
        /// Resume a session.
        #[arg(
            short = 'r',
            short_alias = 's',
            long,
            visible_alias = "session",
            alias = "old"
        )]
        resume: bool,
    }
    let text = parse::<Tool>(&["-h"])
        .unwrap_err()
        .render_help("tool")
        .unwrap();
    assert!(text.contains("-r, -s, --resume, --session"), "{text}");
    assert!(!text.contains("--old"), "{text}");
}

#[test]
fn before_help_usage_and_long_version() {
    /// Sync the tree.
    #[derive(Args, Debug)]
    #[arg(
        name = "tool",
        version = "1.2",
        long_version = "1.2 (abc123, 2026-10-23)",
        before_help = "Short banner.",
        before_long_help = "Long banner.",
        usage = "tool [OPTIONS] <SRC>... <DST>\ntool --list"
    )]
    struct Tool {
        #[arg(long)]
        list: bool,
    }
    let page = |line: &[&str]| {
        parse::<Tool>(line)
            .unwrap_err()
            .render_help("tool")
            .unwrap()
    };
    let short = page(&["-h"]);
    assert!(
        short.starts_with("Short banner.\n\nSync the tree.\n\n"),
        "{short}"
    );
    assert!(
        short.contains("Usage: tool [OPTIONS] <SRC>... <DST>\n       tool --list\n"),
        "{short}"
    );
    assert!(page(&["--help"]).starts_with("Long banner.\n\n"));
    let version = |line: &[&str]| {
        parse::<Tool>(line)
            .unwrap_err()
            .version_text("tool")
            .unwrap()
    };
    assert_eq!(version(&["-V"]), "tool 1.2");
    assert_eq!(version(&["--version"]), "tool 1.2 (abc123, 2026-10-23)");
}

#[test]
fn a_bool_value_and_value_names_in_help() {
    #[derive(Args, Debug)]
    #[arg(name = "tool")]
    struct Tool {
        /// Color the output.
        #[arg(long, bool_value)]
        color: bool,
        /// A point.
        #[arg(long, value_names("X", "Y"))]
        point: Vec<i32>,
    }
    let text = parse::<Tool>(&["-h"])
        .unwrap_err()
        .render_help("tool")
        .unwrap();
    assert!(
        text.contains("--color[=<BOOL>]    Color the output. [possible values: true, false]"),
        "{text}"
    );
    assert!(text.contains("--point <X> <Y>..."), "{text}");
}

#[test]
fn report_prints_and_chooses_the_exit_status() {
    assert_eq!(report(&parse::<Cli>(&["-h"]).unwrap_err(), "mise"), 0);
    let version = parse::<Cli>(&["-V"]).unwrap_err();
    assert_eq!(
        version.version_text("mise").as_deref(),
        Some("mise 2026.9.0")
    );
    assert_eq!(report(&version, "mise"), 0);
    // A bare `arg_required_else_help` call is help, but also a failure.
    let bare = parse::<Cli>(&["use"]).unwrap_err();
    assert!(bare.is_bare_help());
    assert_eq!(report(&bare, "mise"), 2);
    assert_eq!(report(&parse::<Cli>(&["--nope"]).unwrap_err(), "mise"), 2);
}

#[derive(Args, Debug)]
struct OwnsH {
    /// Host to connect to
    #[arg(short = 'h', long)]
    host: Option<String>,
}

#[derive(Args, Debug)]
#[arg(disable_help_flag)]
struct NoHelp {}

#[test]
fn a_declared_or_disabled_help_flag_is_not_supplied() {
    // `-h` is the CLI's own; `--help` is still supplied.
    assert_eq!(
        parse::<OwnsH>(&["-h", "x"]).unwrap().host.as_deref(),
        Some("x")
    );
    assert_eq!(
        parse::<OwnsH>(&["--help"]).unwrap_err().kind(),
        ErrorKind::HelpRequested
    );
    assert_eq!(
        parse::<NoHelp>(&["--help"]).unwrap_err().kind(),
        ErrorKind::UnknownFlag
    );
}

#[test]
fn descriptions_wrap_under_their_column() {
    assert_eq!(
        help_at(&["-h"], &[("COLUMNS", "60")]),
        "\
Dev tools, env vars, and tasks in one CLI

Usage: mise [OPTIONS] [COMMAND]

Commands:
  use, u    Installs a tool and adds the version to
            mise.toml
  ls, list  List installed tools

Options:
  -v, --verbose...  Show extra output (repeat for more)
  -C, --cd <DIR>    Change to this directory before
                    executing the command [env: MISE_CD]
  -h, --help        Print help (see more with '--help')
  -V, --version     Print version

Performance:
  -j, --jobs <JOBS>  Number of jobs to run in parallel
                     [default: 4]

Examples:
    $ mise use -g node@20
"
    );
}

#[test]
fn a_narrow_page_puts_descriptions_under_wide_items() {
    // At 40 columns the column is at most 14 wide: `-C, --cd <DIR>` fits,
    // `-v, --verbose...` goes to its own line.
    let text = help_at(&["-h"], &[("COLUMNS", "40")]);
    assert!(
        text.contains("  -v, --verbose...\n                  Show extra output\n"),
        "{text}"
    );
    for line in text.lines() {
        assert!(
            line.chars().count() <= 40 || !line.contains(' '),
            "{line:?}"
        );
    }
}

#[test]
fn long_help_wraps_its_indented_blocks() {
    let text = help_at(&["--help"], &[("COLUMNS", "50")]);
    assert!(
        text.contains(
            "          Change to this directory before\n          executing the command\n"
        ),
        "{text}"
    );
}

/// Copy files
///
/// Copies each source to the destination, which
/// must exist; with more than one source it is a
/// directory:
///     cp a b dir/
#[derive(Args, Debug)]
#[arg(name = "cp")]
struct Reflowed {}

#[test]
fn a_doc_comment_paragraph_fills_the_width_its_source_did_not() {
    let e = parse::<Reflowed>(&["--help"]).unwrap_err();
    let text = with_env(&[("COLUMNS", "120")], || e.render_help("cp").unwrap());
    assert!(
        text.starts_with(
            "Copy files\n\nCopies each source to the destination, which must exist; \
             with more than one source it is a directory:\n    cp a b dir/\n\n"
        ),
        "{text}"
    );
}

/// Pick a mode
///
/// mode | meaning
/// fast | skips checks
#[derive(Args, Debug)]
#[arg(name = "pick", verbatim_doc_comment)]
struct Verbatim {
    /// One of:
    /// fast
    /// safe
    #[arg(long, verbatim_doc_comment)]
    mode: Option<String>,
}

#[test]
fn a_verbatim_doc_comment_keeps_its_lines() {
    let e = parse::<Verbatim>(&["--help"]).unwrap_err();
    let text = with_env(&[("COLUMNS", "120")], || e.render_help("pick").unwrap());
    assert!(
        text.starts_with("Pick a mode\n\nmode | meaning\nfast | skips checks\n\n"),
        "{text}"
    );
    assert!(
        text.contains("          One of:\n          fast\n          safe\n"),
        "{text}"
    );
}

/// 日本語 日本語 日本語 日本語 日本語 日本語 日本語 日本語
#[cfg(feature = "unicode")]
#[derive(Args, Debug)]
#[arg(name = "wide")]
struct Wide {
    /// 名前 名前
    #[arg(long)]
    name: Option<String>,
}

#[cfg(feature = "unicode")]
#[test]
fn wide_characters_take_two_columns() {
    let e = parse::<Wide>(&["-h"]).unwrap_err();
    let text = with_env(&[("COLUMNS", "40")], || e.render_help("wide").unwrap());
    // Five words are 34 columns and six 41, though six are 23 characters.
    assert!(
        text.starts_with("日本語 日本語 日本語 日本語 日本語\n日本語 日本語 日本語\n\n"),
        "{text}"
    );
}

/// `text` without its SGR escapes.
fn strip(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(at) = rest.find('\u{1b}') {
        out.push_str(&rest[..at]);
        let end = rest[at..].find('m').expect("an SGR sequence ends in `m`");
        rest = &rest[at + end + 1..];
    }
    out + rest
}

fn styled_as(style: Style, line: &[&str], env: &[(&str, &str)]) -> String {
    let e = parse::<Cli>(line).unwrap_err();
    with_env(env, || e.render_help_styled("mise", style).unwrap())
}

fn styled(line: &[&str], env: &[(&str, &str)]) -> String {
    styled_as(Style::CLAP, line, env)
}

#[test]
fn color_paints_without_moving_anything() {
    for line in [&["-h"][..], &["--help"], &["use", "-h"]] {
        for (columns, style) in [
            ("100", Style::COLORED),
            ("50", Style::COLORED),
            ("50", Style::CLAP),
        ] {
            let env = [("COLUMNS", columns)];
            let colored = styled_as(style, line, &env);
            assert_ne!(colored, help_at(line, &env), "{line:?} is painted");
            assert_eq!(
                strip(&colored),
                help_at(line, &env),
                "{line:?} at {columns}"
            );
        }
    }
}

/// `text` in the SGR parameters `sgr`, reset after.
fn sgr(sgr: &str, text: &str) -> String {
    format!("\u{1b}[{sgr}m{text}\u{1b}[0m")
}

/// Shortcut keys, with winnow-args markup in the after-help prose.
#[derive(Args, Debug)]
#[arg(name = "keys", after_help = "`Ctrl+H`  *show help*")]
struct MarkedAfterHelp {
    /// A flag.
    #[arg(long)]
    flag: bool,
}

#[test]
fn after_help_marks_are_painted() {
    let render = |style| {
        with_env(&[], || {
            parse::<MarkedAfterHelp>(&["-h"])
                .unwrap_err()
                .render_help_styled("keys", style)
                .unwrap()
        })
    };
    let plain = render(Style::PLAIN);
    assert!(plain.ends_with("`Ctrl+H`  *show help*\n"), "{plain}");

    let colored = render(Style::COLORED);
    // Marked spans are painted a word at a time so wrapping cannot split a run.
    let expected = format!(
        "{}  {} {}\n",
        sgr("1", "`Ctrl+H`"),
        sgr("3", "show"),
        sgr("3", "help")
    );
    assert!(colored.ends_with(&expected), "{colored:?}");
    assert_eq!(strip(&colored).lines().last(), Some("`Ctrl+H`  show help"));
}

/// Markup in the prose before the page.
#[derive(Args, Debug)]
#[arg(name = "keys", before_help = "`Ctrl+H`  *show help*")]
struct MarkedBeforeHelp {
    /// A flag.
    #[arg(long)]
    flag: bool,
}

#[test]
fn before_help_marks_are_painted() {
    let render = |style| {
        with_env(&[], || {
            parse::<MarkedBeforeHelp>(&["-h"])
                .unwrap_err()
                .render_help_styled("keys", style)
                .unwrap()
        })
    };
    let plain = render(Style::PLAIN);
    assert!(plain.starts_with("`Ctrl+H`  *show help*\n\n"), "{plain}");

    let colored = render(Style::COLORED);
    let expected = format!(
        "{}  {} {}\n\n",
        sgr("1", "`Ctrl+H`"),
        sgr("3", "show"),
        sgr("3", "help")
    );
    assert!(colored.starts_with(&expected), "{colored:?}");
}

/// Trailing whitespace stays outside a painted run so wrapping can trim it.
#[derive(Args, Debug)]
#[arg(name = "padded", long_about = "`aaaaaaaaaa\t bbbbbbbbbb`")]
struct PaddedMark {
    #[arg(long)]
    flag: bool,
}

#[test]
fn a_painted_word_does_not_keep_trailing_space() {
    let render = |style| {
        with_env(&[("COLUMNS", "20")], || {
            parse::<PaddedMark>(&["--help"])
                .unwrap_err()
                .render_help_styled("padded", style)
                .unwrap()
        })
    };
    let plain = render(Style::PLAIN);
    let colored = render(Style::COLORED);
    assert_eq!(strip(&colored), plain, "{colored:?}");
    assert!(plain.contains("aaaaaaaaaa\n"), "{plain:?}");
}

/// Globs in ordinary prose are text, not markup.
#[derive(Args, Debug)]
#[arg(
    name = "globs",
    long_about = "grep --include=*.rs --exclude=*.toml src/**/*.rs '*.lock' pat"
)]
struct MarkedGlobs {
    #[arg(long)]
    flag: bool,
}

#[test]
fn patterns_in_prose_keep_their_stars() {
    let render = |style| {
        with_env(&[], || {
            parse::<MarkedGlobs>(&["--help"])
                .unwrap_err()
                .render_help_styled("globs", style)
                .unwrap()
        })
    };
    let plain = render(Style::PLAIN);
    let colored = render(Style::COLORED);
    assert_eq!(strip(&colored), plain, "{colored:?}");
    for pattern in [
        "--include=*.rs",
        "--exclude=*.toml",
        "src/**/*.rs",
        "'*.lock'",
    ] {
        assert!(colored.contains(pattern), "{pattern}: {colored:?}");
    }
}

/// A command example, indented as a code block, keeps its stars.
#[derive(Args, Debug)]
#[arg(
    name = "patterns",
    after_help = "Examples:\n    grep --include=*.rs --include=*.toml pat\n    ls *.rs src/**/*.rs\n\tfind . -name '*.rs' -o -name '*.toml'"
)]
struct MarkedPatterns {
    #[arg(long)]
    flag: bool,
}

#[test]
fn indented_examples_keep_their_stars() {
    let render = |style| {
        with_env(&[], || {
            parse::<MarkedPatterns>(&["-h"])
                .unwrap_err()
                .render_help_styled("patterns", style)
                .unwrap()
        })
    };
    assert_eq!(strip(&render(Style::COLORED)), render(Style::PLAIN));
}

/// A quoted span that wraps must still pair its backticks.
#[derive(Args, Debug)]
#[arg(
    name = "wrapped",
    after_help = "`a long quoted span that wraps across the width` and then `another quoted span that is long`"
)]
struct MarkedWrap {
    #[arg(long)]
    flag: bool,
}

#[test]
fn marks_across_a_wrap_keep_their_pairs() {
    let render = |style| {
        with_env(&[("COLUMNS", "60")], || {
            parse::<MarkedWrap>(&["-h"])
                .unwrap_err()
                .render_help_styled("wrapped", style)
                .unwrap()
        })
    };
    let plain = render(Style::PLAIN);
    let colored = render(Style::COLORED);
    assert_eq!(strip(&colored), plain, "{colored:?}");
    assert!(colored.contains("\u{1b}[1m"), "{colored:?}");
    assert!(!colored.contains(&sgr("1", "`and then`")), "{colored:?}");
}

#[test]
fn marks_follow_the_grammar() {
    macro_rules! colored {
        ($text:literal) => {{
            #[derive(Args, Debug)]
            #[arg(name = "m", after_help = $text)]
            struct Marked {
                #[arg(long)]
                flag: bool,
            }
            let render = |style| {
                with_env(&[("COLUMNS", "200")], || {
                    parse::<Marked>(&["-h"])
                        .unwrap_err()
                        .render_help_styled("m", style)
                        .unwrap()
                })
            };
            (render(Style::PLAIN), render(Style::COLORED))
        }};
    }
    macro_rules! literal {
        ($($text:literal),* $(,)?) => {$({
            let (plain, colored) = colored!($text);
            assert_eq!(strip(&colored), plain, "{}", $text);
        })*};
    }
    macro_rules! painted {
        ($($text:literal => $shown:literal),* $(,)?) => {$({
            let (_, colored) = colored!($text);
            assert!(strip(&colored).contains($shown), "{}: {colored:?}", $text);
        })*};
    }
    literal![
        "2*3*4",
        "a*b*",
        "\\*not*",
        "*this*/that",
        "***no***",
        "* a*",
        "*a *",
        "*open",
        "    *indented*",
        "\t*tabbed*",
        "`*.rs and *.toml`",
    ];
    painted![
        "plain *emphasis* here" => "plain emphasis here",
        "*two words* x" => "two words x",
        "**strong**: x" => "strong: x",
        "(*x*) y" => "(x) y",
        "\"*quoted*\" x" => "\"quoted\" x",
        "*word*-based" => "word-based",
        "*note.* x" => "note. x",
        "*a **b** c*" => "a **b** c",
        "*.rs is *never* read" => "*.rs is never read",
    ];
}

#[test]
fn color_defaults_to_greens_and_cyans() {
    // 16 colors: bold cyan headings, bold green flags and commands, cyan value
    // names, dim brackets and labels.
    let dim = |t| sgr("2", t);
    let text = styled_as(Style::COLORED, &["-h"], &[]);
    // The program stays plain; in `[NAME]` only the name is colored.
    let usage = format!(
        "{} mise {}{}{} {}{}{}",
        sgr("1;36", "Usage:"),
        dim("["),
        sgr("36", "OPTIONS"),
        dim("]"),
        dim("["),
        sgr("36", "COMMAND"),
        dim("]"),
    );
    assert!(text.contains(&usage), "{text:?}");
    assert!(
        text.contains(&format!("{}\n", sgr("1;36", "Options:"))),
        "{text:?}"
    );
    let cd = format!(
        "  {}, {} {}",
        sgr("1;32", "-C"),
        sgr("1;32", "--cd"),
        sgr("36", "<DIR>")
    );
    assert!(text.contains(&cd), "{text:?}");
    let verbose = format!(
        "{}, {}{}",
        sgr("1;32", "-v"),
        sgr("1;32", "--verbose"),
        dim("...")
    );
    assert!(text.contains(&verbose), "{text:?}");
    let commands = format!("  {}, {}    Installs", sgr("1;32", "use"), sgr("1;32", "u"));
    assert!(text.contains(&commands), "{text:?}");
    // Annotations: dim labels, the environment variable cyan, the default
    // green, possible values bright green.
    let env = format!("{}{}{}", dim("[env: "), sgr("36", "MISE_CD"), dim("]"));
    assert!(text.contains(&env), "{text:?}");
    let default = format!("{}{}{}", dim("[default: "), sgr("32", "4"), dim("]"));
    assert!(text.contains(&default), "{text:?}");
    let text = styled_as(Style::COLORED, &["use", "-h"], &[]);
    let tools = format!(
        "  {}{}{}{}  Tool(s) to add",
        dim("["),
        sgr("36", "TOOL@VERSION"),
        dim("]"),
        dim("...")
    );
    assert!(text.contains(&tools), "{text:?}");
    let choices = format!(
        "{}{}, {}{}",
        dim("[possible values: "),
        sgr("92", "json"),
        sgr("92", "toml"),
        dim("]")
    );
    assert!(text.contains(&choices), "{text:?}");

    // 256 colors: teal 73, green 71, slate teal 109, gray 245 frames.
    let at256 = Style::at(Palette::DEFAULT_256, Depth::Ansi256);
    let text = styled_as(at256, &["-h"], &[]);
    let usage = format!(
        "{} mise {}{}{}",
        sgr("1;38;5;73", "Usage:"),
        sgr("38;5;245", "["),
        sgr("38;5;109", "OPTIONS"),
        sgr("38;5;245", "]")
    );
    assert!(text.contains(&usage), "{text:?}");
    let cd = format!("{} {}", sgr("1;38;5;71", "--cd"), sgr("38;5;109", "<DIR>"));
    assert!(text.contains(&cd), "{text:?}");
    let env = format!("{}{}", sgr("38;5;245", "[env: "), sgr("38;5;37", "MISE_CD"));
    assert!(text.contains(&env), "{text:?}");
    let default = format!("{}{}", sgr("38;5;245", "[default: "), sgr("38;5;72", "4"));
    assert!(text.contains(&default), "{text:?}");
    let text = styled_as(at256, &["use", "-h"], &[]);
    assert!(text.contains(&sgr("38;5;71", "auto")), "{text:?}");

    // clap leaves annotations plain.
    let text = styled_as(Style::CLAP, &["use", "-h"], &[]);
    assert!(text.contains("[possible values: json, toml]"), "{text:?}");

    // No yellow anywhere in either default.
    for palette in [Palette::DEFAULT, Palette::DEFAULT_256] {
        let e = parse::<Cli>(&["--fore"]).unwrap_err();
        let text = e.render(Style::at(palette, palette.depth()))
            + &styled_as(Style::at(palette, palette.depth()), &["--help"], &[]);
        assert!(!text.contains("33m") && !text.contains(";136m"), "{text:?}");
    }
}

#[test]
fn an_example_is_painted_word_by_word() {
    #[derive(Args, Debug)]
    #[arg(
        name = "t",
        example = "t -vj 2 --cd=src run <FILE>... -- 'a b' | wc # count",
        example = "t run -x -9"
    )]
    struct Painted {
        #[arg(short, long, count, global)]
        verbose: u8,
        #[arg(short, long)]
        jobs: Option<u32>,
        #[arg(long)]
        cd: Option<String>,
        #[arg(subcommand)]
        command: Option<Run>,
    }
    #[derive(Subcommand, Debug)]
    enum Run {
        Run,
    }
    let e = parse::<Painted>(&["-h"]).unwrap_err();
    let text = with_env(&[], || e.render_help_styled("t", Style::COLORED).unwrap());
    let (flag, code) = (|t| sgr("1;32", t), |t| sgr("1", t));
    let line = [
        code("t"),
        flag("-vj"),
        code("2"),
        flag("--cd") + &code("=src"),
        flag("run"),
        sgr("36", "<FILE>..."),
        flag("--"),
        code("'a b'"),
        sgr("2", "|"),
        code("wc"),
        sgr("2", "# count"),
    ]
    .join(" ");
    assert!(text.contains(&line), "{text:?}");
    // `-x` names no flag of `run`, and `-9` is a number.
    let line = [code("t"), flag("run"), code("-x"), code("-9")].join(" ");
    assert!(text.contains(&line), "{text:?}");
    let plain = with_env(&[], || e.render_help("t").unwrap());
    assert!(plain.contains("  $ t -vj 2 --cd=src run <FILE>... -- 'a b' | wc # count\n"));
}

#[test]
fn quoted_spans_in_descriptions_are_code() {
    let text = styled_as(Style::COLORED, &["use", "-h"], &[]);
    // "Installs a tool and adds the version to mise.toml." has none; the
    // `help` example's "as `name@version`" is checked where it is written.
    assert!(!text.contains("\u{1b}[1m`"), "{text:?}");
    #[derive(Args, Debug)]
    struct Quoted {
        /// Tools as `name@version`, or `name` alone, `unpaired
        #[arg(positional)]
        tools: Vec<String>,
    }
    let e = parse::<Quoted>(&["-h"]).unwrap_err();
    let text = with_env(&[], || e.render_help_styled("q", Style::COLORED).unwrap());
    let quoted = format!(
        "Tools as {}, or {} alone, `unpaired",
        sgr("1", "`name@version`"),
        sgr("1", "`name`")
    );
    assert!(text.contains(&quoted), "{text:?}");
    let plain = with_env(&[], || e.render_help("q").unwrap());
    assert!(plain.contains("Tools as `name@version`, or `name` alone, `unpaired"));
}

#[test]
fn color_uses_clap_codes() {
    // clap 4's default styles for the bench CLI (bold and underline in help,
    // color only in errors), with each paint written as one
    // sequence (`1;4` where clap writes `1` then `4`): the same on screen.
    let text = styled(&["-h"], &[]);
    assert!(
        text.contains("\u{1b}[1;4mUsage:\u{1b}[0m \u{1b}[1mmise\u{1b}[0m [OPTIONS] [COMMAND]"),
        "{text:?}"
    );
    assert!(text.contains("\u{1b}[1;4mOptions:\u{1b}[0m\n"), "{text:?}");
    assert!(
        text.contains("  \u{1b}[1m-v\u{1b}[0m, \u{1b}[1m--verbose\u{1b}[0m...  Show extra output"),
        "{text:?}"
    );
    assert!(
        text.contains("  \u{1b}[1muse\u{1b}[0m, \u{1b}[1mu\u{1b}[0m    Installs"),
        "{text:?}"
    );
    // Placeholders stay plain, as in clap.
    assert!(text.contains("\u{1b}[1m--cd\u{1b}[0m <DIR>"), "{text:?}");
}

#[test]
fn color_follows_the_environment() {
    let auto = |env: &[(&str, &str)], terminal| with_env(env, || Style::auto_for(terminal));
    // Under `with_env` a terminal does not count: only the variables decide.
    assert_eq!(auto(&[], true), Style::PLAIN);
    assert_eq!(auto(&[("CLICOLOR_FORCE", "1")], false), Style::COLORED);
    assert_eq!(auto(&[("CLICOLOR_FORCE", "0")], false), Style::PLAIN);
    assert_eq!(
        auto(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "1")], true),
        Style::PLAIN
    );
    // An empty `NO_COLOR` refuses nothing.
    assert_eq!(
        auto(&[("CLICOLOR_FORCE", "1"), ("NO_COLOR", "")], false),
        Style::COLORED
    );
}

#[test]
fn errors_paint_what_was_typed() {
    let e = parse::<Cli>(&["--fore"]).unwrap_err();
    assert_eq!(
        e.render(Style::CLAP),
        "\u{1b}[1;31merror:\u{1b}[0m unknown flag `\u{1b}[33m--fore\u{1b}[0m`\n\n\
         For more information, try '\u{1b}[1m--help\u{1b}[0m'."
    );
    assert_eq!(
        e.render(Style::PLAIN),
        format!("error: {e}\n\nFor more information, try '--help'.")
    );
}

#[test]
fn depth_follows_the_terminal_and_the_environment() {
    let depth = |env: &[(&str, &str)]| with_env(env, || Depth::detect(true));
    let forced = |env: &[(&str, &str)]| {
        let mut all = vec![("CLICOLOR_FORCE", "1")];
        all.extend_from_slice(env);
        with_env(&all, || Depth::detect(false))
    };
    // Under `with_env` nothing is a terminal: only forcing gives color.
    assert_eq!(depth(&[("TERM", "xterm")]), Depth::None);
    assert_eq!(forced(&[]), Depth::Ansi16);
    assert_eq!(forced(&[("TERM", "xterm-256color")]), Depth::Ansi256);
    assert_eq!(forced(&[("TERM", "screen-256")]), Depth::Ansi256);
    assert_eq!(forced(&[("COLORTERM", "truecolor")]), Depth::TrueColor);
    assert_eq!(forced(&[("COLORTERM", "24bit")]), Depth::TrueColor);
    assert_eq!(forced(&[("TERM", "xterm-direct")]), Depth::TrueColor);
    assert_eq!(forced(&[("TERM_PROGRAM", "iTerm.app")]), Depth::TrueColor);
    assert_eq!(
        forced(&[("TERM_PROGRAM", "Apple_Terminal")]),
        Depth::Ansi256
    );
    // `NO_COLOR` wins over everything; an empty one says nothing.
    assert_eq!(
        forced(&[("NO_COLOR", "1"), ("COLORTERM", "truecolor")]),
        Depth::None
    );
    assert_eq!(forced(&[("NO_COLOR", "")]), Depth::Ansi16);
    // `FORCE_COLOR` levels. A number is a floor, not a cap.
    let force = |level| with_env(&[("FORCE_COLOR", level)], || Depth::detect(false));
    assert_eq!(force(""), Depth::Ansi16);
    assert_eq!(force("true"), Depth::Ansi16);
    assert_eq!(force("2"), Depth::Ansi256);
    assert_eq!(force("3"), Depth::TrueColor);
    assert_eq!(force("0"), Depth::None);
    assert_eq!(force("false"), Depth::None);
    // A forced level is a floor: the terminal may say more.
    assert_eq!(
        with_env(&[("FORCE_COLOR", "1"), ("COLORTERM", "truecolor")], || {
            Depth::detect(false)
        }),
        Depth::TrueColor
    );
}

#[test]
fn depth_reads_variables_from_the_caller() {
    use std::ffi::OsString;
    let lookup = |vars: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            vars.iter()
                .find(|(k, _)| *k == name)
                .map(|(_, v)| OsString::from(v))
        }
    };
    // The caller's variables, not the process environment, decide.
    assert_eq!(
        Depth::detect_with(true, lookup(&[("TERM", "xterm")])),
        Depth::Ansi16
    );
    assert_eq!(
        Depth::detect_with(true, lookup(&[("TERM", "xterm"), ("NO_COLOR", "1")])),
        Depth::None
    );
    assert_eq!(Depth::detect_with(true, lookup(&[])), Depth::None);
    assert_eq!(
        Depth::detect_with(false, lookup(&[("TERM", "xterm")])),
        Depth::None
    );
    // The terminal is taken as given, even under `with_env`.
    assert_eq!(
        with_env(&[("NO_COLOR", "1")], || {
            Depth::detect_with(true, lookup(&[("TERM", "xterm-256color")]))
        }),
        Depth::Ansi256
    );
}

#[test]
fn starred_spans_in_descriptions_are_emphasis() {
    /// Copies **every file**, *slowly*.
    #[derive(Args, Debug)]
    struct Starred {
        /// A glob as *.rs or *.toml, 2*3*4, a*b*, **never** *a `*` b* \*not* ***no*** *open
        #[arg(positional)]
        globs: Vec<String>,
        /// * a bullet, ** two, and (*this*), **that**.
        #[arg(short)]
        x: bool,
        #[arg(short, help_heading = "*Rarely* needed")]
        y: bool,
    }
    let e = parse::<Starred>(&["-h"]).unwrap_err();
    let text = with_env(&[], || e.render_help_styled("s", Style::COLORED).unwrap());
    let about = format!(
        "Copies {} {}, {}.",
        sgr("1", "every"),
        sgr("1", "file"),
        sgr("3", "slowly")
    );
    assert!(text.starts_with(&about), "{text:?}");
    let globs = format!(
        "A glob as *.rs or *.toml, 2*3*4, a*b*, {} {} {} {} \\*not* ***no*** *open",
        sgr("1", "never"),
        sgr("3", "a"),
        sgr("3", "`*`"),
        sgr("3", "b")
    );
    assert!(text.contains(&globs), "{text:?}");
    let bullet = format!(
        "* a bullet, ** two, and ({}), {}.",
        sgr("3", "this"),
        sgr("1", "that")
    );
    assert!(text.contains(&bullet), "{text:?}");
    // In a heading a span is the heading's paint and its own.
    let heading = format!("{}{}", sgr("1;3;36", "Rarely"), sgr("1;36", " needed:"));
    assert!(text.contains(&heading), "{text:?}");
    // The painted stars go; unpainted, the text is as written.
    let plain = with_env(&[], || e.render_help("s").unwrap());
    assert!(strip(&text).starts_with("Copies every file, slowly.\n"));
    assert!(plain.starts_with("Copies **every file**, *slowly*.\n"));
    // A palette paints each on its own, or not at all.
    let own = Palette {
        emphasis: Paint::ansi(Ansi::Cyan),
        strong: Paint::NONE,
        ..Palette::DEFAULT
    };
    let style = Style::at(own, Depth::Ansi16);
    let text = with_env(&[], || e.render_help_styled("s", style).unwrap());
    assert!(text.contains(&sgr("36", "slowly")), "{text:?}");
    assert!(text.contains("**every file**"), "{text:?}");
    let text = with_env(&[], || e.render_help_styled("s", Style::CLAP).unwrap());
    assert!(text.contains("**every file**, *slowly*"), "{text:?}");
    // Stars that paint nothing mark nothing: the quoted span is still code.
    let code = Palette {
        emphasis: Paint::NONE,
        strong: Paint::NONE,
        ..Palette::DEFAULT
    };
    let style = Style::at(code, Depth::Ansi16);
    let text = with_env(&[], || e.render_help_styled("s", style).unwrap());
    assert!(
        text.contains(&format!("*a {} b*", sgr("1", "`*`"))),
        "{text:?}"
    );
}

#[test]
fn a_rich_theme_falls_back_by_depth() {
    const ORANGE: Color = Color::Rgb(255, 135, 0);
    let rich = Palette {
        header: Paint::fg(ORANGE).bold(),
        ..Palette::DEFAULT
    };
    let theme = Theme {
        truecolor: Some(rich),
        ..Theme::DEFAULT
    };
    let usage = |depth| {
        let e = parse::<Cli>(&["-h"]).unwrap_err();
        let style = Style::at(theme.palette(depth), depth);
        let text = with_env(&[], || e.render_help_styled("mise", style).unwrap());
        text.lines()
            .find(|l| l.contains("Usage:"))
            .unwrap()
            .to_owned()
    };
    assert!(usage(Depth::TrueColor).starts_with("\u{1b}[1;38;2;255;135;0mUsage:\u{1b}[0m"));
    // Below 24-bit the theme's own palettes are used as they are.
    assert!(usage(Depth::Ansi256).starts_with("\u{1b}[1;38;5;73mUsage:\u{1b}[0m"));
    assert!(usage(Depth::Ansi16).starts_with("\u{1b}[1;36mUsage:\u{1b}[0m"));
    assert_eq!(usage(Depth::None), "Usage: mise [OPTIONS] [COMMAND]");
    // A palette used below its depth maps each color to the nearest one.
    let e = parse::<Cli>(&["-h"]).unwrap_err();
    let text = with_env(&[], || {
        e.render_help_styled("mise", Style::at(rich, Depth::Ansi256))
            .unwrap()
    });
    assert!(text.contains("\u{1b}[1;38;5;208mUsage:"), "{text:?}");
    let text = with_env(&[], || {
        e.render_help_styled("mise", Style::at(rich, Depth::Ansi16))
            .unwrap()
    });
    assert!(text.contains("\u{1b}[1;33mUsage:"), "{text:?}");
}

/// bash's builtins: help is `--help`, and `-h` is an unknown flag.
#[derive(Args, Debug)]
#[arg(disable_help_short)]
struct LongHelpOnly {
    /// Print physical directory.
    #[arg(short = 'P')]
    physical: bool,
}

#[test]
fn disable_help_short_keeps_only_the_long_help_flag() {
    assert!(parse::<LongHelpOnly>(&["-P"]).unwrap().physical);
    assert_eq!(
        parse::<LongHelpOnly>(&["-h"]).unwrap_err().kind(),
        ErrorKind::UnknownFlag
    );
    let e = parse::<LongHelpOnly>(&["--help"]).unwrap_err();
    assert_eq!(e.kind(), ErrorKind::HelpRequested);
    let text = e.render_help("pwd").unwrap();
    assert!(
        text.contains("      --help\n          Print help\n"),
        "{text}"
    );
    assert!(!text.contains("-h,"), "{text}");
}

/// Every spelling and value form a flag can have, as help spells them.
#[derive(Args, Debug)]
#[arg(plus_options, disable_help_flag)]
struct Spellings {
    #[arg(short = 'e', plus = 'e')]
    errexit: Option<bool>,
    #[arg(short = 'o', value_name = "OPT")]
    enable: Vec<String>,
    #[arg(plus = 'o', value_name = "OPT")]
    disable: Vec<String>,
    #[arg(short = 'l', short_alias = 'L')]
    list: bool,
    #[arg(long, require_equals, value_name = "PORT")]
    inspect: Option<u16>,
    #[arg(long, value_name = "WHEN", default_missing = "auto")]
    pager: Option<String>,
    #[arg(long, require_equals, value_name = "KIND", default_missing = "fast")]
    build_id: Option<String>,
    #[arg(long, values = 3, value_name = "V")]
    platform: Vec<String>,
}

#[test]
fn help_spells_every_form_of_a_flag() {
    let text = winnow_args::help::render(Spellings::HELP, &["x"], false);
    for row in [
        "  -e, +e",
        "  -o <OPT>...",
        "  +o <OPT>...",
        "  -l, -L",
        "      --inspect[=<PORT>]",
        "      --pager [<WHEN>]",
        "      --build-id[=<KIND>]",
        "      --platform <V> <V> <V>...",
    ] {
        assert!(
            text.lines().any(|line| line.trim_end() == row),
            "{row:?} in\n{text}"
        );
    }
}

#[test]
fn auto_styles_follow_the_environment_of_their_stream() {
    // Under `with_env` neither stream counts as a terminal: plain unless forced.
    assert_eq!(with_env(&[], Style::auto), Style::PLAIN);
    assert_eq!(with_env(&[], Style::auto_stderr), Style::PLAIN);
    let forced = [("FORCE_COLOR", "1")];
    let colored = with_env(&forced, || Style::auto_for(false));
    assert_ne!(colored, Style::PLAIN);
    assert_eq!(with_env(&forced, Style::auto), colored);
    assert_eq!(with_env(&forced, Style::auto_stderr), colored);
}

#[test]
fn the_program_is_the_declared_name_or_the_one_it_runs_as() {
    #[derive(Args)]
    #[arg(name = "tool")]
    struct Named {}
    #[derive(Args)]
    struct Unnamed {}
    assert_eq!(Named::program(), "tool");
    let running = std::env::args_os().next().unwrap();
    let file_name = std::path::Path::new(&running).file_name().unwrap();
    assert_eq!(Unnamed::program(), file_name.to_string_lossy());
}

#[test]
fn the_help_flag_names_the_other_spelling_as_a_flag() {
    let page = styled_as(Style::COLORED, &["--help"], &[]);
    assert!(page.contains("see a summary with '\u{1b}["), "{page:?}");
    assert!(strip(&page).contains("see a summary with '-h'"), "{page:?}");
}

/// bash's usage line, written by hand.
#[derive(Args, Debug)]
#[arg(name = "set", usage = "set [-abef] [-o option-name] [--] <ARG>...")]
struct HandUsage {
    #[arg(short)]
    a: bool,
}

#[test]
fn a_usage_written_by_hand_is_painted_as_a_made_one() {
    use winnow_args::help::render_styled;
    let plain = render_styled(HandUsage::HELP, &["set"], false, 80, Style::PLAIN);
    assert!(
        plain.contains("Usage: set [-abef] [-o option-name] [--] <ARG>...\n"),
        "{plain}"
    );
    let at256 = Style::at(Palette::DEFAULT_256, Depth::Ansi256);
    let text = render_styled(HandUsage::HELP, &["set"], false, 80, at256);
    let frame = |text: &str| sgr("38;5;245", text);
    let flag = |text: &str| sgr("1;38;5;71", text);
    let expected = format!(
        "{} set {}{}{} {}{} option-name{} {}{}{} {}{}\n",
        sgr("1;38;5;73", "Usage:"),
        frame("["),
        flag("-abef"),
        frame("]"),
        frame("["),
        flag("-o"),
        frame("]"),
        frame("["),
        flag("--"),
        frame("]"),
        sgr("38;5;109", "<ARG>"),
        frame("..."),
    );
    assert!(text.contains(&expected), "{text:?}");
}

#[test]
fn usage_has_a_paint_of_its_own() {
    use winnow_args::help::render_styled;
    // As the other headings by default.
    let at256 = Style::at(Palette::DEFAULT_256, Depth::Ansi256);
    let text = render_styled(HandUsage::HELP, &["set"], false, 80, at256);
    assert!(text.contains(&sgr("1;38;5;73", "Usage:")), "{text:?}");
    assert!(text.contains(&sgr("1;38;5;73", "Options:")), "{text:?}");
    // Apart, as clap styles it.
    let palette = Palette {
        usage: Some(Paint::fg(Color::Ansi256(71)).underline()),
        ..Palette::DEFAULT_256
    };
    let text = render_styled(
        HandUsage::HELP,
        &["set"],
        false,
        80,
        Style::at(palette, Depth::Ansi256),
    );
    assert!(text.contains(&sgr("4;38;5;71", "Usage:")), "{text:?}");
    assert!(text.contains(&sgr("1;38;5;73", "Options:")), "{text:?}");
}
