//! Fragments the derive writes when `WINNOW_ARGS_SPEC` is set at compile time.
//!
//! Unset, this test does nothing: the derive writes no files. `just check`
//! sets the variable for this test alone, and the assertions below read the
//! fragments back.

#![cfg(feature = "derive")]
// The structs exist so the derive writes them. The test reads the files.
#![allow(dead_code)]

use std::net::IpAddr;
use std::path::Path;

use winnow_args::{ArgGroup, Args, Subcommand, ValueEnum};
use winnow_args_spec::Catalog;

/// Root.
#[derive(Args)]
#[arg(
    name = "spec-tool",
    long_only,
    author = "Ann:Bo",
    surface = "advanced",
    available_if("debug", "tests"),
    available_if("released")
)]
struct SpecCli {
    /// say "hi"
    #[arg(positional)]
    names: Vec<String>,
    #[arg(arg_group)]
    mode: Option<SpecMode>,
    /// Verbose.
    #[arg(
        short,
        long,
        global,
        surface = "public",
        available_if = "new",
        available_if("again")
    )]
    verbose: bool,
    #[arg(flatten)]
    plain: SpecPlain,
    #[arg(subcommand)]
    command: SpecCommand,
}

/// A mode held as one enum: its members go where the field stands.
#[derive(ArgGroup)]
enum SpecMode {
    /// Go fast.
    Fast,
    /// Go slow, at a when.
    #[arg(short = 's', long = "slow", value_name = "WHEN")]
    Slow(SpecWhen),
}

/// Flags with no rules of their own.
#[derive(Args)]
struct SpecPlain {
    /// Quiet.
    #[arg(short, long)]
    quiet: bool,
}

/// Commands.
#[derive(Subcommand)]
enum SpecCommand {
    /// Run it.
    #[arg(surface = "operators", available_if("unix", "debug", "root"))]
    Run(SpecRun),
    /// Success.
    #[arg(surface = "tests")]
    True,
}

/// A variant whose fields carry the metadata.
#[derive(Subcommand)]
enum SpecNamedVariant {
    /// Build it.
    #[arg(surface = "builders", available_if("nightly"), available_if("again"))]
    Build {
        /// How many.
        #[arg(long)]
        jobs: usize,
    },
}

/// One run.
#[derive(Args)]
#[arg(surface = "default", available_if = "root")]
struct SpecRun {
    /// When.
    #[arg(long)]
    when: SpecWhen,
    /// Not the enum of that name below: the `use` above says which it is.
    #[arg(long)]
    bind: Option<IpAddr>,
    /// The library's own choices, which no derive writes.
    #[arg(long)]
    completions: Option<winnow_args::complete::Shell>,
}

/// When to run.
#[derive(ValueEnum)]
enum SpecWhen {
    Auto,
    Always,
}

// Two files, and a type named `Opts` in each: the module a variant names
// says which.
#[path = "spec/add.rs"]
mod add;
#[path = "spec/remove.rs"]
mod remove;

/// Changes.
#[derive(Subcommand)]
enum SpecChange {
    Add(add::Opts),
    Remove(remove::Opts),
    /// List them.
    #[arg(spec = "SpecListOpts")]
    List(list::Opts),
    #[arg(spec = "SpecListOpts")]
    Ls(Listing),
}

// A third `Opts`, in this file: a name of its own, stated where it is held,
// also through an alias.
mod list {
    use winnow_args::Args;

    #[derive(Args)]
    #[arg(spec = "SpecListOpts")]
    pub struct Opts {
        /// Every one.
        #[arg(long)]
        all: bool,
    }
}

type Listing = list::Opts;

// A `use` in a function is the function's: `bind` is still `std`'s `IpAddr`,
// and a type derived in the function has `places::IpAddr`.
fn home() -> bool {
    use places::IpAddr;

    #[derive(Args)]
    struct SpecLocal {
        #[arg(long)]
        place: IpAddr,
    }

    matches!(IpAddr::Home, IpAddr::Home)
}

mod places {
    /// A type of the standard library has this name too.
    #[derive(winnow_args::ValueEnum)]
    pub enum IpAddr {
        Home,
        Away,
    }

