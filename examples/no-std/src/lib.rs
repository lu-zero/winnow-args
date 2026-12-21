//! A derived command that builds without `std`, checked for a bare-metal target.

#![no_std]

use winnow_args::Args;

#[derive(Args)]
pub struct Probe {
    /// Say more.
    #[arg(short, long)]
    pub verbose: bool,
    /// How many.
    #[arg(long, default = "1")]
    pub count: u32,
    /// Where to start.
    #[arg(positional)]
    pub start: Option<u32>,
}

/// The bytes-taking completion callback exists without `std`.
pub fn completion(words: &[&winnow_args::BStr]) -> Option<()> {
    Probe::completion_request_words(words).map(|_| ())
}
