//! A subcommand's `unknown_env` would be dropped: only the parsed struct's
//! runs, with those of the structs it flattens. A struct with an
//! `unknown_env` field cannot be flattened: only the parsed struct's is filled.
use winnow_args::Args;

#[derive(Args)]
#[arg(unknown_env(prefix = "NET_"))]
struct Net {
    #[arg(long)]
    port: Option<u16>,
}

#[derive(Args)]
#[arg(unknown_env(prefix = "NET_"))]
struct Kept {
    #[arg(long)]
    host: Option<String>,
    #[arg(unknown_env)]
    stray: Vec<(String, std::ffi::OsString)>,
}

#[derive(Args)]
struct Flattens {
    #[arg(flatten)]
    net: Net,
    #[arg(flatten)]
    kept: Kept,
}

#[derive(winnow_args::Subcommand)]
enum Commands {
    Serve(Net),
}

fn main() {}