    #[derive(winnow_args::Args)]
    pub struct SpecPlace {
        #[arg(long)]
        place: IpAddr,
    }
}

#[test]
fn types_of_one_name_are_told_apart() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecChange")
        .unwrap_or_else(|error| panic!("{error}"));
    let flags: Vec<_> = command
        .subcommands
        .iter()
        .map(|sub| sub.command.items[0].long.as_deref().unwrap())
        .collect();
    assert_eq!(flags, ["force", "recursive", "all", "all"]);
    // Neither `Opts` is a command of its own, and each can be asked for.
    assert_eq!(
        catalog.roots(),
        [
            "SpecBoth",
            "SpecBox",
            "SpecChange",
            "SpecChoices",
            "SpecCli",
            "SpecConstVersion",
            "SpecDeprecated",
            "SpecDupA",
            "SpecDupB",
            "SpecEnv",
            "SpecEnvViewer",
            "SpecLocal",
            "SpecNamedVariant",
            "SpecNoFlag",
            "SpecPages",
            "SpecPaint",
            "SpecPaintBox",
            "SpecPlace",
            "SpecSaid",
            "SpecSaidChoices",
            "SpecTools"
        ]
    );
    // `self::SpecInner` and `super::Opts` of an inline module, below a `use<>`.
    let both = catalog.stitch("SpecBoth").unwrap();
    let flags: Vec<_> = both.items.iter().map(|item| item.long.as_deref()).collect();
    assert_eq!(flags, [Some("both"), Some("force")]);
    let one = catalog.stitch("remove::Opts").unwrap();
    assert_eq!(one.items[0].long.as_deref(), Some("recursive"));
    let error = catalog.stitch("Opts").unwrap_err().to_string();
    assert!(
        error.contains("add::Opts") && error.contains("remove::Opts"),
        "{error}"
    );
}

#[test]
fn availability_metadata_is_carried() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecCli")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(command.surface.as_deref(), Some("advanced"));
    assert_eq!(command.available_if, ["debug", "tests", "released"]);
    let verbose = command
        .items
        .iter()
        .find(|item| item.long.as_deref() == Some("verbose"))
        .unwrap();
    assert_eq!(verbose.surface.as_deref(), Some("public"));
    assert_eq!(verbose.available_if, ["new", "again"]);
    let run = command
        .subcommands
        .iter()
        .find(|sub| sub.name == "run")
        .unwrap();
    assert_eq!(run.command.surface.as_deref(), Some("operators"));
    assert_eq!(run.command.available_if, ["root", "unix", "debug"]);
    let yes = command
        .subcommands
        .iter()
        .find(|sub| sub.name == "true")
        .unwrap();
    assert_eq!(yes.command.surface.as_deref(), Some("tests"));
    assert!(yes.command.available_if.is_empty());
    let named = catalog
        .stitch("SpecNamedVariant")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        named.subcommands[0].command.surface.as_deref(),
        Some("builders")
    );
    assert_eq!(
        named.subcommands[0].command.available_if,
        ["nightly", "again"]
    );
}

/// What a page says beyond its lists.
#[derive(Args)]
#[arg(
    name = "spec-pages",
    default_subcommand = "m",
    effect = "write",
    example("spec-pages -p world", header = "Try it", help = "Merges nothing."),
    example = "spec-pages query",
    heading("Roots", help = "Said by the command."),
    output("pretty", default, help = "For people"),
    exit_code(0, "done"),
    env(
        "WA_SPEC_ROOT",
        help = "Where specs are read.",
        default_note = "/etc",
        in_short_help
    ),
    env(
        "WA_SPEC_COLOR",
        help = "When to paint.",
        choices("always" = "Force color", "auto", "never")
    ),
    env("WA_OLD", help = "Gone.", deprecated = "use WA_SPEC_ROOT", hide)
)]
struct SpecPages {
    #[arg(flatten)]
    roots: SpecRoots,
    #[arg(subcommand)]
    command: Option<SpecPagesCommand>,
}

