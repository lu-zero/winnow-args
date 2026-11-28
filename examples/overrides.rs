//! Two flags that override each other, and what `override_self` does when one
//! is given again after the other displaced it.
//!
//!     cargo run --example overrides -- --b=1 --a=2 --b=3
//!     first: Ok(War { a: None, b: Some(3) })    # re-given after displaced, it stands
//!     error: Ok(Strict { a: None, b: Some(3) })
//!
//!     cargo run --example overrides -- --a=2 --b=1 --b=3
//!     first: Ok(War { a: None, b: Some(1) })    # first of its own occurrences wins
//!     error: Ok(Strict { a: None, b: Some(3) })
//!
//!     cargo run --example overrides -- --a=1 --b=2 --a=3
//!     first: Ok(War { a: Some(3), b: None })    # the override winner satisfies `required`
//!     error: Err("`--a` was given more than once")   # a repeat is a repeat

use winnow_args::Args;

/// First wins among this flag's own occurrences.
#[derive(Args, Debug)]
struct War {
    /// Displaces `--b` while it stands.
    #[arg(long, overrides = "--b")]
    a: Option<u32>,
    /// Required, but an override winner satisfies it.
    #[arg(long, required, override_self = "first")]
    b: Option<u32>,
}

/// A repeat is an error, even after a displacement.
#[derive(Args, Debug)]
struct Strict {
    #[arg(long, overrides = "--b", override_self = "error")]
    a: Option<u32>,
    #[arg(long)]
    b: Option<u32>,
}

fn main() {
    let argv: Vec<_> = std::env::args_os().skip(1).collect();
    println!(
        "first: {:?}",
        War::parse_from(&argv).map_err(|e| e.to_string())
    );
    println!(
        "error: {:?}",
        Strict::parse_from(&argv).map_err(|e| e.to_string())
    );
}
