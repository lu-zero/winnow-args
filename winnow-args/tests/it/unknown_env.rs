//! `unknown_env`: a variable under the program's prefix that nothing in the
//! command tree reads is ignored, warned about or refused, as its check says.

use std::collections::BTreeMap;
use std::ffi::{OsStr, OsString};

use winnow_args::env::Verdict;
use winnow_args::{Args, Argv, Error, ErrorKind, Globals, help, with_env};

fn judge(name: &str, value: &OsStr) -> Verdict {
    match name {
        "MOQ_VAAPI_DEVICE" => Verdict::Ignore,
        "MOQ_OLD_PORT" => Verdict::warn(format!(
            "MOQ_OLD_PORT={} is ignored: use MOQ_PORT",
            value.display()
        )),
        "MOQ_SECRET" => Verdict::error("keep MOQ_SECRET out of the environment"),
        name if name.starts_with("MOQ_X_") => Verdict::Warn(None),
        _ => Verdict::Error(None),
    }
}

/// Shared flags.
#[derive(Args, Debug)]
struct Net {
    /// Where to listen.
    #[arg(long, env = "MOQ_PORT")]
    port: Option<u16>,
}

#[derive(Args, Debug)]
struct Serve {
    /// The certificate.
    #[arg(long, env = "MOQ_TLS_CERT", deprecated_env("MOQ_CERT"))]
    cert: Option<String>,
}

#[derive(Args, Debug)]
struct Publish {
    /// The track.
    #[arg(long)]
    track: Option<String>,
}

#[derive(winnow_args::Subcommand, Debug)]
enum Command {
    Serve(Serve),
    Publish(Publish),
}

#[derive(Args, Debug)]
#[arg(
    name = "moq",
    env("MOQ_LOG", help = "How much to log."),
    unknown_env(prefix = "MOQ_", check = judge)
)]
struct Moq {
    /// Talk more.
    #[arg(short, long, env = "MOQ_VERBOSE", env_fallback("MOQ_V"), hide_env)]
    verbose: bool,
    #[arg(flatten)]
    net: Net,
    #[arg(subcommand)]
    command: Option<Command>,
}

fn parse(line: &[&str], env: &[(&str, &str)]) -> Result<Moq, Error> {
    with_env(env, || Moq::parse_from(line.iter().copied()))
}

#[test]
fn every_variable_the_tree_reads_is_known() {
    // Own (hidden), fallback, flattened, a subcommand's that did not run,
    // its deprecated name, a documented one, one the check ignores, and one
    // outside the prefix.
    let env = [
        ("MOQ_VERBOSE", "1"),
        ("MOQ_V", "1"),
        ("MOQ_PORT", "443"),
        ("MOQ_TLS_CERT", "c"),
        ("MOQ_CERT", "c"),
        ("MOQ_LOG", "debug"),
        ("MOQ_VAAPI_DEVICE", "/dev/dri"),
        ("MOQUETTE", "x"),
    ];
    let moq = parse(&["publish"], &env).unwrap();
    assert!(moq.verbose);
    assert_eq!(moq.net.port, Some(443));
    assert!(Moq::warnings().is_empty());
}

#[test]
fn a_warning_lets_the_parse_go_on() {
    let env = [("MOQ_OLD_PORT", "80"), ("MOQ_X_TRACE", "1")];
    parse(&[], &env).unwrap();
    let warnings: Vec<String> = Moq::warnings().iter().map(|w| w.render()).collect();
    assert_eq!(
        warnings,
        [
            "warning: MOQ_OLD_PORT=80 is ignored: use MOQ_PORT\n",
            "warning: nothing reads the variable MOQ_X_TRACE\n",
        ]
    );
}

#[test]
fn the_program_words_its_own_refusal() {
    let error = parse(&[], &[("MOQ_SECRET", "x")]).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnknownEnv);
    assert_eq!(error.to_string(), "keep MOQ_SECRET out of the environment");
    let error = parse(&[], &[("MOQ_SECRET", "x"), ("MOQ_PROT", "1")]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown environment variable under `MOQ_`: `MOQ_PROT`\nkeep MOQ_SECRET out of the environment"
    );
}

/// A closure, ignoring everything: the prefix alone refuses nothing then.
#[derive(Args, Debug)]
#[arg(unknown_env(prefix = "MOQ_", check = |_, _| Verdict::Ignore))]
struct Lenient {
    #[arg(long, env = "MOQ_PORT")]
    port: Option<u16>,
}