#[derive(Args)]
#[arg(
    next_help_heading = "Roots",
    heading("Roots", help = "Said by the group."),
    heading("Other", help = "Only the group says this."),
    output("json", framing = "json"),
    exit_code(64, "no such root")
)]
struct SpecRoots {
    /// The tree.
    #[arg(long)]
    root: Option<String>,
    /// Elsewhere.
    #[arg(
        long,
        help_heading = "Other",
        effect = "destructive",
        note = "Kept for old scripts.",
        warning = "Not for use.",
        note = "Say --reset instead."
    )]
    wipe: bool,
}

#[derive(Subcommand)]
enum SpecPagesCommand {
    /// Merge.
    #[arg(alias_hidden = "m")]
    Merge,
    /// Query.
    #[arg(example = "spec-pages query zlib", effect = "read")]
    Query {
        /// What to ask about.
        #[arg(positional)]
        atom: String,
        #[arg(flatten)]
        roots: SpecRoots,
    },
}

#[test]
fn what_a_page_says_beyond_its_lists_is_in_the_fragments() {
    #[cfg(feature = "help-text")]
    use winnow_args_spec::AdmonitionKind;
    use winnow_args_spec::{Effect, ExitCode};
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecPages")
        .unwrap_or_else(|error| panic!("{error}"));
    // Named by a spelling help does not show, and found all the same.
    assert_eq!(command.default_subcommand.as_deref(), Some("m"));
    assert!(command.is_default(&command.subcommands[0]));
    assert!(!command.is_default(&command.subcommands[1]));
    assert_eq!(command.effect, Some(Effect::Write));
    let examples: Vec<_> = command.examples.iter().map(|e| e.code.as_str()).collect();
    assert_eq!(examples, ["spec-pages -p world", "spec-pages query"]);
    assert_eq!(command.examples[0].header, "Try it");
    // A flattened struct's fields are under its heading, unless they name one.
    assert_eq!(command.items[0].heading.as_deref(), Some("Roots"));
    assert_eq!(command.items[1].heading.as_deref(), Some("Other"));
    assert_eq!(command.items[1].effect, Some(Effect::Destructive));
    // Its outputs and exit codes are the command's too.
    let outputs: Vec<_> = command.outputs.iter().map(|o| o.name.as_str()).collect();
    assert_eq!(outputs, ["pretty", "json"]);
    assert!(command.outputs[0].default);
    assert_eq!(command.outputs[1].framing, "json");
    let codes: Vec<u8> = command.exit_codes.iter().map(|e| e.code).collect();
    assert_eq!(codes, [0, 64]);
    assert!(matches!(&command.exit_codes[1], ExitCode { code: 64, .. }));
    // The documented variables are in the fragments, hidden ones included.
    let envs: Vec<_> = command.env_vars.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(envs, ["WA_SPEC_ROOT", "WA_SPEC_COLOR", "WA_OLD"]);
    assert_eq!(command.env_vars[0].default_note, "/etc");
    assert!(command.env_vars[0].in_short_help);
    assert!(!command.env_vars[1].in_short_help);
    assert_eq!(command.env_vars[1].choices, ["always", "auto", "never"]);
    assert_eq!(command.env_vars[1].choice_help, ["Force color", "", ""]);
    assert!(command.env_vars[2].hide);
    assert_eq!(
        command.env_vars[2]
            .deprecated
            .as_ref()
            .map(|d| d.message.as_str()),
        Some("use WA_SPEC_ROOT")
    );
    // A variant with fields is a command of its own.
    let query = &command.subcommands[1].command;
    assert_eq!(query.name, "query");
    assert_eq!(query.effect, Some(Effect::Read));
    assert_eq!(query.examples[0].code, "spec-pages query zlib");
    let labels: Vec<_> = query
        .items
        .iter()
        .map(|item| item.value_name.as_deref().or(item.long.as_deref()).unwrap())
        .collect();
    assert_eq!(labels, ["ATOM", "ROOT", "wipe"]);
    #[cfg(feature = "help-text")]
    {
        assert_eq!(command.examples[0].help, "Merges nothing.");
        // What the command says of a heading is read first.
        assert_eq!(command.heading_help("Roots"), Some("Said by the command."));
        assert_eq!(
            command.heading_help("Other"),
            Some("Only the group says this.")
        );
        let blocks: Vec<_> = command.items[1]
            .admonitions
            .iter()
            .map(|b| (b.kind, b.text.as_str()))
            .collect();
        assert_eq!(
            blocks,
            [
                (AdmonitionKind::Note, "Kept for old scripts."),
                (AdmonitionKind::Warning, "Not for use."),
                (AdmonitionKind::Note, "Say --reset instead."),
            ]
        );
        assert_eq!(command.exit_codes[1].help, "no such root");
    }
}

