//! The behaviour tests: one module per feature, in one binary.
#![cfg(all(feature = "derive", feature = "std"))]

use winnow_args::BStr;

mod alias;
mod cfg;
#[cfg(feature = "help-text")]
mod choice_help;
mod choices;
mod choices_open;
mod compile_fail;
mod complete;
mod constraints;
mod count;
mod default_rules;
mod default_subcommand;
mod delimiter;
mod deprecation;
mod diagnostic;
mod double_dash;
#[cfg(feature = "help-text")]
mod env_doc;
mod env_read;
mod external;
mod fallbacks;
mod flags;
mod flatten;
mod globals;
mod group_enum;
#[cfg(feature = "help-text")]
mod help;
#[cfg(feature = "help-text")]
mod help_pages;
#[cfg(feature = "help-text")]
mod help_text;
mod hyphen;
mod ignored;
mod interactions;
mod keep_equals;
mod keywords;
mod ld_values;
mod lists;
mod long_only;
mod maybe_value;
mod multicall;
mod negate;
mod negative;
#[cfg(not(feature = "help-text"))]
mod no_help_text;
mod numeric;
mod occurrence;
mod optional_value;
mod override_self;
mod parse_with;
mod plus_options;
mod positionals;
mod preserve;
mod repeat;
mod require_equals;
mod response;
mod run;
mod sequence;
mod subcommand;
mod subcommand_rules;
mod suggest;
mod unknown_env;
mod unknown_flags;
mod validate;
mod value_ranges;

/// A line's words, as a parser takes them.
fn words<'a>(line: &'a [&'a str]) -> Vec<&'a BStr> {
    line.iter().map(BStr::new).collect()
}
