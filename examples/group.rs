//! One field as an enum of flags: `#[derive(ArgGroup)]` on the enum and
//! `#[arg(arg_group)]` on the field make each variant a member of one group.
//! Two members given together conflict, a bare field must be given, a
//! relation names the group by its field, and `--help` lists one row per
//! member.
//!
//!     cargo run --example group -- --json data.csv
//!     cargo run --example group -- -o report.txt data.csv   # a member with a value
//!     cargo run --example group -- --json --yaml data.csv   # a conflict
//!     cargo run --example group -- --pretty data.csv        # the group is missing
//!     cargo run --example group -- data.csv                 # the group is required
//!     cargo run --example group -- -h                       # one row per member

use std::path::PathBuf;

use winnow_args::{ArgGroup, Args};

/// Write a report.
#[derive(Args, Debug)]
#[arg(name = "report", version = "1.0.0")]
struct Report {
    #[arg(arg_group)]
    format: Format,
    /// Pretty-print it.
    #[arg(long, requires("format"))]
    pretty: bool,
    /// The data to report on.
    #[arg(positional)]
    input: PathBuf,
}

/// How to print the report, held as one enum: each variant is one flag of
/// the `format` group.
#[derive(ArgGroup, Debug)]
#[arg(name = "format")]
enum Format {
    /// Print JSON.
    Json,
    /// Print YAML.
    Yaml,
    /// Write to a file instead.
    #[arg(short = 'o', long = "out", value_name = "FILE")]
    Out(PathBuf),
}

fn main() {
    let report = Report::parse();
    if let Format::Out(file) = &report.format {
        println!("writing to {}", file.display());
    }
    println!("{report:?}");
}