/// Two enums of one name in a file, each with a variant that has fields:
/// the name each states is their variants' too.
mod dup_a {
    #[derive(winnow_args::Subcommand)]
    #[arg(spec = "SpecDupA")]
    pub enum SpecDup {
        Build {
            #[arg(long)]
            alpha: bool,
        },
    }
}

mod dup_b {
    #[derive(winnow_args::Subcommand)]
    #[arg(spec = "SpecDupB")]
    pub enum SpecDup {
        Build {
            #[arg(long)]
            beta: bool,
        },
        #[arg(spec = "SpecDupTest")]
        Test {
            #[arg(long)]
            gamma: bool,
        },
    }
}

#[test]
fn variants_with_fields_of_enums_of_one_name_are_told_apart() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let flags = |root: &str| -> Vec<String> {
        let command = catalog
            .stitch(root)
            .unwrap_or_else(|error| panic!("{error}"));
        let subs = command.subcommands.iter();
        subs.map(|sub| sub.command.items[0].long.clone().unwrap())
            .collect()
    };
    assert_eq!(flags("SpecDupA"), ["alpha"]);
    assert_eq!(flags("SpecDupB"), ["beta", "gamma"]);
}

#[test]
fn emitted_fragments_stitch() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecCli")
        .unwrap_or_else(|error| panic!("{error}"));
    let labels: Vec<_> = command
        .items
        .iter()
        .map(|item| item.value_name.as_deref().or(item.long.as_deref()).unwrap())
        .collect();
    // The group's members go after the own and flattened items, as in `--help`.
    assert_eq!(labels, ["NAMES", "verbose", "quiet", "fast", "WHEN"]);
    assert_eq!(command.items[4].short, Some('s'));
    assert_eq!(command.items[4].choices, ["auto", "always"]);
    assert!(command.items[1].global);
    assert!(command.long_only);
    assert!(command.subcommand_required);
    assert_eq!(command.subcommands[0].name, "run");
    assert_eq!(
        command.subcommands[0].command.items[0].choices,
        ["auto", "always"]
    );
    assert!(command.subcommands[0].command.items[1].choices.is_empty());
    assert_eq!(
        command.subcommands[0].command.items[2].choices,
        <winnow_args::complete::Shell as winnow_args::FromArg>::CHOICES
    );
    let place = catalog.stitch("SpecPlace").unwrap();
    assert_eq!(place.items[0].choices, ["home", "away"]);
    let local = catalog.stitch("SpecLocal").unwrap();
    assert_eq!(local.items[0].choices, ["home", "away"]);
    assert_eq!(command.subcommands[1].name, "true");
    assert_eq!(command.name, "spec-tool");
    assert_eq!(command.author.as_deref(), Some("Ann:Bo"));
    #[cfg(feature = "help-text")]
    {
        assert_eq!(command.items[0].help, "say \"hi\"");
        assert_eq!(command.about, "Root.");
    }
}

/// A `multicall` program whose commands take an external one too.
#[derive(Args)]
#[arg(name = "spec-box", multicall)]
struct SpecBox {
    #[arg(subcommand)]
    applet: SpecApplet,
}

#[derive(Subcommand)]
enum SpecApplet {
    /// List.
    Ls,
    #[arg(external)]
    Other(Vec<String>),
}

/// An enum that is the whole line, `multicall` itself.
#[derive(Subcommand)]
#[arg(multicall)]
enum SpecTools {
    /// List.
    Ls,
}

