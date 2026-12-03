//! Reading a variable no flag sets: a field with `no_flag`, and a documented
//! variable read on demand with `env_var!`.

use winnow_args::{Args, Error, ErrorKind, ValueEnum, env_var, with_env};

#[derive(ValueEnum, Debug, Clone, Copy, PartialEq)]
enum Theme {
    Dark,
    Light,
}

/// A tool.
#[derive(Args, Debug)]
#[arg(
    name = "tool",
    env(
        "TOOL_PAGER",
        help = "What shows long output.",
        choices("less", "more")
    ),
    env("TOOL_JOBS", help = "How many at once."),
    env("TOOL_OLD", help = "Gone.", deprecated = "use TOOL_PAGER")
)]
struct Tool {
    /// Talk more.
    #[arg(short, long)]
    verbose: bool,
    /// The colours.
    #[arg(env = "TOOL_THEME", no_flag, default = "dark")]
    theme: Theme,
    /// Where state lives.
    #[arg(env = "TOOL_HOME", no_flag)]
    home: Option<String>,
    /// Quiet from the environment.
    #[arg(env = "TOOL_QUIET", no_flag)]
    quiet: bool,
}

fn parse(line: &[&str], env: &[(&str, &str)]) -> Result<Tool, Error> {
    with_env(env, || Tool::parse_from(line.iter().copied()))
}

#[test]
fn a_no_flag_field_is_read_from_its_variable() {
    let tool = parse(
        &[],
        &[
            ("TOOL_THEME", "light"),
            ("TOOL_HOME", "/h"),
            ("TOOL_QUIET", "1"),
        ],
    )
    .unwrap();
    assert_eq!(
        (tool.theme, tool.home.as_deref(), tool.quiet),
        (Theme::Light, Some("/h"), true)
    );
    let tool = parse(&[], &[]).unwrap();
    assert_eq!(
        (tool.theme, tool.home, tool.quiet),
        (Theme::Dark, None, false)
    );
    let tool = parse(&[], &[("TOOL_QUIET", "off")]).unwrap();
    assert!(!tool.quiet);
}

#[test]
fn a_bad_value_names_the_variable() {
    let error = parse(&[], &[("TOOL_THEME", "blue")]).unwrap_err();
    assert_eq!(
        (error.kind(), error.token()),
        (ErrorKind::InvalidChoice, Some("$TOOL_THEME"))
    );
    assert_eq!(
        error.to_string(),
        "invalid value `blue` for `$TOOL_THEME`: expected one of dark, light"
    );
}

#[test]
fn no_word_sets_a_no_flag_field() {
    for word in ["--theme", "--home", "--quiet"] {
        let error = parse(&[word], &[]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::UnknownFlag, "{word}");
    }
}

#[test]
#[cfg(feature = "help-text")]
fn help_lists_a_no_flag_field_under_its_variable() {
    let render = |line: &[&str]| {
        let error = parse(line, &[]).unwrap_err();
        with_env(&[("COLUMNS", "80")], || error.render_help("tool")).expect("a help request")
    };
    let long = render(&["--help"]);
    let options = long.split("Environment:").next().unwrap();
    assert!(
        !options.contains("theme") && !options.contains("THEME"),
        "{long}"
    );
    let environment = long.split("Environment:").nth(1).unwrap();
    // The fields first, then the documented variables.
    let at = |name: &str| {
        environment
            .find(name)
            .unwrap_or_else(|| panic!("{name}: {long}"))
    };
    assert!(
        at("TOOL_THEME") < at("TOOL_HOME") && at("TOOL_HOME") < at("TOOL_PAGER"),
        "{long}"
    );
    assert!(environment.contains("The colours."), "{long}");
    assert!(environment.contains("[default: dark]"), "{long}");
    assert!(!environment.contains("[env: "), "{long}");
    // The fields are inputs, on the short page too; the documented
    // variables, not marked `in_short_help`, are not.
    let short = render(&["-h"]);
    assert!(short.contains("TOOL_THEME"), "{short}");
    assert!(!short.contains("TOOL_PAGER"), "{short}");
}

#[test]
fn a_documented_variable_is_read_on_demand() {
    with_env(&[("TOOL_PAGER", "less"), ("TOOL_JOBS", "4")], || {
        let pager: Option<String> = env_var!(Tool, "TOOL_PAGER").unwrap();
        let jobs: Option<u8> = env_var!(Tool, "TOOL_JOBS").unwrap();
        assert_eq!((pager.as_deref(), jobs), (Some("less"), Some(4)));
    });
    with_env(&[], || {
        let jobs: Option<u8> = env_var!(Tool, "TOOL_JOBS").unwrap();
        assert_eq!(jobs, None);
    });
}

#[test]
fn a_documented_variable_s_choices_and_type_are_enforced() {
    with_env(&[("TOOL_PAGER", "most"), ("TOOL_JOBS", "many")], || {
        let error = env_var!(Tool, "TOOL_PAGER")
            .map(|_: Option<String>| ())
            .unwrap_err();
        assert_eq!(
            (error.kind(), error.token()),
            (ErrorKind::InvalidChoice, Some("$TOOL_PAGER"))
        );
        let error = env_var!(Tool, "TOOL_JOBS")
            .map(|_: Option<u8>| ())
            .unwrap_err();
        assert_eq!(
            (error.kind(), error.token()),
            (ErrorKind::InvalidValue, Some("$TOOL_JOBS"))
        );
    });
}

#[test]
fn a_deprecated_documented_variable_records_a_warning() {
    let _ = Tool::warnings();
    with_env(&[("TOOL_OLD", "x")], || {
        let old: Option<String> = env_var!(Tool, "TOOL_OLD").unwrap();
        assert_eq!(old.as_deref(), Some("x"));
    });
    let warnings = Tool::warnings();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert_eq!(warnings[0].name, "TOOL_OLD");
    #[cfg(feature = "help-text")]
    assert_eq!(
        warnings[0].render(),
        "warning: the variable TOOL_OLD is deprecated: use TOOL_PAGER\n"
    );
}

#[derive(Args, Debug)]
#[arg(name = "need")]
struct Need {
    /// The token to sign with.
    #[arg(env = "NEED_TOKEN", no_flag)]
    token: String,
}

#[test]
fn a_required_no_flag_field_names_its_variable() {
    let error = with_env(&[], || Need::parse_from(std::iter::empty::<&str>())).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::MissingRequired);
    assert_eq!(
        error.to_string(),
        "the following required arguments were not provided: `$NEED_TOKEN`"
    );
}

/// A variable both documented and read into a no_flag field: listed once.
#[cfg(feature = "help-text")]
#[derive(Args, Debug)]
#[arg(name = "both", env("BOTH_MODE", help = "Documented on its own."))]
struct Both {
    /// The mode.
    #[arg(env = "BOTH_MODE", no_flag)]
    mode: Option<String>,
}

#[test]
#[cfg(feature = "help-text")]
fn a_variable_a_field_reads_is_listed_once() {
    for line in [&["--help"][..], &["-h"][..]] {
        let error = Both::parse_from(line.iter().copied()).unwrap_err();
        let page =
            with_env(&[("COLUMNS", "80")], || error.render_help("both")).expect("a help request");
        let environment = page.split("Environment:").nth(1).unwrap_or("");
        assert_eq!(environment.matches("BOTH_MODE").count(), 1, "{page}");
    }
}
