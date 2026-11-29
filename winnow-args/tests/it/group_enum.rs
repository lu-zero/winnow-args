//! An argument group held as one enum: `#[derive(ArgGroup)]` on the enum, the
//! field marked `#[arg(arg_group)]` as `T`, `Option<T>` or `Vec<T>`.

use std::path::PathBuf;
use winnow_args::{ArgGroup, Args, Error, ErrorKind};

#[derive(ArgGroup, Debug, PartialEq)]
#[arg(name = "format")]
enum Format {
    /// Print JSON
    Json,
    /// Print YAML
    Yaml,
    #[arg(short = 'p', long = "plain", visible_alias = "text")]
    PlainText,
    /// Write to a file
    Out(PathBuf),
}

#[derive(Args, Debug)]
struct Optional {
    #[arg(arg_group)]
    format: Option<Format>,
    #[arg(long)]
    verbose: bool,
}

#[derive(Args, Debug)]
struct Required {
    #[arg(arg_group)]
    format: Format,
}

#[derive(Args, Debug)]
struct Multiple {
    #[arg(arg_group)]
    format: Vec<Format>,
}

#[derive(Args, Debug)]
struct Related {
    #[arg(arg_group)]
    format: Option<Format>,
    #[arg(long, requires("format"))]
    pretty: bool,
}

fn parse<T: Args>(line: &[&str]) -> Result<T, Error> {
    T::parse_words(&crate::words(line))
}

fn err<T: Args + std::fmt::Debug>(line: &[&str]) -> Error {
    parse::<T>(line).expect_err(&format!("{line:?} should fail"))
}

#[test]
fn an_optional_group_is_none_when_no_member_is_given() {
    let a = parse::<Optional>(&[]).unwrap();
    assert_eq!(a.format, None);
    assert!(!a.verbose);
}

#[test]
fn each_variant_is_one_flag_by_its_own_name_or_spelling() {
    assert_eq!(
        parse::<Optional>(&["--json"]).unwrap().format,
        Some(Format::Json)
    );
    assert_eq!(
        parse::<Optional>(&["--yaml"]).unwrap().format,
        Some(Format::Yaml)
    );
    assert_eq!(
        parse::<Optional>(&["-p"]).unwrap().format,
        Some(Format::PlainText)
    );
    assert_eq!(
        parse::<Optional>(&["--plain"]).unwrap().format,
        Some(Format::PlainText)
    );
    assert_eq!(
        parse::<Optional>(&["--text"]).unwrap().format,
        Some(Format::PlainText)
    );
}

#[test]
fn two_different_members_conflict() {
    let e = err::<Optional>(&["--json", "--yaml"]);
    assert_eq!(e.kind(), ErrorKind::Conflict);
    assert!(e.to_string().contains("--yaml"), "{e}");
    assert!(e.to_string().contains("--json"), "{e}");
    let e = err::<Optional>(&["--yaml", "-p"]);
    assert_eq!(e.kind(), ErrorKind::Conflict);
}

#[test]
fn the_same_member_twice_is_one_occurrence() {
    let a = parse::<Optional>(&["--json", "--json"]).unwrap();
    assert_eq!(a.format, Some(Format::Json));
}

#[test]
fn a_value_variant_takes_its_word_attached_or_detached() {
    assert_eq!(
        parse::<Optional>(&["--out", "x.txt"]).unwrap().format,
        Some(Format::Out(PathBuf::from("x.txt")))
    );
    assert_eq!(
        parse::<Optional>(&["--out=x.txt"]).unwrap().format,
        Some(Format::Out(PathBuf::from("x.txt")))
    );
    let e = err::<Optional>(&["--out"]);
    assert_eq!(e.kind(), ErrorKind::MissingValue);
    // A payload that cannot convert is an invalid value, named by its member.
    #[derive(ArgGroup, Debug, PartialEq)]
    enum Level {
        Num(u32),
    }
    #[derive(Args, Debug)]
    struct WithLevel {
        #[arg(arg_group)]
        level: Option<Level>,
    }
    let e = err::<WithLevel>(&["--num", "abc"]);
    assert_eq!(e.kind(), ErrorKind::InvalidValue, "{e}");
    assert!(e.to_string().contains("--num"), "{e}");
    // The error points at the flag, not at the end of the input.
    assert_eq!(e.offset(), 0, "{e}");
    assert_eq!(
        parse::<WithLevel>(&["--num", "3"]).unwrap().level,
        Some(Level::Num(3))
    );
}

#[test]
fn a_value_variant_conflicts_with_a_switch_member() {
    let e = err::<Optional>(&["--out", "x", "--json"]);
    assert_eq!(e.kind(), ErrorKind::Conflict);
}