#[test]
fn external_and_multicall_are_in_the_fragments() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecBox")
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(command.multicall && command.external_subcommands);
    // The external variant is no command of its own.
    let names: Vec<_> = command
        .subcommands
        .iter()
        .map(|s| s.name.as_str())
        .collect();
    assert_eq!(names, ["ls"]);
    assert_eq!(command.notes().len(), 2);
    let pages = winnow_args_spec::pages(&command, "spec-box").unwrap();
    let paths: Vec<_> = pages.iter().map(|page| page.usage()).collect();
    assert_eq!(
        paths,
        [
            "spec-box [OPTIONS] <COMMAND>",
            "ls [OPTIONS]\nspec-box ls [OPTIONS]",
        ]
    );
    let tools = catalog
        .stitch("SpecTools")
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(tools.multicall && !tools.external_subcommands);
}

#[derive(ValueEnum)]
enum SpecSpeed {
    /// As fast as it goes.
    Fast,
    Slow,
}

#[derive(Args)]
#[arg(brief_help)]
struct SpecChoices {
    #[arg(long)]
    speed: Option<SpecSpeed>,
    #[arg(long, choices("name" = "The file's name", "size"))]
    sort: Option<String>,
    #[arg(long, choices("a", "b"), hide_choices)]
    log: Option<String>,
    // Stated, with a word of its own for one.
    #[arg(long, choices("fast", "slow" = "mine"))]
    stated: Option<SpecSpeed>,
    #[arg(long, choices("x", "y"), choices_strict = false)]
    open: Option<String>,
}

#[test]
fn what_each_choice_means_is_in_the_fragments() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecChoices")
        .unwrap_or_else(|error| panic!("{error}"));
    assert!(command.brief_help);
    let item = |long: &str| {
        let items = command.items.iter();
        items
            .into_iter()
            .find(|i| i.long.as_deref() == Some(long))
            .unwrap()
    };
    let listed = |long| item(long).listed_choices();
    assert_eq!(
        listed("speed"),
        Some(vec![("fast", "As fast as it goes."), ("slow", "")])
    );
    assert_eq!(
        listed("sort"),
        Some(vec![("name", "The file's name"), ("size", "")])
    );
    assert!(item("log").hide_choices && !item("log").description().contains("possible"));
    assert!(item("open").choices_open && !item("sort").choices_open);
    assert!(
        item("open")
            .description()
            .contains("[suggested values: x, y]")
    );
    assert_eq!(
        listed("stated"),
        Some(vec![("fast", "As fast as it goes."), ("slow", "mine")])
    );
    let _ = |c: SpecChoices| {
        (
            c.speed
                .map(|s| matches!(s, SpecSpeed::Fast | SpecSpeed::Slow)),
            c.sort,
            c.log,
        )
    };
}

#[derive(Subcommand)]
enum SpecOldCommand {
    Build,
    #[arg(deprecated = "use build", deprecated_remove_at = "3.0")]
    Make,
}

#[derive(Args)]
struct SpecDeprecated {
    #[arg(long, deprecated = "use --new", deprecated_warn_at = "1.0")]
    old: bool,
    #[arg(
        long,
        env = "JOBS",
        env_fallback = "MAKE_JOBS",
        deprecated_env = "OLD_JOBS"
    )]
    jobs: Option<u32>,
    #[arg(subcommand)]
    command: SpecOldCommand,
}

#[test]
fn deprecations_and_fallbacks_are_in_the_fragments() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecDeprecated")
        .unwrap_or_else(|error| panic!("{error}"));
    let item = |long: &str| {
        let items = command.items.iter();
        items
            .into_iter()
            .find(|i| i.long.as_deref() == Some(long))
            .unwrap()
    };
    let old = item("old").deprecated.clone().unwrap();
    assert_eq!(
        (old.message.as_str(), old.warn_at.as_deref()),
        ("use --new", Some("1.0"))
    );
    assert!(
        item("old").description().ends_with("Deprecated: use --new"),
        "{}",
        item("old").description()
    );
    let jobs = item("jobs").description();
    assert!(
        jobs.contains("[env: JOBS, MAKE_JOBS] [deprecated env: OLD_JOBS]"),
        "{jobs}"
    );
    let make = &command.subcommands[1];
    assert_eq!(command.sub_about(make), "(deprecated)");
    assert_eq!(
        make.deprecated.as_ref().unwrap().note(),
        "Deprecated: use build. Removed at 3.0."
    );
    // Its own page says so too.
    let pages = winnow_args_spec::pages(&command, "tool").unwrap();
    let make_page = pages
        .iter()
        .find(|page| page.path.last().map(String::as_str) == Some("make"));
    assert_eq!(
        make_page.and_then(|page| page.deprecated),
        make.deprecated.as_ref()
    );
    let _ = |c: SpecDeprecated| {
        (
            c.old,
            c.jobs,
            matches!(c.command, SpecOldCommand::Build | SpecOldCommand::Make),
        )
    };
}

