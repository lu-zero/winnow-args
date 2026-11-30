//! Signed operands: bash numbers the directory stack from the left with `+N`
//! and from the right with `-N`, while a plain word is a path and `+N` after
//! `--` is a literal directory name.
//!
//!     cargo run --example numeric -- +1
//!     cargo run --example numeric -- -0
//!     cargo run --example numeric -- /tmp
//!     cargo run --example numeric -- 123
//!     cargo run --example numeric -- -- +1
//!     cargo run --example numeric -- -1x       # an unknown flag
//!     cargo run --example numeric -- +foo      # an invalid value

use winnow_args::Args;
use winnow_args::value::Signed;

#[derive(Args, Debug)]
#[arg(name = "pushd", version = "1.0.0")]
struct Pushd {
    /// Only change the stack, not the working directory.
    #[arg(short = 'n')]
    no_directory_change: bool,
    /// A stack index, from the left with `+` and from the right with `-`.
    #[arg(positional, numeric, value_name = "INDEX", conflicts("path"))]
    index: Option<Signed<usize>>,
    /// A directory to push onto the stack.
    #[arg(positional)]
    path: Option<String>,
    /// A directory whose name happens to start with `+` or `-`.
    #[arg(positional, double_dash = "required")]
    literal_dir: Option<String>,
}

fn main() {
    let pushd = Pushd::parse();
    let stack = 4;
    match (&pushd.index, &pushd.path, &pushd.literal_dir) {
        (Some(Signed::Plus(n)), _, _) => println!("index {n} from the left of {stack}"),
        (Some(Signed::Minus(n)), _, _) => {
            println!(
                "index {} from the right of {stack}",
                stack - 1 - (*n).min(stack - 1)
            );
        }
        (_, _, Some(dir)) => println!("literal directory: {dir}"),
        (_, Some(dir), _) => println!("directory: {dir}"),
        _ => println!("exchange the top two directories"),
    }
    println!("{pushd:?}");
}
