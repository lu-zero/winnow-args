//! `no_flag`: a field read from `env` only.
use winnow_args::Args;

#[derive(Args)]
struct NoVariable {
    #[arg(no_flag)]
    theme: Option<String>,
}

#[derive(Args)]
struct AndAName {
    #[arg(long, env = "THEME", no_flag)]
    theme: Option<String>,
}

#[derive(Args)]
struct AndPositional {
    #[arg(positional, env = "THEME", no_flag)]
    theme: Option<String>,
}

fn main() {}

#[derive(Args)]
struct AndCount {
    #[arg(env = "THEME", no_flag, count)]
    theme: u8,
}