#[doc = env!("CARGO_PKG_NAME")]
#[derive(Args)]
#[arg(name = "spec-env", version = env!("CARGO_PKG_VERSION"))]
struct SpecEnv {
    #[arg(long, help_heading = env!("CARGO_PKG_NAME", "Cargo sets it"))]
    root: Option<String>,
}

#[test]
fn text_from_the_environment_is_the_same_in_help_and_the_fragments() {
    let help = SpecEnv::HELP;
    assert_eq!(help.version, Some(env!("CARGO_PKG_VERSION")));
    assert_eq!(help.items[0].heading, Some("winnow-args"));
    #[cfg(feature = "help-text")]
    assert_eq!(help.about, "winnow-args");
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecEnv")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        command.package_version.as_deref(),
        Some(env!("CARGO_PKG_VERSION"))
    );
    assert_eq!(command.items[0].heading.as_deref(), Some("winnow-args"));
    #[cfg(feature = "help-text")]
    assert_eq!(command.about, "winnow-args");
}

const VERSION: &str = "1.2.3-g0ff1ce";
const fn long_version() -> &'static str {
    "1.2.3-g0ff1ce, built for the tests"
}

#[derive(Args)]
#[arg(name = "spec-const", version = VERSION, long_version = long_version())]
struct SpecConstVersion {}

#[test]
fn a_constant_version_is_help_s_and_the_pages_keep_the_flag() {
    let help = SpecConstVersion::HELP;
    assert_eq!(help.version, Some(VERSION));
    assert_eq!(help.long_version, Some(long_version()));
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecConstVersion")
        .unwrap_or_else(|error| panic!("{error}"));
    // `-V` is listed; the version itself is not known to the pages.
    assert_eq!(command.package_version.as_deref(), Some(""));
}

const SAID: &str = "Said by a constant.";
const fn note() -> &'static str {
    "the terminal's width"
}
fn width() -> u16 {
    80
}

/// The doc comment, which the pages keep.
#[derive(Args)]
#[arg(name = "spec-said", about = SAID, after_help = SAID, usage = SAID)]
struct SpecSaid {
    /// The doc comment, which the pages keep.
    #[arg(long, long_help = SAID, warning = SAID, deprecated = SAID)]
    old: bool,
    #[arg(long, help = env!("CARGO_PKG_NAME"))]
    from_env: Option<String>,
    #[arg(long, default_fn = width, default_note = note())]
    width: u16,
    #[arg(subcommand)]
    command: Option<SpecSaidCommand>,
}

#[derive(Subcommand)]
enum SpecSaidCommand {
    /// The doc comment, which the pages keep.
    #[arg(help = SAID)]
    Run,
}

#[derive(ValueEnum)]
enum SpecSaidChoice {
    /// The doc comment, which the pages keep.
    #[arg(help = SAID)]
    Fast,
}

#[derive(Args)]
struct SpecSaidChoices {
    #[arg(long)]
    pace: Option<SpecSaidChoice>,
}

