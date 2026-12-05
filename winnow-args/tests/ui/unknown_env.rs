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

#[derive(Args)]
struct NoPolicy {
    #[arg(unknown_env)]
    stray: Vec<(String, std::ffi::OsString)>,
}

#[derive(winnow_args::Subcommand)]
enum Commands {
    #[arg(unknown_env(prefix = "PUB_"))]
    Publish {
        #[arg(long)]
        track: Option<String>,
    },
}

fn main() {}
