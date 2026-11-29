//! `ArgGroup` and `#[arg(arg_group)]` compile errors.
use winnow_args::{ArgGroup, Args};

#[derive(ArgGroup)]
struct NotAnEnum {
    a: bool,
}

#[derive(ArgGroup)]
enum NamedFields {
    A { x: bool },
}

#[derive(ArgGroup)]
enum TwoValues {
    A(u32, u32),
}

#[derive(ArgGroup)]
enum Generic<T> {
    A(T),
}

#[derive(ArgGroup)]
enum Clash {
    #[arg(long = "same")]
    A,
    #[arg(long = "same")]
    B,
}

#[derive(ArgGroup)]
enum Empty {}

#[derive(Args)]
struct GroupOnABool {
    #[arg(arg_group)]
    flag: bool,
}

#[derive(Args)]
struct GroupOnAPositional {
    #[arg(arg_group, positional)]
    format: Option<NotAnEnum2>,
}

#[derive(ArgGroup)]
enum NotAnEnum2 {
    A,
}

#[derive(Args)]
struct GroupWithAnOption {
    #[arg(arg_group, long = "format", help = "x")]
    format: Option<NotAnEnum2>,
}

#[derive(Args)]
struct GroupWithEnv {
    #[arg(arg_group, env = "WA_FORMAT")]
    format: Option<NotAnEnum2>,
}
fn main() {}