#[test]
fn a_constant_is_help_s_and_the_pages_say_what_they_would_without_it() {
    #[cfg(feature = "help-text")]
    use winnow_args::FromArg;
    let help = SpecSaid::HELP;
    #[cfg(feature = "help-text")]
    let kept = "The doc comment, which the pages keep.";
    assert_eq!(help.usage, SAID);
    assert_eq!(help.items[0].deprecated.map(|d| d.message), Some(SAID));
    assert_eq!(help.items[2].default, Some(note()));
    #[cfg(feature = "help-text")]
    {
        assert_eq!((help.about, help.after_help), (SAID, SAID));
        assert_eq!((help.items[0].help, help.items[0].long_help), (kept, SAID));
        assert_eq!(help.items[0].admonitions[0].text, SAID);
        assert_eq!(help.items[1].help, "winnow-args");
        assert_eq!(help.subcommands[0].about, SAID);
        assert_eq!(help.subcommands[0].command.long_about, SAID);
        assert_eq!(SpecSaidChoice::choice_help(0, ""), SAID);
    }
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecSaid")
        .unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(
        (command.after_help.as_str(), command.usage.as_str()),
        ("", "")
    );
    let old = &command.items[0];
    assert_eq!(
        old.deprecated.as_ref().map(|d| d.message.as_str()),
        Some("")
    );
    assert_eq!(command.items[2].default, None);
    #[cfg(feature = "help-text")]
    {
        assert_eq!(command.about, kept);
        assert_eq!(old.long_help, kept);
        assert!(old.admonitions.is_empty());
        assert_eq!(command.items[1].help, "winnow-args");
        assert_eq!(command.subcommands[0].about, kept);
    }
    let choices = catalog
        .stitch("SpecSaidChoices")
        .unwrap_or_else(|error| panic!("{error}"));
    #[cfg(feature = "help-text")]
    assert_eq!(choices.items[0].choice_help, [kept]);
    let _ = choices;
}

/// Example lines that help paints and the pages read: both must say the same
/// of each word.
#[derive(Args)]
#[arg(
    name = "spec-paint",
    example = "spec-paint -vj 2 --cd=src run <FILE>... -- 'a b' | wc # count",
    example = "spec-paint run -x -9",
    example = "spec-paint -j 1 | spec-paint run x"
)]
struct SpecPaint {
    #[arg(short, long, count, global)]
    verbose: u8,
    #[arg(short, long)]
    jobs: Option<u32>,
    #[arg(long)]
    cd: Option<String>,
    #[arg(subcommand)]
    command: Option<SpecPaintCommand>,
}

#[derive(Subcommand)]
enum SpecPaintCommand {
    /// Run.
    #[arg(example = "spec-paint run -x --verbose <ARG> | spec-paint run -x")]
    Run {
        #[arg(short = 'x')]
        x: bool,
    },
}

/// An example line's words, each as `(kind, word)`, without the spaces.
type Kinds = Vec<(&'static str, String)>;

/// Help painted with one ink a role, which [`example_kinds`] reads back.
#[cfg(feature = "help-text")]
fn role_style() -> winnow_args::help::Style {
    use winnow_args::color::{Color, Depth, Paint, Palette};
    let ink = |n| Paint::fg(Color::Ansi256(n));
    let palette = Palette {
        flag: ink(1),
        command: ink(2),
        placeholder: ink(3),
        dim: ink(4),
        code: ink(5),
        program: ink(5),
        ..Palette::PLAIN
    };
    winnow_args::help::Style::at(palette, Depth::Ansi256)
}

/// What help, painted in [`role_style`], and the pages make of each of
/// `page`'s examples.
#[cfg(feature = "help-text")]
fn example_kinds(page: &winnow_args_spec::Page<'_>, help: &str) -> Vec<(Kinds, Kinds)> {
    use winnow_args_spec::words::{Word, example_words};
    let kind = |sgr: &str| match sgr {
        "38;5;1" => "flag",
        "38;5;2" => "command",
        "38;5;3" => "placeholder",
        "38;5;4" => "dim",
        "38;5;5" => "plain",
        other => panic!("ink {other:?}"),
    };
    let painted = help
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix("\u{1b}[38;5;4m$\u{1b}[0m "))
        .map(|line| {
            let mut out = Vec::new();
            for piece in line.split("\u{1b}[").skip(1) {
                let (sgr, text) = piece.split_once('m').unwrap();
                if sgr != "0" {
                    out.push((kind(sgr), text.to_owned()));
                }
            }
            out
        });
    let read = page.command.examples.iter().map(|example| {
        example_words(&example.code, page)
            .into_iter()
            .filter(|(_, text)| !text.trim().is_empty())
            .map(|(word, text)| {
                let kind = match word {
                    Word::Flag => "flag",
                    Word::Command => "command",
                    Word::Placeholder => "placeholder",
                    Word::Operator | Word::Comment => "dim",
                    _ => "plain",
                };
                (kind, text.to_owned())
            })
            .collect()
    });
    painted.zip(read).collect()
}

