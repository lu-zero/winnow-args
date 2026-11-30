//! Field attributes used where they mean nothing.
use winnow_args::{Args, ValueEnum};

#[derive(Args)]
struct Unknown {
    #[arg(long, hdie)]
    verbose: bool,
}

#[derive(Args)]
struct DelimiterOnOne {
    #[arg(long, delimiter = ',')]
    path: String,
}

#[derive(Args)]
struct DefaultOnASwitch {
    #[arg(long, default = "true")]
    verbose: bool,
}

#[derive(Args)]
struct MissingDefaultOnASwitch {
    #[arg(long, default_missing = "x")]
    verbose: bool,
}

#[derive(Args)]
struct StopFlagsOnAFlag {
    #[arg(long, stop_flags)]
    path: String,
}

#[derive(Args)]
struct NegateOnAValue {
    #[arg(long, negate)]
    path: String,
}

#[derive(Args)]
struct PlusWithoutPlusOptions {
    #[arg(short = 'x', plus = 'x')]
    trace: Option<bool>,
}

#[derive(Args)]
struct HintOnASwitch {
    #[arg(long, hint = "dir")]
    verbose: bool,
}

#[derive(Args)]
struct HintOfNoKind {
    #[arg(long, hint = "folder")]
    path: String,
}

#[derive(Args)]
struct Tuple(bool);

fn names(_typed: &str) -> Vec<winnow_args::complete::Candidate> {
    Vec::new()
}

#[derive(Args)]
struct HintBesideAFunction {
    #[arg(long, hint = "dir", complete = names)]
    path: String,
}

#[derive(Args)]
struct FunctionOnACount {
    #[arg(short, count, complete = names)]
    verbose: u8,
}

#[derive(Args)]
struct HiddenChoicesOfNone {
    #[arg(long, hide_choices)]
    verbose: bool,
}

const HELP: &str = "help";

#[derive(Args)]
struct ConstantHelpBesideLongHelp {
    #[arg(long, help = HELP, long_help = "more")]
    flag: bool,
}

#[derive(Args)]
struct DeprecatedEnvOfNone {
    #[arg(long, deprecated_env = "OLD")]
    jobs: Option<u32>,
}

#[derive(winnow_args::Subcommand)]
enum Command {
    Run,
}

#[derive(Args)]
struct DeprecatedSubcommandField {
    #[arg(subcommand, deprecated)]
    command: Option<Command>,
}

#[derive(winnow_args::ValueEnum)]
enum DeprecatedValue {
    Fast,
    #[arg(deprecated)]
    Slow,
}

#[derive(Args)]
struct MaybeValuePositional {
    #[arg(positional)]
    name: Option<Option<String>>,
}

#[derive(Args)]
struct MaybeValueDefaultMissing {
    #[arg(long, default_missing = "always")]
    color: Option<Option<String>>,
}

#[derive(Args)]
struct GroupedPositional {
    #[arg(positional)]
    words: Vec<Vec<String>>,
}

#[derive(Args)]
struct EachWithDelimiter {
    #[arg(long, delimiter = ',')]
    define: Vec<Option<String>>,
}

#[derive(Args)]
struct ParseWithOnASwitch {
    #[arg(long, parse_with = str::parse::<bool>)]
    verbose: bool,
}

#[derive(Args)]
#[arg(plus_options)]
struct TristateWithValues {
    #[arg(short = 'x', plus = 'x', values = 2)]
    trace: Vec<bool>,
}

#[derive(Args)]
struct KeywordsOnEach {
    #[arg(long, keywords)]
    define: Vec<Option<String>>,
}

#[derive(Args)]
#[arg(plus_options)]
struct EachWithPlus {
    #[arg(short = 'x', plus = 'x')]
    trace: Vec<Option<bool>>,
}

#[derive(Args)]
#[arg(plus_options)]
struct SignedWithoutPlus {
    #[arg(short = 'o')]
    options: Vec<(bool, String)>,
}

#[derive(Args)]
struct DetachedWithEquals {
    #[arg(short = 'o', require_equals, detached_only)]
    option: Option<String>,
}

#[derive(Args)]
struct HeadingFromNowhere {
    #[arg(long, help_heading = env!("WINNOW_ARGS_NO_SUCH_VARIABLE"))]
    option: Option<String>,
}

#[derive(Args)]
struct HeadingFromNowhereSaid {
    #[arg(long, help_heading = env!("WINNOW_ARGS_NO_SUCH_VARIABLE", "set it in build.rs"))]
    option: Option<String>,
}

const HEADING: &str = "Output";

#[derive(Args)]
struct HeadingFromAConstant {
    #[arg(long, help_heading = HEADING)]
    option: Option<String>,
}

/// Joined by rustc only.
#[derive(Args)]
struct HelpFromConcat {
    #[doc = concat!("A ", "flag.")]
    #[arg(long)]
    flag: bool,
}

fn main() {}

#[derive(Args)]
struct AliasWithoutShort {
    #[arg(long, short_alias = 'L')]
    list: bool,
}

#[derive(Args)]
struct OverrideSelfOnACount {
    #[arg(short, long, count, override_self = "first")]
    verbose: u8,
}

#[derive(Args)]
struct OverrideSelfUnknown {
    #[arg(long, override_self = "newest")]
    name: Option<String>,
}

#[derive(Args)]
struct OverrideSelfOnAList {
    #[arg(long, override_self = "error")]
    with: Vec<String>,
}

#[derive(Args)]
struct OverrideSelfOnAPositional {
    #[arg(positional, override_self = "error")]
    file: Option<String>,
}

#[derive(winnow_args::Subcommand)]
enum Sub {
    Run,
}

#[derive(Args)]
#[arg(subcommand_negates_reqs)]
struct NegatesWithARequiredValue {
    #[arg(long)]
    name: String,
    #[arg(subcommand)]
    sub: Option<Sub>,
}

#[derive(Args)]
#[arg(args_conflicts_with_subcommands)]
struct ConflictsWithNoSubcommand {
    #[arg(long)]
    name: Option<String>,
}

#[derive(Args)]
#[arg(subcommand_negates_reqs)]
struct NegatesWithARequiredEnv {
    #[arg(long, env = "NAME")]
    name: String,
    #[arg(subcommand)]
    sub: Option<Sub>,
}

#[derive(Args)]
struct EmptyShortAlias {
    #[arg(short = 'a', short_alias(), long)]
    quiet: bool,
}

#[derive(Args)]
#[arg(dont_delimit_trailing_values)]
struct NoDelimiterToKeepWhole {
    #[arg(positional)]
    ids: Vec<String>,
}

#[derive(Args)]
struct OpenWithoutChoices {
    #[arg(long, choices_strict = false)]
    name: Option<String>,
}

#[derive(ValueEnum, Clone)]
enum Speed {
    Fast,
    Slow,
}

#[derive(Args)]
struct OpenOnAnEnum {
    #[arg(long, choices("fast"), choices_strict = false)]
    speed: Option<Speed>,
}

#[derive(Args)]
struct NumericOnASwitch {
    #[arg(long, numeric)]
    verbose: bool,
}

#[derive(Args)]
struct NumericWithNegative {
    #[arg(positional, numeric, allow_negative_numbers)]
    index: Option<i32>,
}

#[derive(Args)]
struct NumericAfterSeparator {
    #[arg(positional, numeric, double_dash = "required")]
    literal: Option<i32>,
}
