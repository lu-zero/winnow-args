//! `env("NAME", …)` on a command: what it does not take.
use winnow_args::Args;

#[derive(Args)]
#[arg(env("SHELL", colour = "always"))]
struct UnknownKey {
    #[arg(long)]
    verbose: bool,
}

#[derive(Args)]
#[arg(env("SHELL", values("a", "b")))]
struct UnknownList {
    #[arg(long)]
    verbose: bool,
}

#[derive(Args)]
#[arg(env("SHELL", short))]
struct UnknownSwitch {
    #[arg(long)]
    verbose: bool,
}

#[derive(Args)]
#[arg(env("SHELL", help("Which shell")))]
struct TextAsList {
    #[arg(long)]
    verbose: bool,
}

fn main() {}