#[test]
fn a_closure_is_a_check() {
    with_env(&[("MOQ_PROT", "1")], || Lenient::parse_from([""; 0])).unwrap();
}

#[test]
fn unknown_variables_are_refused_together() {
    let env = [("MOQ_TSL", "1"), ("MOQ_PORT", "1"), ("MOQ_PROT", "2")];
    let error = parse(&[], &env).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnknownEnv);
    assert_eq!(
        error.to_string(),
        "unknown environment variables under `MOQ_`: `MOQ_PROT`, `MOQ_TSL`"
    );
    let error = parse(&[], &[("MOQ_X", "")]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown environment variable under `MOQ_`: `MOQ_X`"
    );
    let words = [winnow_args::BStr::new("-v")];
    let report = error.render_with_line("moq", &words, help::Style::PLAIN);
    assert!(!report.contains('^'), "{report}");
}

#[test]
fn the_command_line_is_answered_first() {
    let env = [("MOQ_PROT", "1")];
    assert_eq!(
        parse(&["--help"], &env).unwrap_err().kind(),
        ErrorKind::HelpRequested
    );
    assert_eq!(
        parse(&["--bogus"], &env).unwrap_err().kind(),
        ErrorKind::UnknownFlag
    );
}

/// A field holds what passes; without a check that is every one.
#[derive(Args, Debug)]
#[arg(unknown_env(prefix = "MOQ_"))]
struct Kept {
    #[arg(long, env = "MOQ_PORT")]
    port: Option<u16>,
    #[arg(unknown_env)]
    stray: Vec<(String, OsString)>,
}

#[derive(Args, Debug)]
#[arg(unknown_env(prefix = "MOQ_", check = judge))]
struct Judged {
    #[arg(unknown_env)]
    stray: BTreeMap<String, OsString>,
}

#[test]
fn a_field_holds_what_passes() {
    let env = [("MOQ_PROT", "1"), ("MOQ_PORT", "2"), ("MOQ_TSL", "3")];
    let kept = with_env(&env, || Kept::parse_from([""; 0])).unwrap();
    assert_eq!(kept.port, Some(2));
    assert_eq!(
        kept.stray,
        [
            ("MOQ_PROT".into(), "1".into()),
            ("MOQ_TSL".into(), "3".into())
        ]
    );
    let env = [("MOQ_OLD_PORT", "80"), ("MOQ_VAAPI_DEVICE", "/dev/dri")];
    let judged = with_env(&env, || Judged::parse_from([""; 0])).unwrap();
    assert_eq!(
        judged.stray.keys().collect::<Vec<_>>(),
        ["MOQ_OLD_PORT", "MOQ_VAAPI_DEVICE"]
    );
    assert_eq!(Judged::warnings().len(), 1);
    let error = with_env(&[("MOQ_PROT", "1")], || Judged::parse_from([""; 0])).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnknownEnv);
}

/// No `unknown_env`: nothing is checked.
#[derive(Args, Debug)]
struct Open {
    #[arg(long, env = "MOQ_PORT")]
    port: Option<u16>,
}

#[test]
fn without_a_prefix_nothing_is_refused() {
    with_env(&[("MOQ_PROT", "1")], || Open::parse_from([""; 0])).unwrap();
}

/// Written by hand, as with the combinators.
struct ByHand;

impl Args for ByHand {
    fn parse_argv_with(_: &mut Argv<'_>, _: &mut dyn Globals) -> Result<Self, Error> {
        Ok(ByHand)
    }

    // One that writes its own `parse_words` judges the variables itself.
    fn parse_words(words: &[&winnow_args::BStr]) -> Result<Self, Error> {
        let parsed = Self::parse_argv(&mut Argv::new(words))
            .map_err(|error| error.suggested(Self::help_data()));
        Self::judge_unknown_env(parsed)
    }

    const HELP: &'static help::Command = &help::Command {
        items: &[help::Item {
            long: Some("port"),
            env_names: &["TOOL_PORT"],
            ..help::Item::EMPTY
        }],
        unknown_env: &[help::UnknownEnv {
            prefix: "TOOL_",
            check: None,
        }],
        ..help::Command::EMPTY
    };
}

/// Written by hand, with the default `parse_words`.
struct ByHandDefault;

