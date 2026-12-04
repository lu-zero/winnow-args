//! `unknown_env`: a variable under the program's prefix that nothing in the
//! command tree reads is ignored, warned about or refused, as its check says.

use std::ffi::OsStr;

use winnow_args::env::Verdict;
use winnow_args::{Args, Argv, Error, ErrorKind, Globals, help, with_env};

fn judge(name: &OsStr, value: &OsStr) -> Verdict {
    match name.to_str() {
        Some("MOQ_VAAPI_DEVICE") => Verdict::Ignore,
        Some("MOQ_OLD_PORT") => {
            let message = format!("MOQ_OLD_PORT={} is ignored: use MOQ_PORT", value.display());
            Verdict::Warn(Some(message.into()))
        }
        Some("MOQ_SECRET") => Verdict::Error(Some("keep MOQ_SECRET out of the environment".into())),
        Some(name) if name.starts_with("MOQ_X_") => Verdict::Warn(None),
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

    // The default method does not read the field: a match on the help
    // constant copied the parsed value for every command.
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
        unknown_env: Some(&help::UnknownEnv {
            prefix: "TOOL_",
            check: None,
        }),
        ..help::Command::EMPTY
    };
}

#[test]
fn a_command_written_by_hand_is_checked_too() {
    with_env(&[("TOOL_PORT", "1")], || ByHand::parse_from([""; 0])).unwrap();
    let error = with_env(&[("TOOL_PROT", "1")], || ByHand::parse_from([""; 0])).err();
    assert_eq!(error.map(|e| e.kind()), Some(ErrorKind::UnknownEnv));
}