#[test]
fn a_required_group_reports_its_name_and_members() {
    let e = err::<Required>(&[]);
    assert_eq!(e.kind(), ErrorKind::MissingOneOf);
    assert!(e.to_string().contains("format"), "{e}");
    assert!(e.to_string().contains("--json"), "{e}");
    assert_eq!(parse::<Required>(&["--yaml"]).unwrap().format, Format::Yaml);
}

#[test]
fn a_vec_keeps_every_occurrence_in_order() {
    let m = parse::<Multiple>(&["--json", "--out", "a", "--yaml", "-p"]).unwrap();
    assert_eq!(
        m.format,
        vec![
            Format::Json,
            Format::Out(PathBuf::from("a")),
            Format::Yaml,
            Format::PlainText
        ]
    );
    assert!(parse::<Multiple>(&[]).unwrap().format.is_empty());
}

#[test]
fn a_relation_can_name_the_group_by_its_field() {
    // `pretty` requires `format` to have a value.
    let e = err::<Related>(&["--pretty"]);
    assert_eq!(e.kind(), ErrorKind::MissingRequired);
    assert!(parse::<Related>(&["--pretty", "--json"]).is_ok());
    assert!(parse::<Related>(&["--pretty"]).is_err());
    let a = parse::<Related>(&["--json"]).unwrap();
    assert!(!a.pretty);
}

#[test]
fn a_struct_with_an_arg_group_field_can_be_flattened() {
    #[derive(Args, Debug)]
    struct Common {
        #[arg(arg_group)]
        format: Option<Format>,
        #[arg(long)]
        verbose: bool,
    }
    #[derive(Args, Debug)]
    struct Root {
        #[arg(flatten)]
        common: Common,
        #[arg(long)]
        dry: bool,
    }
    #[derive(Args, Debug)]
    struct Outer {
        #[arg(flatten)]
        root: Root,
    }
    let r = parse::<Root>(&["--json", "--dry"]).unwrap();
    assert_eq!(r.common.format, Some(Format::Json));
    assert!(r.dry);
    // The conflict is still detected through the flatten.
    let e = err::<Root>(&["--json", "--yaml"]);
    assert_eq!(e.kind(), ErrorKind::Conflict);
    // And through two levels of flattening.
    let r = parse::<Outer>(&["--yaml"]).unwrap();
    assert_eq!(r.root.common.format, Some(Format::Yaml));
    let e = err::<Outer>(&["-p", "--json"]);
    assert_eq!(e.kind(), ErrorKind::Conflict);
    // A value member reads its word through the flatten too.
    let r = parse::<Root>(&["--out", "x"]).unwrap();
    assert_eq!(r.common.format, Some(Format::Out(PathBuf::from("x"))));
    // An unknown flag is still unknown.
    let e = err::<Root>(&["--nope"]);
    assert_eq!(e.kind(), ErrorKind::UnknownFlag);
}

#[test]
fn a_member_may_share_its_letter_and_long_letter() {
    // `--p` and `-p` are different flags; both select the same member.
    #[derive(ArgGroup, Debug, PartialEq)]
    enum P {
        #[arg(short = 'p', long = "p")]
        Plain,
    }
    #[derive(Args, Debug)]
    struct Ex {
        #[arg(arg_group)]
        p: Option<P>,
    }
    assert_eq!(parse::<Ex>(&["-p"]).unwrap().p, Some(P::Plain));
    assert_eq!(parse::<Ex>(&["--p"]).unwrap().p, Some(P::Plain));
}

#[test]
fn a_member_short_is_read_inside_a_bundle() {
    #[derive(Args, Debug)]
    struct Ex {
        #[arg(arg_group)]
        format: Option<Format>,
        #[arg(short = 'v', long)]
        verbose: bool,
    }
    // `-vp` bundles the struct's own `-v` with the member's `-p`.
    let a = parse::<Ex>(&["-vp"]).unwrap();
    assert_eq!(a.format, Some(Format::PlainText));
    assert!(a.verbose);
}

#[cfg(feature = "help-text")]
#[test]
fn help_lists_one_row_per_member() {
    let e = err::<Required>(&["--help"]);
    let page = e.render_help("ex").unwrap();
    for needle in [
        "--json",
        "--yaml",
        "--plain",
        "-p",
        "--out",
        "Print JSON",
        "Write to a file",
        // A visible alias shows after the long name.
        "--text",
    ] {
        assert!(page.contains(needle), "page lacks {needle}:\n{page}");
    }
}

#[test]
fn a_visible_alias_selects_the_member() {
    assert_eq!(
        parse::<Optional>(&["--text"]).unwrap().format,
        Some(Format::PlainText)
    );
}
