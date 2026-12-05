//! `unknown_env(…)` on a command: what it needs and what it refuses.
use winnow_args::Args;

#[derive(Args)]
#[arg(unknown_env(check = |_, _| winnow_args::env::Verdict::Ignore))]
struct NoPrefix {
    #[arg(long)]
    verbose: bool,
}

#[derive(Args)]
#[arg(unknown_env(prefix = ""))]
struct EmptyPrefix {
    #[arg(long)]
    verbose: bool,
}

#[derive(Args)]
#[arg(unknown_env(prefix = "MOQ_", deny("MOQ_X")))]
struct UnknownKey {
    #[arg(long)]
    verbose: bool,
}

fn main() {}