#[cfg(feature = "help-text")]
#[test]
fn help_and_the_pages_read_example_lines_alike() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecPaint")
        .unwrap_or_else(|error| panic!("{error}"));
    let style = role_style();
    let pages = winnow_args_spec::pages(&command, "spec-paint").unwrap();
    assert_eq!(pages.len(), 2);
    for page in &pages {
        let mut line: Vec<&str> = page.path[1..].iter().map(String::as_str).collect();
        line.push("--help");
        let error = SpecPaint::parse_from(line).err().unwrap();
        let help = winnow_args::with_env(&[], || {
            error.render_help_styled("spec-paint", style).unwrap()
        });
        let lines = example_kinds(page, &help);
        assert_eq!(lines.len(), page.command.examples.len(), "{help:?}");
        for (painted, read) in lines {
            assert_eq!(painted, read, "on {:?}", page.path);
        }
    }
}

#[derive(Args)]
#[arg(multicall, name = "spec-paint-box")]
struct SpecPaintBox {
    #[arg(subcommand)]
    applet: SpecPaintApplet,
}

#[derive(Subcommand)]
enum SpecPaintApplet {
    /// List.
    #[arg(example = "spec-paint-box ls -l", example = "ls -l")]
    Ls {
        #[arg(short)]
        l: bool,
    },
}

#[cfg(feature = "help-text")]
#[test]
fn a_multicall_page_reads_example_lines_as_help_does() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecPaintBox")
        .unwrap_or_else(|error| panic!("{error}"));
    let style = role_style();
    let pages = winnow_args_spec::pages(&command, "spec-paint-box").unwrap();
    let ls = pages.iter().find(|page| page.path == ["ls"]).unwrap();
    for argv in [&["ls", "--help"][..], &["spec-paint-box", "ls", "--help"]] {
        let error = SpecPaintBox::parse_from_argv(argv.iter().copied())
            .err()
            .unwrap();
        let help = winnow_args::with_env(&[], || error.render_help_styled(argv[0], style).unwrap());
        for (painted, read) in example_kinds(ls, &help) {
            assert_eq!(painted, read, "run as {argv:?}");
        }
    }
}

#[derive(Args)]
#[arg(env("WA_PAGER", help = "What shows long output."))]
struct SpecEnvPaging {
    #[arg(long)]
    no_pager: bool,
}

#[derive(Args)]
#[arg(env("WA_EDITOR", help = "What edits a file."))]
struct SpecEnvViewer {
    #[arg(flatten)]
    paging: SpecEnvPaging,
}

#[test]
fn a_flattened_struct_s_variables_are_in_the_fragments() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecEnvViewer")
        .unwrap_or_else(|error| panic!("{error}"));
    let names: Vec<_> = command.env_vars.iter().map(|e| e.name.as_str()).collect();
    assert_eq!(names, ["WA_EDITOR", "WA_PAGER"]);
}

#[derive(Args)]
struct SpecNoFlag {
    /// Talk more.
    #[arg(short, long)]
    verbose: bool,
    /// Where state lives.
    #[arg(env = "WA_STATE", env_fallback = "XDG_STATE_HOME", no_flag)]
    state: Option<String>,
}

#[test]
fn a_no_flag_field_is_listed_under_its_variable() {
    let Some(dir) = option_env!("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
        return;
    };
    let catalog = Catalog::load(Path::new(dir)).unwrap_or_else(|error| panic!("{error}"));
    let command = catalog
        .stitch("SpecNoFlag")
        .unwrap_or_else(|error| panic!("{error}"));
    let state = command.items.iter().find(|i| i.no_flag).expect("the field");
    assert_eq!(state.env.as_deref(), Some("WA_STATE"));
    let options: Vec<_> = command
        .grouped()
        .options
        .iter()
        .map(|i| i.long.clone())
        .collect();
    assert_eq!(options, [Some("verbose".to_owned())]);
    let fields: Vec<_> = command.env_fields().map(|i| i.env.as_deref()).collect();
    assert_eq!(fields, [Some("WA_STATE")]);
    assert_eq!(
        state.description(),
        "Where state lives. [also: XDG_STATE_HOME]"
    );
}
