//! `env("VAR", …)` on a command: an environment variable it documents but no
//! flag reads. Help and the pages list it; nothing is read at run time, and
//! subcommands do not inherit it.

use winnow_args::{Args, Error, Subcommand, with_env};

#[derive(Args, Debug)]
#[arg(
    name = "tool",
    env(
        "SHELL",
        help = "Which shell to run.",
        default_note = "bash",
        in_short_help
    ),
    env(
        "COLOR",
        help = "When to paint.",
        long_help = "Paint always, never, or when the output is a terminal.",
        choices("always" = "Force color", "auto", "never")
    ),
    env("OLD_EDITOR", help = "Gone.", deprecated = "use EDITOR", hide)
)]
struct Cli {
    /// Talk more.
    #[arg(short, long)]
    verbose: bool,
    #[arg(subcommand)]
    command: Option<Cmd>,
}

#[derive(Subcommand, Debug)]
enum Cmd {
    /// Run it.
    Run,
}

fn help(line: &[&str]) -> String {
    let error: Error = Cli::parse_from(line).unwrap_err();
    with_env(&[("COLUMNS", "80")], || error.render_help("tool")).expect("a help request")
}

#[test]
fn the_help_data_holds_what_was_written() {
    let vars = Cli::HELP.env_vars;
    assert_eq!(vars.len(), 3);
    assert_eq!(vars[0].name, "SHELL");
    assert_eq!(vars[0].help, "Which shell to run.");
    assert_eq!(vars[0].default_note, "bash");
    assert!(!vars[0].hide);
    assert!(vars[0].in_short_help);
    assert_eq!(vars[1].choices, ["always", "auto", "never"]);
    assert!(!vars[1].in_short_help);
    assert_eq!(vars[1].choice_help, ["Force color", "", ""]);
    assert!(vars[2].hide);
    assert_eq!(vars[2].deprecated.map(|d| d.message), Some("use EDITOR"));
    // A subcommand does not inherit them.
    assert!(Cli::HELP.subcommands[0].command.env_vars.is_empty());
}

#[test]
fn the_short_page_lists_only_the_variables_marked_for_it() {
    let short = help(&["-h"]);
    assert!(short.contains("Environment:"), "{short}");
    assert!(short.contains("SHELL"), "{short}");
    assert!(short.contains("Which shell to run."), "{short}");
    assert!(short.contains("[default: bash]"), "{short}");
    // Unmarked, and hidden: neither is on the short page.
    assert!(!short.contains("COLOR"), "{short}");
    assert!(!short.contains("OLD_EDITOR"), "{short}");
}

#[test]
fn the_long_page_lists_every_visible_variable() {
    let long = help(&["--help"]);
    assert!(long.contains("Environment:"), "{long}");
    assert!(long.contains("SHELL"), "{long}");
    assert!(long.contains("COLOR"), "{long}");
    assert!(
        long.contains("Paint always, never, or when the output is a terminal."),
        "{long}"
    );
    assert!(long.contains("Possible values:"), "{long}");
    assert!(long.contains("- always: Force color"), "{long}");
    // Hidden: on neither page.
    assert!(!long.contains("OLD_EDITOR"), "{long}");
}

/// No variable marks itself for the short page: `-h` has no section at all.
#[derive(Args, Debug)]
#[arg(name = "quiet", env("EDITOR", help = "What to edit with."))]
struct Quiet {
    /// Talk more.
    #[arg(short, long)]
    verbose: bool,
}

#[test]
fn a_command_with_no_marked_variable_has_no_short_section() {
    let page = |line: &[&str]| {
        let error: Error = Quiet::parse_from(line).unwrap_err();
        with_env(&[("COLUMNS", "80")], || error.render_help("quiet")).expect("a help request")
    };
    let short = page(&["-h"]);
    assert!(!short.contains("Environment"), "{short}");
    assert!(!short.contains("EDITOR"), "{short}");
    let long = page(&["--help"]);
    assert!(long.contains("Environment:"), "{long}");
    assert!(long.contains("EDITOR"), "{long}");
}

#[test]
fn nothing_is_read_from_the_environment() {
    // The documented variables are not consulted: a parse is unaffected.
    let cli = with_env(&[("SHELL", "/bin/zsh"), ("COLOR", "always")], || {
        Cli::parse_from(["run"]).unwrap()
    });
    assert!(matches!(cli.command, Some(Cmd::Run)));
}

#[test]
fn a_subcommand_does_not_inherit_the_variables() {
    let error: Error = Cli::parse_from(["run", "--help"]).unwrap_err();
    let page =
        with_env(&[("COLUMNS", "80")], || error.render_help("tool")).expect("a help request");
    assert!(!page.contains("Environment"), "{page}");
    assert!(!page.contains("SHELL"), "{page}");
}

/// Variables documented by a struct that is flattened.
#[derive(Args, Debug)]
#[arg(env("PAGER", help = "What shows long output.", in_short_help))]
struct Paging {
    #[arg(long)]
    no_pager: bool,
}

#[derive(Args, Debug)]
#[arg(name = "viewer", env("EDITOR", help = "What edits a file."))]
struct Viewer {
    #[arg(flatten)]
    paging: Paging,
}

#[test]
fn a_flattened_struct_s_variables_are_included() {
    let names: Vec<_> = Viewer::help_data()
        .env_vars
        .iter()
        .map(|e| e.name)
        .collect();
    assert_eq!(names, ["EDITOR", "PAGER"]);
    let error: Error = Viewer::parse_from(["--help"]).unwrap_err();
    let page =
        with_env(&[("COLUMNS", "80")], || error.render_help("viewer")).expect("a help request");
    assert!(page.contains("What shows long output."), "{page}");
    // Marked in the flattened struct, it is on the short page too; the
    // parent's own, unmarked, is not.
    let error: Error = Viewer::parse_from(["-h"]).unwrap_err();
    let short =
        with_env(&[("COLUMNS", "80")], || error.render_help("viewer")).expect("a help request");
    assert!(short.contains("PAGER"), "{short}");
    assert!(!short.contains("EDITOR"), "{short}");
}
