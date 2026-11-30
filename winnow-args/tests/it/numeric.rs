//! `numeric`: a `+N` or `-N` word is a value, and the sign is kept.

use winnow::combinator::alt;
use winnow::prelude::*;
use winnow_args::combinator::{Named, args, long, short};
use winnow_args::token::signed_number;
use winnow_args::value::Signed;
use winnow_args::{Args, Argv, Error, ErrorKind, Subcommand};

#[derive(Args, Debug, PartialEq, Default)]
struct Cli {
    #[arg(long, numeric)]
    offset: Option<f64>,
    #[arg(short, long)]
    verbose: bool,
    #[arg(short = '0', long = "print0")]
    print0: bool,
    #[arg(positional, numeric)]
    index: Option<Signed<usize>>,
    #[arg(positional)]
    path: Option<String>,
    #[arg(positional, double_dash = "required")]
    literal: Option<String>,
}

#[derive(Args, Debug, PartialEq, Default)]
#[arg(plus_options)]
struct Plus {
    #[arg(positional, numeric)]
    index: Option<Signed<usize>>,
}

const OFFSET: Named = long("offset").allow_signed_numbers();
const VERBOSE: Named = short('v').long("verbose");
const PRINT0: Named = short('0').long("print0");

fn combinator(input: &mut Argv<'_>) -> Result<Cli, Error> {
    let mut cli = Cli::default();
    args(alt((
        OFFSET.argument_as().map(|o| cli.offset = Some(o)),
        VERBOSE.switch().map(|()| cli.verbose = true),
        PRINT0.switch().map(|()| cli.print0 = true),
        signed_number
            .try_map(|w| w.convert("INDEX"))
            .map(|i| cli.index = Some(i)),
    )))
    .parse_next(input)?;
    Ok(cli)
}

fn parse(line: &[&str]) -> Result<Cli, Error> {
    Cli::parse_from(line)
}

#[derive(Args, Debug, PartialEq, Default)]
struct Range {
    #[arg(long, numeric, values = 1..)]
    vals: Vec<String>,
}

#[derive(Args, Debug, PartialEq)]
#[arg(default_subcommand = "run")]
struct Route {
    #[arg(positional)]
    root: Option<String>,
    #[arg(subcommand)]
    command: Option<RouteCommand>,
}

#[derive(Subcommand, Debug, PartialEq)]
enum RouteCommand {
    Run(RunN),
}

#[derive(Args, Debug, PartialEq)]
struct RunN {
    #[arg(positional, numeric)]
    index: Option<Signed<usize>>,
}

#[test]
fn a_signed_number_is_a_value_and_keeps_its_sign() {
    assert_eq!(parse(&["+1"]).unwrap().index, Some(Signed::Plus(1)));
    assert_eq!(parse(&["-1"]).unwrap().index, Some(Signed::Minus(1)));
    assert_eq!(parse(&["+0"]).unwrap().index, Some(Signed::Plus(0)));
    let minus_zero = parse(&["-0"]).unwrap();
    assert_eq!(minus_zero.index, None);
    assert!(minus_zero.print0);
}

#[test]
fn a_plain_word_declines_to_the_next_positional() {
    assert_eq!(parse(&["/usr"]).unwrap().path.as_deref(), Some("/usr"));
    assert_eq!(parse(&["123"]).unwrap().path.as_deref(), Some("123"));
    assert_eq!(
        parse(&["+1", "/usr"]).unwrap().path.as_deref(),
        Some("/usr")
    );
}

#[test]
fn a_malformed_plus_word_is_an_invalid_value() {
    for word in ["+foo", "+", "+1x"] {
        assert_eq!(
            parse(&[word]).unwrap_err().kind(),
            ErrorKind::InvalidValue,
            "{word}"
        );
    }
    for word in ["-inf", "-1x", "-1e", "-."] {
        assert_eq!(
            parse(&[word]).unwrap_err().kind(),
            ErrorKind::UnknownFlag,
            "{word}"
        );
    }
}

#[test]
fn a_number_after_the_separator_is_literal() {
    let cli = parse(&["--", "+1"]).unwrap();
    assert_eq!(cli.literal.as_deref(), Some("+1"));
    assert_eq!(cli.index, None);
}

#[test]
fn a_flag_takes_a_signed_detached_value() {
    assert_eq!(parse(&["--offset", "+2"]).unwrap().offset, Some(2.0));
    assert_eq!(parse(&["--offset", "-3"]).unwrap().offset, Some(-3.0));
    assert_eq!(parse(&["--offset=+4"]).unwrap().offset, Some(4.0));
    assert_eq!(
        parse(&["--offset", "--verbose"]).unwrap_err().kind(),
        ErrorKind::MissingValue
    );
}

#[test]
fn plus_options_do_not_take_a_signed_number_as_a_flag() {
    assert_eq!(
        Plus::parse_from(["+1"]).unwrap().index,
        Some(Signed::Plus(1))
    );
    assert_eq!(
        Plus::parse_from(["-2"]).unwrap().index,
        Some(Signed::Minus(2))
    );
}

#[test]
fn a_range_takes_signed_words_as_values() {
    assert_eq!(
        Range::parse_from(["--vals", "+1", "-2"]).unwrap().vals,
        ["+1", "-2"]
    );
}

#[test]
fn a_default_subcommand_takes_a_signed_first_word() {
    let route = Route::parse_from(["+1"]).unwrap();
    assert_eq!(
        route.command,
        Some(RouteCommand::Run(RunN {
            index: Some(Signed::Plus(1)),
        }))
    );
}

#[test]
fn the_combinators_agree_on_signed_values() {
    for line in [
        &["--offset", "+2"][..],
        &["+1"],
        &["--offset", "-3"],
        &["-0"],
    ] {
        let words = crate::words(line);
        let a = combinator.parse_next(&mut Argv::new(&words)).unwrap();
        let b = parse(line).unwrap();
        assert_eq!(a, b, "{line:?}");
    }
}
