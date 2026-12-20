//! Value-taking options used bare: each error names the option and shows the assignment form.
use winnow_args::Args;

#[derive(Args)]
struct BareDefault {
    #[arg(long, default)]
    jobs: Option<u32>,
}

#[derive(Args)]
struct BareValueName {
    #[arg(long, value_name)]
    point: Option<String>,
}

#[derive(Args)]
struct BareHelp {
    #[arg(long, help)]
    point: Option<String>,
}

#[derive(Args)]
struct BareNote {
    #[arg(long, note)]
    point: Option<String>,
}

#[derive(Args)]
struct BareAlias {
    #[arg(long, alias)]
    point: Option<String>,
}

#[derive(Args)]
struct BareDisplayOrder {
    #[arg(long, display_order)]
    point: Option<String>,
}

#[derive(Args)]
struct BareDelimiter {
    #[arg(long, delimiter)]
    point: Vec<String>,
}

#[derive(Args)]
struct BareValues {
    #[arg(long, values)]
    point: Vec<String>,
}

#[derive(Args)]
struct BareEnvAccepted {
    #[arg(long, env)]
    home: Option<String>,
}

fn main() {}