impl Args for ByHandDefault {
    fn parse_argv_with(_: &mut Argv<'_>, _: &mut dyn Globals) -> Result<Self, Error> {
        Ok(ByHandDefault)
    }

    const HELP: &'static help::Command = ByHand::HELP;
}

#[test]
fn a_command_written_by_hand_is_checked_too() {
    with_env(&[("TOOL_PORT", "1")], || ByHand::parse_from([""; 0])).unwrap();
    let error = with_env(&[("TOOL_PROT", "1")], || ByHand::parse_from([""; 0])).err();
    assert_eq!(error.map(|e| e.kind()), Some(ErrorKind::UnknownEnv));
    let error = with_env(&[("TOOL_PROT", "1")], || ByHandDefault::parse_from([""; 0])).err();
    assert_eq!(error.map(|e| e.kind()), Some(ErrorKind::UnknownEnv));
}

/// A library's flags, with their own prefix and check.
#[derive(Args, Debug)]
#[arg(unknown_env(prefix = "DB_", check = judge_db))]
struct Db {
    #[arg(long, env = "DB_URL")]
    url: Option<String>,
}

fn judge_db(name: &str, _: &OsStr) -> Verdict {
    match name {
        "DB_POOL" => Verdict::warn("DB_POOL is set by the pool, not here"),
        _ => Verdict::Error(None),
    }
}

/// A program that flattens it, with no policy of its own.
#[derive(Args, Debug)]
struct App {
    #[arg(long, env = "APP_HOME")]
    home: Option<String>,
    #[arg(flatten)]
    db: Db,
}

/// A program that flattens it under a prefix that holds the library's.
#[derive(Args, Debug)]
#[arg(unknown_env(prefix = "D"))]
struct Wide {
    #[arg(flatten)]
    db: Db,
}

/// A field, filled from the flattened struct's policy alone.
#[derive(Args, Debug)]
struct AppKept {
    #[arg(flatten)]
    db: Db,
    #[arg(unknown_env)]
    stray: Vec<(String, OsString)>,
}

#[test]
fn a_flattened_policy_runs() {
    let env = [("DB_URL", "x"), ("DB_UTL", "y"), ("APP_HOMR", "z")];
    let error = with_env(&env, || App::parse_from([""; 0])).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown environment variable under `DB_`: `DB_UTL`"
    );
    let app = with_env(&[("DB_URL", "x"), ("DB_POOL", "4")], || {
        App::parse_from([""; 0])
    })
    .unwrap();
    assert_eq!(app.db.url.as_deref(), Some("x"));
    let warnings: Vec<String> = App::warnings().iter().map(|w| w.render()).collect();
    assert_eq!(
        warnings,
        ["warning: DB_POOL is set by the pool, not here\n"]
    );
}

#[test]
fn the_longest_prefix_judges() {
    // `DB_POOL` is the library's to judge, and warned about; `DB_UTL` is
    // refused by it, `DEBUG` by the program's.
    let env = [("DB_POOL", "4"), ("DB_UTL", "y"), ("DEBUG", "1")];
    let error = with_env(&env, || Wide::parse_from([""; 0])).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown environment variable under `DB_`: `DB_UTL`\n\
         unknown environment variable under `D`: `DEBUG`"
    );
    assert_eq!(Wide::warnings().len(), 1);
}

#[test]
fn a_name_containing_a_comma_is_not_split() {
    // The report reads the refused names from their list, not by splitting
    // the joined display: a name containing ", " stays one name, under the
    // longest prefix it starts with.
    let error = parse(&[], &[("MOQ_A, B", "1")]).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown environment variable under `MOQ_`: `MOQ_A, B`"
    );
    let env = [("DB_A, B", "1"), ("DEBUG", "1")];
    let error = with_env(&env, || Wide::parse_from([""; 0])).unwrap_err();
    assert_eq!(
        error.to_string(),
        "unknown environment variable under `DB_`: `DB_A, B`\n\
         unknown environment variable under `D`: `DEBUG`"
    );
}

#[test]
fn a_field_holds_what_a_flattened_policy_passes() {
    let env = [("DB_POOL", "4"), ("DB_URL", "x")];
    let kept = with_env(&env, || AppKept::parse_from([""; 0])).unwrap();
    assert_eq!(kept.stray, [("DB_POOL".into(), "4".into())]);
    let error = with_env(&[("DB_UTL", "y")], || AppKept::parse_from([""; 0])).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::UnknownEnv);
}
