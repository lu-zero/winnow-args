//! Help text: `static` data the derive emits, rendered only when asked for.
//!
//! Nothing here runs during a successful parse. A command's [`Command`] sits in
//! read-only data until `--help` (or `-h`) returns it inside an
//! [`ErrorKind::HelpRequested`](crate::ErrorKind::HelpRequested), and
//! [`render`] turns it into text.

use core::fmt::Write as _;

use alloc::borrow::ToOwned;
use alloc::format;
use alloc::string::String;
use alloc::vec;
use alloc::vec::Vec;

use winnow::combinator::{alt, delimited, dispatch, fail, peek, repeat};
use winnow::prelude::*;
use winnow::token::{any, none_of, take_until, take_while};

use crate::color::Paint;
pub use crate::color::{Depth, Palette, Theme};

/// One command's help: what it is, what it takes, what it contains.
///
/// Written by the derive, as [`Item`] and [`Sub`] are. Fields are added as
/// help learns to show more: a value written by hand ends in
/// `..Command::EMPTY`, and so keeps compiling when one is.
#[derive(Debug)]
pub struct Command {
    /// The command's own name; empty for a root that leaves it to `argv[0]`.
    pub name: &'static str,
    /// First paragraph of the description.
    pub about: &'static str,
    /// The whole description, for `--help`.
    pub long_about: &'static str,
    /// Text after the lists, for `-h`.
    pub after_help: &'static str,
    /// Text after the lists, for `--help`.
    pub after_long_help: &'static str,
    /// Text before the description, for `-h`.
    pub before_help: &'static str,
    /// Text before the description, for `--help`.
    pub before_long_help: &'static str,
    /// The usage lines, as written, in place of the ones help makes.
    pub usage: &'static str,
    /// Flags and positionals, in declaration order.
    pub items: &'static [Item],
    /// Subcommands, in declaration order.
    pub subcommands: &'static [Sub],
    /// Whether a subcommand must be given.
    pub subcommand_required: bool,
    /// Whether `--help` is supplied (not declared or disabled).
    pub help_flag: bool,
    /// Whether the supplied help flag has `-h` as well as `--help`.
    pub help_short: bool,
    /// The version, when `-V`/`--version` are supplied.
    pub version: Option<&'static str>,
    /// What `--version` prints in place of the version.
    pub long_version: Option<&'static str>,
    /// The subcommand a line that names none runs: marked `(default)` in
    /// the list.
    pub default_subcommand: Option<&'static str>,
    /// Whether a flag this command does not take selects the default
    /// subcommand too.
    pub default_subcommand_flags: bool,
    /// Whether the default subcommand's page follows this one.
    pub default_subcommand_help: bool,
    /// Whether each subcommand's usage line, description and arguments stand
    /// where the list of subcommands would.
    pub flatten_help: bool,
    /// Command lines to try, in an Examples section.
    pub examples: &'static [Example],
    /// What `--help` says under a heading, before its entries.
    pub headings: &'static [Heading],
    /// Environment variables the command documents but no flag reads.
    pub env_vars: &'static [EnvVar],
    /// Whether a program run under a subcommand's name (a link to it, as
    /// busybox's applets are) is that subcommand.
    pub multicall: bool,
    /// Whether a word that names no subcommand, where nothing else takes
    /// it, is an external one, with the rest of the line its own.
    pub external_subcommands: bool,
    /// Whether `--help` prints the short page, as `-h` does.
    pub brief_help: bool,
    /// The prefixes of variables this program owns: its own, then those of
    /// the structs it flattens. After a parse that succeeded, a variable under
    /// one that nothing in the tree reads is judged by the policy with the
    /// longest prefix it matches. The derive does that from `parse_words`; an
    /// implementation written by hand calls
    /// [`Args::judge_unknown_env`](crate::Args::judge_unknown_env).
    pub unknown_env: &'static [UnknownEnv],
}

impl Command {
    /// A command that takes nothing and says nothing. A value written by
    /// hand ends in `..Command::EMPTY`, and a release that adds a field does
    /// not break it.
    pub const EMPTY: Command = Command {
        name: "",
        about: "",
        long_about: "",
        after_help: "",
        after_long_help: "",
        before_help: "",
        before_long_help: "",
        usage: "",
        items: &[],
        subcommands: &[],
        subcommand_required: false,
        help_flag: false,
        help_short: false,
        version: None,
        long_version: None,
        default_subcommand: None,
        default_subcommand_flags: false,
        default_subcommand_help: false,
        flatten_help: false,
        examples: &[],
        headings: &[],
        env_vars: &[],
        multicall: false,
        external_subcommands: false,
        brief_help: false,
        unknown_env: &[],
    };

    /// The subcommand a line that names none runs.
    pub(crate) fn default_target(&self) -> Option<&'static Sub> {
        let name = self.default_subcommand?;
        let subs = self.subcommands;
        subs.iter()
            .find(|sub| sub.name == name)
            .or_else(|| subs.iter().find(|sub| sub.names.contains(&name)))
    }

    /// [`Command::default_target`], when help shows it.
    fn default_sub(&self) -> Option<&'static Sub> {
        self.default_target().filter(|sub| !sub.hide)
    }

    /// What is said under the heading `title`.
    fn heading_help(&self, title: &str) -> Option<&'static str> {
        let heading = self.headings.iter().find(|h| h.title == title)?;
        Some(heading.help).filter(|help| !help.is_empty())
    }
}

/// A command line to try.
#[derive(Debug, Clone, Copy)]
pub struct Example {
    /// The line, as typed: `prog build --release`.
    pub code: &'static str,
    /// What it is an example of, on a line of its own above; empty for none.
    pub header: &'static str,
    /// What it does, for `--help`; empty for none.
    pub help: &'static str,
}

/// What a section of the page says before its entries.
#[derive(Debug, Clone, Copy)]
pub struct Heading {
    /// The heading, as an item's [`Item::heading`] spells it.
    pub title: &'static str,
    /// The paragraph under it, for `--help`.
    pub help: &'static str,
}

/// A prefix of environment variables a program owns, as usage's
/// `unknown_env`: a variable under it that no flag, positional or documented
/// [`EnvVar`] of the whole command tree reads is a typo or a stale name.
#[derive(Debug, Clone, Copy)]
pub struct UnknownEnv {
    /// What the program's variables start with: `MOQ_`. It only says which
    /// variables are checked; every name is still declared in full.
    pub prefix: &'static str,
    /// What to do with each such variable, given its name and value: ignore
    /// it, warn, or fail the parse. Without one, or for a name that is not
    /// UTF-8, each fails the parse with
    /// [`ErrorKind::UnknownEnv`](crate::ErrorKind::UnknownEnv).
    #[cfg(feature = "std")]
    pub check: Option<fn(&str, &std::ffi::OsStr) -> crate::env::Verdict>,
}

impl UnknownEnv {
    /// No prefix and no check: what [`concat_unknown_env`] starts from.
    pub const EMPTY: UnknownEnv = UnknownEnv {
        prefix: "",
        #[cfg(feature = "std")]
        check: None,
    };
}

/// An environment variable a command documents but no flag reads: the
/// program's own code reads it. Documentation only.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnvVar {
    /// Its name, as the environment spells it.
    pub name: &'static str,
    /// What it is for, in `-h`.
    pub help: &'static str,
    /// What it is for, in `--help`, when longer.
    pub long_help: &'static str,
    /// The text help shows for its default, when the program documents one.
    pub default_note: &'static str,
    /// Why, and until when, it is deprecated.
    pub deprecated: Option<&'static crate::warn::Deprecation>,
    /// Left out of the list.
    pub hide: bool,
    /// Listed by `-h` too: otherwise the short page leaves the Environment
    /// section out, and `--help` has it alone.
    pub in_short_help: bool,
    /// The values it takes, shown in help and the pages.
    pub choices: &'static [&'static str],
    /// What each choice means, parallel to `choices`; empty when none says.
    pub choice_help: &'static [&'static str],
    /// The choices are left out of help and the pages.
    pub hide_choices: bool,
}

impl EnvVar {
    /// A variable that says nothing. A value written by hand ends in
    /// `..EnvVar::EMPTY`, and a release that adds a field does not break it.
    pub const EMPTY: EnvVar = EnvVar {
        name: "",
        help: "",
        long_help: "",
        default_note: "",
        deprecated: None,
        hide: false,
        in_short_help: false,
        choices: &[],
        choice_help: &[],
        hide_choices: false,
    };
}

/// What an [`Admonition`] says: what to know, or what to know before using it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdmonitionKind {
    /// `Note: …`.
    Note,
    /// `Warning: …`.
    Warning,
}

/// A block under an item in the long help, as usage's `note` and `warning`.
#[derive(Debug, Clone, Copy)]
pub struct Admonition {
    /// Which label it has.
    pub kind: AdmonitionKind,
    /// What it says; a block with no text is not shown.
    pub text: &'static str,
}

/// A flag or positional.
#[derive(Debug, Clone, Copy)]
pub struct Item {
    /// `-c`.
    pub short: Option<char>,
    /// `--name`.
    pub long: Option<&'static str>,
    /// Other long names it answers to, not shown.
    pub aliases: &'static [&'static str],
    /// Other long names it answers to, shown after the long name.
    pub visible_aliases: &'static [&'static str],
    /// `--no-name`, the spelling that sets it false.
    pub negate: Option<&'static str>,
    /// The value's placeholder; `None` for a switch.
    pub value_name: Option<&'static str>,
    /// A placeholder for each of [`values`](Self::values), in place of
    /// `value_name` repeated: `--point <X> <Y>`. Empty when there are none.
    pub value_names: &'static [&'static str],
    /// First paragraph of the description.
    pub help: &'static str,
    /// The whole description.
    pub long_help: &'static str,
    /// Section to list it under instead of "Options".
    pub heading: Option<&'static str>,
    /// Left out of help.
    pub hide: bool,
    /// A positional rather than a flag.
    pub positional: bool,
    /// Must be given.
    pub required: bool,
    /// Takes several values or occurrences.
    pub multiple: bool,
    /// A positional that only takes words after `--`.
    pub trailing: bool,
    /// A positional after whose value flags stop: every later word is a value,
    /// as the parser reads it (`stop_flags`, `double_dash = "automatic"`).
    pub stop_flags: bool,
    /// The value used when none is given.
    pub default: Option<&'static str>,
    /// The environment variable consulted.
    pub env: Option<&'static str>,
    /// The only values accepted, unless `choices_open`.
    pub choices: &'static [&'static str],
    /// What the choice at an index of `choices` means, `""` when nothing
    /// is said: [`FromArg::choice_help`](crate::FromArg::choice_help) given
    /// the text the field or the type wrote. `None` when neither says
    /// anything, so an item costs a function pointer and its relocation only
    /// when it has something to say. The long help lists the choices one a
    /// line when one of them says something.
    pub choice_help: Option<fn(usize) -> &'static str>,
    /// The choices are left out of help and the pages, though still
    /// accepted and completed.
    pub hide_choices: bool,
    /// The choices are suggestions: any other value is accepted. Help and the
    /// pages call them `suggested values`.
    pub choices_open: bool,
    /// Why, and until when, it is deprecated: help marks it, and giving it
    /// records a [`Warning`](crate::warn::Warning).
    pub deprecated: Option<&'static crate::warn::Deprecation>,
    /// The value is only taken attached (`--name=value`), never the next word.
    pub require_equals: bool,
    /// Also accepted by every subcommand below.
    pub global: bool,
    /// Other letters it answers to: `-l`, `-L`.
    pub more_shorts: &'static [char],
    /// The letter of its `+c` spelling.
    pub plus: Option<char>,
    /// The value may be left out.
    pub optional_value: bool,
    /// Words each occurrence takes; 1 unless declared `values = N`.
    pub values: usize,
    /// It may take more than `values` (`values = 1..`): shown as `<V>...`.
    pub more_values: bool,
    /// What its value is, for the shell that completes it.
    pub hint: crate::complete::Hint,
    /// What its value can be, given what is typed of it: asked when a shell
    /// completes it, in place of its choices and its hint.
    pub complete: Option<fn(&str) -> Vec<crate::complete::Candidate>>,
    /// Its `note`s and `warning`s, in the order they were given, shown by
    /// `--help` after the description.
    pub admonitions: &'static [Admonition],
    /// What to know before using it, shown by `--help` as `Warning: …` after
    /// the [`admonitions`](Item::admonitions); empty for none.
    pub warning: &'static str,
    /// Read from its [`env`](Item::env) variable only: no word on the command
    /// line sets it. Help lists it in the Environment section, under the
    /// variable's name, rather than among the options.
    pub no_flag: bool,
    /// Every variable it reads, shown or not: [`env`](Item::env), then its
    /// fallbacks, then its deprecated names. What
    /// [`UnknownEnv`] counts as known.
    pub env_names: &'static [&'static str],
}

impl Item {
    /// A switch with no name. A value written by hand ends in
    /// `..Item::EMPTY`, and a release that adds a field does not break it.
    pub const EMPTY: Item = Item {
        short: None,
        long: None,
        aliases: &[],
        visible_aliases: &[],
        negate: None,
        value_name: None,
        value_names: &[],
        help: "",
        long_help: "",
        heading: None,
        hide: false,
        positional: false,
        required: false,
        multiple: false,
        trailing: false,
        stop_flags: false,
        default: None,
        env: None,
        choices: &[],
        choice_help: None,
        hide_choices: false,
        choices_open: false,
        deprecated: None,
        require_equals: false,
        global: false,
        more_shorts: &[],
        plus: None,
        optional_value: false,
        values: 1,
        more_values: false,
        hint: crate::complete::Hint::Nothing,
        complete: None,
        admonitions: &[],
        warning: "",
        no_flag: false,
        env_names: &[],
    };

    /// Whether help lists it among the options or the arguments: shown, and
    /// set by the command line.
    pub(crate) fn listed(&self) -> bool {
        !self.hide && !self.no_flag
    }
}

/// Whether two items of different `parts` are spelled alike (a short letter,
/// a long name or its negation): a struct and what it flattens, checked at
/// compile time.
#[doc(hidden)]
pub const fn items_clash(parts: &[&[Item]]) -> bool {
    const fn same(a: Option<&str>, b: Option<&str>) -> bool {
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        let (a, b) = (a.as_bytes(), b.as_bytes());
        if a.len() != b.len() {
            return false;
        }
        let mut i = 0;
        while i < a.len() {
            if a[i] != b[i] {
                return false;
            }
            i += 1;
        }
        true
    }
    /// Whether `item` answers to the letter.
    const fn has_short(item: &Item, letter: char) -> bool {
        if matches!(item.short, Some(c) if c == letter) {
            return true;
        }
        let mut i = 0;
        while i < item.more_shorts.len() {
            if item.more_shorts[i] == letter {
                return true;
            }
            i += 1;
        }
        false
    }
    /// Whether `item` answers to the long name: its own, its negation, an alias.
    const fn has_long(item: &Item, name: Option<&str>) -> bool {
        if same(item.long, name) || same(item.negate, name) {
            return true;
        }
        let mut i = 0;
        while i < item.aliases.len() {
            if same(Some(item.aliases[i]), name) {
                return true;
            }
            i += 1;
        }
        i = 0;
        while i < item.visible_aliases.len() {
            if same(Some(item.visible_aliases[i]), name) {
                return true;
            }
            i += 1;
        }
        false
    }
    const fn clash(a: &Item, b: &Item) -> bool {
        if a.positional || b.positional {
            return false;
        }
        if matches!((a.plus, b.plus), (Some(x), Some(y)) if x == y) {
            return true;
        }
        if matches!(a.short, Some(c) if has_short(b, c)) {
            return true;
        }
        let mut i = 0;
        while i < a.more_shorts.len() {
            if has_short(b, a.more_shorts[i]) {
                return true;
            }
            i += 1;
        }
        if has_long(b, a.long) || has_long(b, a.negate) {
            return true;
        }
        let mut i = 0;
        while i < a.aliases.len() {
            if has_long(b, Some(a.aliases[i])) {
                return true;
            }
            i += 1;
        }
        i = 0;
        while i < a.visible_aliases.len() {
            if has_long(b, Some(a.visible_aliases[i])) {
                return true;
            }
            i += 1;
        }
        false
    }
    let mut p = 0;
    while p < parts.len() {
        let mut q = p + 1;
        while q < parts.len() {
            let (mut i, a, b) = (0, parts[p], parts[q]);
            while i < a.len() {
                let mut j = 0;
                while j < b.len() {
                    if clash(&a[i], &b[j]) {
                        return true;
                    }
                    j += 1;
                }
                i += 1;
            }
            q += 1;
        }
        p += 1;
    }
    false
}

/// Whether any item answers to a long name or letter, without treating a
/// negation as a match. The derive checks a relation's target with this.
#[doc(hidden)]
pub const fn has_flag(items: &[Item], long: Option<&str>, short: Option<char>) -> bool {
    const fn same(a: Option<&str>, b: Option<&str>) -> bool {
        let (Some(a), Some(b)) = (a, b) else {
            return false;
        };
        let (a, b) = (a.as_bytes(), b.as_bytes());
        if a.len() != b.len() {
            return false;
        }
        let mut i = 0;
        while i < a.len() {
            if a[i] != b[i] {
                return false;
            }
            i += 1;
        }
        true
    }
    const fn any_same(names: &[&str], name: Option<&str>) -> bool {
        let mut i = 0;
        while i < names.len() {
            if same(Some(names[i]), name) {
                return true;
            }
            i += 1;
        }
        false
    }
    const fn has_short(item: &Item, letter: char) -> bool {
        if matches!(item.short, Some(c) if c == letter) {
            return true;
        }
        let mut i = 0;
        while i < item.more_shorts.len() {
            if item.more_shorts[i] == letter {
                return true;
            }
            i += 1;
        }
        false
    }
    let mut i = 0;
    while i < items.len() {
        let item = &items[i];
        if long.is_some()
            && (same(item.long, long)
                || any_same(item.aliases, long)
                || any_same(item.visible_aliases, long))
        {
            return true;
        }
        match short {
            Some(c) if has_short(item, c) => return true,
            _ => {}
        }
        i += 1;
    }
    false
}

/// `parts`, one after another, as one array: a struct's own items and those
/// of the structs it flattens, joined at compile time. `N` is their total
/// length.
///
/// # Panics
///
/// At compile time, if `N` is not the total length.
#[doc(hidden)]
pub const fn concat_items<const N: usize>(parts: &[&[Item]]) -> [Item; N] {
    let mut out = [Item::EMPTY; N];
    let (mut n, mut p) = (0, 0);
    while p < parts.len() {
        let part = parts[p];
        let mut i = 0;
        while i < part.len() {
            out[n] = part[i];
            n += 1;
            i += 1;
        }
        p += 1;
    }
    assert!(n == N, "concat_items: the length is not the parts' total");
    out
}

/// [`concat_items`] for `unknown_env` policies: a struct's own, then those
/// of the structs it flattens.
///
/// # Panics
///
/// At compile time, if `N` is not the total length.
#[doc(hidden)]
pub const fn concat_unknown_env<const N: usize>(parts: &[&[UnknownEnv]]) -> [UnknownEnv; N] {
    let mut out = [UnknownEnv::EMPTY; N];
    let (mut n, mut p) = (0, 0);
    while p < parts.len() {
        let part = parts[p];
        let mut i = 0;
        while i < part.len() {
            out[n] = part[i];
            n += 1;
            i += 1;
        }
        p += 1;
    }
    assert!(
        n == N,
        "concat_unknown_env: the length is not the parts' total"
    );
    out
}

/// [`concat_items`] for documented environment variables: a struct's own,
/// then those of the structs it flattens.
///
/// # Panics
///
/// At compile time, if `N` is not the total length.
#[doc(hidden)]
pub const fn concat_env_vars<const N: usize>(parts: &[&[EnvVar]]) -> [EnvVar; N] {
    let mut out = [EnvVar::EMPTY; N];
    let (mut n, mut p) = (0, 0);
    while p < parts.len() {
        let part = parts[p];
        let mut i = 0;
        while i < part.len() {
            out[n] = part[i];
            n += 1;
            i += 1;
        }
        p += 1;
    }
    assert!(
        n == N,
        "concat_env_vars: the length is not the parts' total"
    );
    out
}

/// [`concat_items`] for what is said under headings: a struct's own, then
/// those of the structs it flattens. The first that names a title is read.
///
/// # Panics
///
/// At compile time, if `N` is not the total length.
#[doc(hidden)]
pub const fn concat_headings<const N: usize>(parts: &[&[Heading]]) -> [Heading; N] {
    let mut out = [Heading {
        title: "",
        help: "",
    }; N];
    let (mut n, mut p) = (0, 0);
    while p < parts.len() {
        let part = parts[p];
        let mut i = 0;
        while i < part.len() {
            out[n] = part[i];
            n += 1;
            i += 1;
        }
        p += 1;
    }
    assert!(
        n == N,
        "concat_headings: the length is not the parts' total"
    );
    out
}

/// A subcommand as its parent lists it.
#[derive(Debug)]
pub struct Sub {
    /// Its name.
    pub name: &'static str,
    /// Other spellings shown beside it.
    pub aliases: &'static [&'static str],
    /// Every spelling it answers to, hidden aliases included, for `help <name>`.
    pub names: &'static [&'static str],
    /// Its own help.
    pub command: &'static Command,
    /// One line about it.
    pub about: &'static str,
    /// Left out of the list.
    pub hide: bool,
    /// Why, and until when, it is deprecated: the list marks it, and
    /// naming it records a [`Warning`](crate::warn::Warning).
    pub deprecated: Option<&'static crate::warn::Deprecation>,
}

/// The command a `help a b …` line asks about: follow each word through
/// `root`'s subcommands until one names none. Gives it and the names followed.
pub fn resolve<'w>(
    root: &'static Command,
    words: impl IntoIterator<Item = &'w [u8]>,
) -> (&'static Command, Vec<&'static str>) {
    let (mut command, mut path) = (root, Vec::new());
    for word in words {
        let Some(sub) = command
            .subcommands
            .iter()
            .find(|s| s.names.iter().any(|n| n.as_bytes() == word))
        else {
            break;
        };
        path.push(sub.name);
        command = sub.command;
    }
    (command, path)
}

/// [`resolve`] with a heading title as the last word: `help build Speed`
/// names a topic of the `build` command. An unknown word ends the walk as it
/// does for `resolve`; the caller then shows the command's page.
pub fn resolve_topic<'w>(
    root: &'static Command,
    words: impl IntoIterator<Item = &'w [u8]>,
) -> (&'static Command, Vec<&'static str>, Option<&'static str>) {
    let mut words = words.into_iter().peekable();
    let (mut command, mut path) = (root, Vec::new());
    while let Some(word) = words.peek() {
        if let Some(sub) = command
            .subcommands
            .iter()
            .find(|s| s.names.iter().any(|n| n.as_bytes() == *word))
        {
            path.push(sub.name);
            command = sub.command;
            words.next();
            continue;
        }
        if let Some(heading) = command
            .headings
            .iter()
            .find(|h| h.title.as_bytes() == *word)
            && command.heading_help(heading.title).is_some()
        {
            return (command, path, Some(heading.title));
        }
        break;
    }
    (command, path, None)
}

/// The width help wraps to: `COLUMNS` when it is a positive number, so a user
/// or a test can say what to assume; else, with the `terminal-size` feature,
/// the width of the terminal on standard output; else 100.
///
/// Under [`with_env`](crate::with_env) the terminal is not asked: the page
/// depends only on the environment given.
pub fn width() -> usize {
    #[cfg(feature = "std")]
    let columns = crate::env::var("COLUMNS")
        .and_then(|columns| columns.to_str()?.trim().parse().ok())
        .filter(|&columns| columns > 0);
    #[cfg(not(feature = "std"))]
    let columns: Option<usize> = None;
    columns.or_else(terminal_width).unwrap_or(100)
}

#[cfg(feature = "terminal-size")]
fn terminal_width() -> Option<usize> {
    if crate::env::overridden() {
        return None;
    }
    terminal_size::terminal_size()
        .map(|(width, _)| usize::from(width.0))
        .filter(|&width| width > 0)
}

#[cfg(not(feature = "terminal-size"))]
fn terminal_width() -> Option<usize> {
    None
}

/// How help and errors are painted: a [`Palette`] for a terminal of some
/// [`Depth`]. The escapes never count toward a column's width.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Style {
    /// The paint for each kind of text.
    pub palette: Palette,
    /// What the terminal shows; colors deeper than this are mapped down.
    pub depth: Depth,
}

/// A paint resolved for a depth: what the renderer writes with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Ink {
    paint: Paint,
    depth: Depth,
}

impl Ink {
    /// Plain text.
    const NONE: Ink = Ink {
        paint: Paint::NONE,
        depth: Depth::None,
    };
}

impl Style {
    /// Nothing painted: for pipes, files and tests.
    pub const PLAIN: Style = Style::at(Palette::PLAIN, Depth::None);

    /// [`Palette::DEFAULT`] in the 16 basic colors.
    pub const COLORED: Style = Style::at(Palette::DEFAULT, Depth::Ansi16);

    /// [`Palette::CLAP`]: bold and underline in help, color only in errors.
    pub const CLAP: Style = Style::at(Palette::CLAP, Depth::Ansi16);

    /// `palette` on a terminal of `depth`.
    pub const fn at(palette: Palette, depth: Depth) -> Style {
        Style { palette, depth }
    }

    /// [`Theme::DEFAULT`] for standard output, at the depth
    /// [`Depth::detect`] finds.
    #[cfg(feature = "std")]
    pub fn auto() -> Style {
        use std::io::IsTerminal as _;
        Style::themed(&Theme::DEFAULT, std::io::stdout().is_terminal())
    }

    /// [`Style::auto`] for standard error, where errors go.
    #[cfg(feature = "std")]
    pub fn auto_stderr() -> Style {
        use std::io::IsTerminal as _;
        Style::themed(&Theme::DEFAULT, std::io::stderr().is_terminal())
    }

    /// [`Theme::DEFAULT`] for a stream that is (or is not) a terminal.
    #[cfg(feature = "std")]
    pub fn auto_for(is_terminal: bool) -> Style {
        Style::themed(&Theme::DEFAULT, is_terminal)
    }

    /// `theme`'s palette for the depth [`Depth::detect`] finds for a stream
    /// that is (or is not) a terminal. With variables of the program's own,
    /// pass the depth [`Depth::detect_with`] finds to [`Style::at`] instead.
    #[cfg(feature = "std")]
    pub fn themed(theme: &Theme, is_terminal: bool) -> Style {
        let depth = Depth::detect(is_terminal);
        Style::at(theme.palette(depth), depth)
    }

    /// The style with its palette repainted by the user's variable `var`, as
    /// [`Palette::with_env`] reads it: `Style::auto().with_env("PROG_COLORS")`.
    #[cfg(feature = "std")]
    pub fn with_env(self, var: &str) -> Style {
        Style {
            palette: self.palette.with_env(var),
            ..self
        }
    }

    fn ink(self, paint: Paint) -> Ink {
        Ink {
            paint,
            depth: self.depth,
        }
    }

    pub(crate) fn header(self) -> Ink {
        self.ink(self.palette.header)
    }

    pub(crate) fn usage(self) -> Ink {
        self.ink(self.palette.usage.unwrap_or(self.palette.header))
    }

    pub(crate) fn program(self) -> Ink {
        self.ink(self.palette.program)
    }

    pub(crate) fn flag(self) -> Ink {
        self.ink(self.palette.flag)
    }

    pub(crate) fn command(self) -> Ink {
        self.ink(self.palette.command)
    }

    pub(crate) fn dim(self) -> Ink {
        self.ink(self.palette.dim)
    }

    pub(crate) fn code(self) -> Ink {
        self.ink(self.palette.code)
    }

    pub(crate) fn emphasis(self) -> Ink {
        self.ink(self.palette.emphasis)
    }

    pub(crate) fn strong(self) -> Ink {
        self.ink(self.palette.strong)
    }

    pub(crate) fn placeholder(self) -> Ink {
        self.ink(self.palette.placeholder)
    }

    pub(crate) fn error(self) -> Ink {
        self.ink(self.palette.error)
    }

    pub(crate) fn invalid(self) -> Ink {
        self.ink(self.palette.invalid)
    }

    pub(crate) fn valid(self) -> Ink {
        self.ink(self.palette.valid)
    }

    pub(crate) fn env(self) -> Ink {
        self.ink(self.palette.env)
    }

    pub(crate) fn default(self) -> Ink {
        self.ink(self.palette.default)
    }

    pub(crate) fn choice(self) -> Ink {
        self.ink(self.palette.choice)
    }

    /// `text` in `ink`, reset after.
    pub(crate) fn paint(ink: Ink, text: &str) -> String {
        let mut out = String::new();
        push_painted(&mut out, ink, text);
        out
    }
}

/// Append `text` in `ink` (plain if it paints nothing), reset after.
fn push_painted(out: &mut String, ink: Ink, text: &str) {
    ink.paint.write(out, ink.depth, text);
}

/// The terminal columns `c` takes: two for a wide character, none for a
/// combining mark.
#[cfg(feature = "unicode")]
fn columns(c: char) -> usize {
    unicode_width::UnicodeWidthChar::width(c).unwrap_or(0)
}

/// One column a character, without the `unicode` feature's tables.
#[cfg(not(feature = "unicode"))]
fn columns(_: char) -> usize {
    1
}

/// Painted text and how many columns it takes on screen.
#[derive(Default)]
struct Cell {
    text: String,
    width: usize,
}

impl Cell {
    fn push(&mut self, ink: Ink, text: &str) {
        push_painted(&mut self.text, ink, text);
        self.width += text.chars().map(columns).sum::<usize>();
    }

    /// `<NAME>` painted whole, or `[NAME]` with only the name painted: square
    /// brackets say "optional", they are not part of the value.
    fn push_placeholder(&mut self, style: Style, required: bool, name: &str) {
        if required {
            self.push(style.placeholder(), &format!("<{name}>"));
        } else {
            self.push(style.dim(), "[");
            self.push(style.placeholder(), name);
            self.push(style.dim(), "]");
        }
    }
}

/// Render `command`'s help, plain, wrapped to [`width`]. `path` is the command
/// line leading to it (program name, then subcommand names); `long` selects
/// `--help` over `-h`.
pub fn render(command: &Command, path: &[&str], long: bool) -> String {
    render_styled(command, path, long, width(), Style::PLAIN)
}

/// [`render`], wrapped to `width` columns.
pub fn render_width(command: &Command, path: &[&str], long: bool, width: usize) -> String {
    render_styled(command, path, long, width, Style::PLAIN)
}

/// [`render`], wrapped to `width` columns and painted with `style`.
pub fn render_styled(
    command: &Command,
    path: &[&str],
    long: bool,
    width: usize,
    style: Style,
) -> String {
    render_page(command, path, &[], long, width, style, &[])
}

/// [`render_styled`] for a subcommand, which also takes `inherited`: the
/// global flags of the commands above it.
pub(crate) fn render_page(
    command: &Command,
    path: &[&str],
    full_path: &[&str],
    long: bool,
    width: usize,
    style: Style,
    inherited: &[&Item],
) -> String {
    let mut out = String::new();
    let layout = Layout { long, width, style };
    page(&mut out, command, path, full_path, layout, inherited, true);
    // The default subcommand's own page. A flattened page has it already. Its
    // line in the list describes it, unless `--help` has more to say.
    if let Some(sub) = command.default_sub()
        && command.default_subcommand_help
        && !command.flatten_help
    {
        trim_blank_lines(&mut out);
        out.push('\n');
        heading(&mut out, "Default command:", style);
        out.push(' ');
        push_painted(&mut out, style.command(), sub.name);
        out.push('\n');
        // What the long text says beyond its first paragraph, the list's line.
        let long_about = sub.command.long_about;
        let more = long_about
            .strip_prefix(sub.command.about)
            .map_or(long_about, str::trim_start);
        if long && !more.is_empty() && more != sub.about {
            indented(&mut out, more, 2, layout);
        }
        out.push('\n');
        let mut path = path.to_vec();
        path.push(sub.name);
        // What it inherits is this command's, listed above.
        page(&mut out, sub.command, &path, &[], layout, &[], false);
    }
    trim_blank_lines(&mut out);
    out
}

/// The paragraph under the heading `title`, for `help <title>`.
pub(crate) fn render_topic(command: &Command, title: &str, style: Style) -> Option<String> {
    let prose = command.heading_help(title)?;
    let mut out = String::new();
    heading(&mut out, &format!("{title}:"), style);
    out.push('\n');
    indented(
        &mut out,
        prose,
        2,
        Layout {
            long: true,
            width: width(),
            style,
        },
    );
    trim_blank_lines(&mut out);
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

/// End `out` with one newline.
fn trim_blank_lines(out: &mut String) {
    while out.ends_with("\n\n") {
        out.pop();
    }
}

/// What a page is rendered with.
#[derive(Clone, Copy)]
struct Layout {
    long: bool,
    width: usize,
    style: Style,
}

/// One command's page, appended to `out`, from its description on when
/// `described`, else from its usage line.
fn page(
    out: &mut String,
    command: &Command,
    path: &[&str],
    full_path: &[&str],
    layout: Layout,
    inherited: &[&Item],
    described: bool,
) {
    let Layout { long, width, style } = layout;
    let before = if long && !command.before_long_help.is_empty() {
        command.before_long_help
    } else {
        command.before_help
    };
    if described && !before.is_empty() {
        let _ = writeln!(out, "{}\n", wrap_text(&painted_marks(before, style), width));
    }
    let about = if long && !command.long_about.is_empty() {
        command.long_about
    } else {
        command.about
    };
    if described && !about.is_empty() {
        let about = painted_marks(about, style);
        let _ = writeln!(out, "{}\n", wrap_text(&about, width));
    }
    let visible_subs: Vec<&Sub> = command.subcommands.iter().filter(|s| !s.hide).collect();
    let flat = command.flatten_help && !visible_subs.is_empty();
    push_painted(out, style.usage(), "Usage:");
    let mut lines = Vec::new();
    if !flat || !command.subcommand_required {
        lines.extend(usage_lines(command, path, style));
    }
    if flat {
        lines.extend(visible_subs.iter().flat_map(|sub| {
            let mut path = path.to_vec();
            path.push(sub.name);
            usage_lines(sub.command, &path, style)
        }));
    }
    for (n, line) in lines.iter().enumerate() {
        let _ = writeln!(out, "{}{line}", if n == 0 { " " } else { "       " });
    }
    out.push('\n');

    if !flat && !visible_subs.is_empty() {
        let default = command.default_sub().map(|sub| sub.name);
        let rows: Vec<(Cell, String)> = visible_subs
            .iter()
            .map(|s| {
                let mut name = Cell::default();
                name.push(style.command(), s.name);
                for alias in s.aliases {
                    name.push(Ink::NONE, ", ");
                    name.push(style.command(), alias);
                }
                let mut about = painted_marks(s.about, style);
                if default == Some(s.name) {
                    if !about.is_empty() {
                        about.push(' ');
                    }
                    // As the value of a `[default: …]` is.
                    push_painted(&mut about, style.default(), "(default)");
                }
                if s.deprecated.is_some() {
                    if !about.is_empty() {
                        about.push(' ');
                    }
                    // As `(default)` is, beside it.
                    push_painted(&mut about, style.error(), "(deprecated)");
                }
                (name, about)
            })
            .collect();
        // Both pages list a subcommand beside what it is for.
        section(
            out,
            "Commands",
            None,
            &rows,
            Layout {
                long: false,
                ..layout
            },
        );
    }
    if flat {
        flat_commands(out, command, path, layout);
    }

    section(
        out,
        "Arguments",
        None,
        &argument_rows(command, layout),
        layout,
    );

    let visible: Vec<&Item> = command.items.iter().filter(|i| i.listed()).collect();
    let mut headings: Vec<Option<&str>> = vec![None];
    for item in visible.iter().filter(|i| !i.positional) {
        if !headings.contains(&item.heading) {
            headings.push(item.heading);
        }
    }
    let builtin = |short: &str, long_name: &str| {
        let mut cell = Cell::default();
        cell.push(style.flag(), short);
        cell.push(Ink::NONE, ", ");
        cell.push(style.flag(), long_name);
        cell
    };
    for title in headings {
        let mut rows: Vec<(Cell, String)> = visible
            .iter()
            .filter(|i| !i.positional && i.heading == title)
            .map(|i| (flag_spec(i, style), describe(i, long, style)))
            .collect();
        if title.is_none() {
            if command.help_flag {
                // The other spelling, painted as a flag is.
                let what = if long {
                    format!(
                        "Print help (see a summary with '{}')",
                        Style::paint(style.flag(), "-h")
                    )
                } else {
                    format!(
                        "Print help (see more with '{}')",
                        Style::paint(style.flag(), "--help")
                    )
                };
                let cell = if command.help_short {
                    builtin("-h", "--help")
                } else {
                    let mut cell = Cell::default();
                    cell.push(Ink::NONE, "    ");
                    cell.push(style.flag(), "--help");
                    cell
                };
                let what = if command.help_short && !command.brief_help {
                    what
                } else {
                    "Print help".to_owned()
                };
                rows.push((cell, what));
            }
            if command.version.is_some() {
                rows.push((builtin("-V", "--version"), "Print version".into()));
            }
        }
        let prose = title.and_then(|title| command.heading_help(title));
        section(out, title.unwrap_or("Options"), prose, &rows, layout);
    }

    let rows: Vec<(Cell, String)> = inherited
        .iter()
        .map(|i| (flag_spec(i, style), describe(i, long, style)))
        .collect();
    section(out, "Global options", None, &rows, layout);

    environment(out, command, layout);

    examples(out, command, path, full_path, inherited, layout);

    let after = if long && !command.after_long_help.is_empty() {
        command.after_long_help
    } else {
        command.after_help
    };
    if !after.is_empty() {
        let _ = writeln!(out, "{}", wrap_text(&painted_marks(after, style), width));
    }
}

/// `items` as short help lists them, wrapped to [`width`].
pub(crate) fn rows(items: &[&Item], style: Style) -> String {
    let layout = Layout {
        long: false,
        width: width(),
        style,
    };
    let rows: Vec<(Cell, String)> = items
        .iter()
        .map(|item| {
            let cell = if item.positional {
                let mut cell = Cell::default();
                push_item_placeholder(&mut cell, style, item);
                cell
            } else {
                flag_spec(item, style)
            };
            (cell, describe(item, false, style))
        })
        .collect();
    let mut out = String::new();
    list(&mut out, &rows, layout);
    out
}

/// A command's positionals, as the rows of its Arguments section.
fn argument_rows(command: &Command, layout: Layout) -> Vec<(Cell, String)> {
    let shown = command.items.iter().filter(|i| i.positional && !i.hide);
    shown
        .map(|i| {
            let mut cell = Cell::default();
            push_item_placeholder(&mut cell, layout.style, i);
            (cell, describe(i, layout.long, layout.style))
        })
        .collect()
}

/// Each subcommand of a `flatten_help` command under its own command line:
/// what it is, then what it takes, and its own subcommands if it flattens
/// them too.
fn flat_commands(out: &mut String, command: &Command, path: &[&str], layout: Layout) {
    let Layout { long, style, .. } = layout;
    for sub in command.subcommands.iter().filter(|sub| !sub.hide) {
        let mut path = path.to_vec();
        path.push(sub.name);
        heading(out, &format!("{}:", path.join(" ")), style);
        out.push('\n');
        let about = if long && !sub.command.long_about.is_empty() {
            sub.command.long_about
        } else {
            sub.about
        };
        indented(out, about, 2, layout);
        let mut rows = argument_rows(sub.command, layout);
        let flags = sub
            .command
            .items
            .iter()
            .filter(|i| !i.positional && i.listed());
        rows.extend(flags.map(|i| (flag_spec(i, style), describe(i, long, style))));
        if long && !about.is_empty() && !rows.is_empty() {
            out.push('\n');
        }
        list(out, &rows, layout);
        if !long || rows.is_empty() {
            out.push('\n');
        }
        if sub.command.flatten_help {
            flat_commands(out, sub.command, &path, layout);
        }
    }
}

/// The Examples section: each line after `$`, under its header if it has
/// one, and after what it does on the long page.
fn examples(
    out: &mut String,
    command: &Command,
    path: &[&str],
    full_path: &[&str],
    inherited: &[&Item],
    layout: Layout,
) {
    let Layout { long, style, .. } = layout;
    let examples = command.examples;
    if examples.is_empty() {
        return;
    }
    heading(out, "Examples:", style);
    out.push('\n');
    let mut spaced = false;
    for (n, example) in examples.iter().enumerate() {
        let help = Some(example.help).filter(|help| long && !help.is_empty());
        let said = !example.header.is_empty() || help.is_some();
        // A line that is introduced stands apart from its neighbors.
        if n > 0 && (said || spaced) {
            out.push('\n');
        }
        spaced = said;
        if !example.header.is_empty() {
            let _ = writeln!(out, "  {}:", painted_marks(example.header, style));
        }
        if let Some(help) = help {
            indented(out, help, 4, layout);
        }
        out.push_str(if said { "    " } else { "  " });
        push_painted(out, style.dim(), "$");
        out.push(' ');
        push_example_line(
            out,
            example.code,
            command,
            path,
            full_path,
            inherited,
            style,
        );
        out.push('\n');
    }
    out.push('\n');
}

/// An example's line as typed, each word painted by what it is: the program,
/// the subcommands that lead from `path` on, flags, `<NAME>` and `[NAME]`, and
/// a `# comment`. The values of flags, the positionals and what follows `--`
/// or a shell operator stay in the `code` ink. A quoted or escaped space does
/// not end a word, and the spacing is kept. Run as a `multicall` subcommand,
/// a line may start with the program's name instead, and `full_path` follows.
///
/// `winnow_args_spec::words::example_words` reads a line the same way for
/// the pages; `tests/spec_fragments.rs` checks that the two agree.
fn push_example_line(
    out: &mut String,
    line: &str,
    command: &Command,
    path: &[&str],
    full_path: &[&str],
    inherited: &[&Item],
    style: Style,
) {
    let mut command = Some(command);
    let mut ahead = path.get(1..).unwrap_or_default();
    let (mut program, mut flags, mut values) = (true, true, 0usize);
    let mut first = true;
    let mut at = 0;
    for (start, end) in shell_words(line) {
        out.push_str(&line[at..start]);
        at = end;
        let word = &line[start..end];
        let items = || {
            let own = command.map_or(&[][..], |c| c.items).iter();
            own.chain(inherited.iter().copied())
                .filter(|i| !i.positional)
        };
        if word.starts_with('#') {
            push_painted(out, style.dim(), &line[start..]);
            return;
        }
        if word.bytes().all(|b| b"|&;<>()".contains(&b)) {
            push_painted(out, style.dim(), word);
            (command, program, flags, values) = (None, true, true, 0);
            continue;
        }
        let bare = word.strip_suffix("...").unwrap_or(word);
        let placeholder = (bare.starts_with('<') && bare.ends_with('>'))
            || (bare.starts_with('[') && bare.ends_with(']'));
        if placeholder && bare.len() > 2 {
            push_painted(out, style.placeholder(), word);
            values = values.saturating_sub(1);
            continue;
        }
        if program {
            push_painted(out, style.code(), word);
            // `busybox ls -l` on `ls`'s page.
            if first && full_path.first() == Some(&word) {
                ahead = &full_path[1..];
            }
            (program, first) = (false, false);
            continue;
        }
        if values > 0 {
            push_painted(out, style.code(), word);
            values -= 1;
            continue;
        }
        if flags && word == "--" {
            push_painted(out, style.flag(), word);
            (command, flags) = (None, false);
            continue;
        }
        if flags && let Some(taken) = flag_word(word, items()) {
            let name = word.find('=').map_or(word, |eq| &word[..eq]);
            push_painted(out, style.flag(), name);
            if name.len() < word.len() {
                push_painted(out, style.code(), &word[name.len()..]);
            }
            values = taken;
            continue;
        }
        let sub = match ahead.split_first() {
            Some((next, rest)) => (*next == word).then(|| {
                ahead = rest;
                None
            }),
            None => command
                .and_then(|c| c.subcommands.iter().find(|s| s.names.contains(&word)))
                .map(|s| Some(s.command)),
        };
        match sub {
            Some(next) => {
                push_painted(out, style.command(), word);
                if let Some(next) = next {
                    command = Some(next);
                }
            }
            None => {
                push_painted(out, style.code(), word);
                (command, ahead) = (None, &[]);
            }
        }
    }
    out.push_str(&line[at..]);
}

/// The words of a shell line, as byte ranges: a space inside quotes or after
/// `\` is part of its word.
fn shell_words(line: &str) -> Vec<(usize, usize)> {
    let bytes = line.as_bytes();
    let mut words = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let start = at;
        let mut quote = None;
        while at < bytes.len() {
            let byte = bytes[at];
            match quote {
                Some(open) if byte == open => quote = None,
                Some(b'"' | b'`') if byte == b'\\' => at += 1,
                Some(_) => {}
                None if byte.is_ascii_whitespace() => break,
                None if byte == b'\\' => at += 1,
                None if matches!(byte, b'\'' | b'"' | b'`') => quote = Some(byte),
                None => {}
            }
            at += 1;
        }
        words.push((start, at.min(bytes.len())));
    }
    words
}

/// Whether `word` is a flag that one of `items` spells, and if so how many of
/// the next words are its values: none when it takes no value or has it
/// attached (`--jobs=4`, `-j4`). A negative number is not a flag.
fn flag_word<'a>(word: &str, mut items: impl Iterator<Item = &'a Item> + Clone) -> Option<usize> {
    let takes = |item: &Item| {
        if item.value_name.is_some() && !item.optional_value && !item.require_equals {
            item.values.max(1)
        } else {
            0
        }
    };
    if let Some(long) = word.strip_prefix("--") {
        let (name, attached) = long
            .split_once('=')
            .map_or((long, false), |(n, _)| (n, true));
        let item = items.find(|i| {
            i.long == Some(name)
                || i.aliases.contains(&name)
                || i.visible_aliases.contains(&name)
                || i.negate == Some(name)
        })?;
        return Some(if attached || item.negate == Some(name) {
            0
        } else {
            takes(item)
        });
    }
    let (sign, shorts) = word.split_at(word.len().min(1));
    if shorts.is_empty() || shorts.parse::<f64>().is_ok() {
        return None;
    }
    for (i, c) in shorts.char_indices() {
        let item = items.clone().find(|item| match sign {
            "-" => item.short == Some(c) || item.more_shorts.contains(&c),
            "+" => item.plus == Some(c),
            _ => false,
        })?;
        let taken = takes(item);
        if taken > 0 {
            return Some(if i + c.len_utf8() == shorts.len() {
                taken
            } else {
                0
            });
        }
    }
    Some(0)
}

/// `prog [OPTIONS] <A> [B]... [COMMAND]`.
/// The command's own `usage` lines, or the one [`usage`] makes.
fn usage_lines(command: &Command, path: &[&str], style: Style) -> Vec<String> {
    if command.usage.is_empty() {
        vec![usage(command, path, style)]
    } else {
        let lines = command.usage.lines();
        lines.map(|line| painted_usage(line, path, style)).collect()
    }
}

/// A usage line written by hand, painted as a made one is: the program's
/// words, flags, placeholders (`<FILE>`, `OPTIONS`), and brackets, `|` and
/// `...` as frames. Without colour, the text is as written.
fn painted_usage(line: &str, path: &[&str], style: Style) -> String {
    let mut out = String::with_capacity(line.len());
    let mut program = path.iter();
    let mut leading = true;
    let mut at = 0;
    let words = line.split_whitespace().map(|word| {
        let start = word.as_ptr() as usize - line.as_ptr() as usize;
        (start, start + word.len())
    });
    for (start, end) in words {
        out.push_str(&line[at..start]);
        at = end;
        let word = &line[start..end];
        if leading && program.next().is_some_and(|name| *name == word) {
            push_painted(&mut out, style.program(), word);
            continue;
        }
        leading = false;
        let open = word.len() - word.trim_start_matches(['[', '(']).len();
        let close = word.len() - word.trim_end_matches([']', ')', '|', '.']).len();
        let (prefix, rest) = word.split_at(open);
        let (core, suffix) = rest.split_at(rest.len().saturating_sub(close));
        let ink = if core.len() > 1 && core.starts_with('-') {
            style.flag()
        } else if (core.starts_with('<') && core.ends_with('>') && core.len() > 2)
            || (core.len() > 1 && core.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
        {
            style.placeholder()
        } else {
            Ink::NONE
        };
        for (ink, piece) in [(style.dim(), prefix), (ink, core), (style.dim(), suffix)] {
            if !piece.is_empty() {
                push_painted(&mut out, ink, piece);
            }
        }
    }
    out.push_str(&line[at..]);
    out
}

pub(crate) fn usage(command: &Command, path: &[&str], style: Style) -> String {
    let mut line = Style::paint(style.program(), &path.join(" "));
    let mut cell = Cell::default();
    if command.items.iter().any(|i| !i.positional && i.listed()) || command.help_flag {
        cell.push(Ink::NONE, " ");
        cell.push_placeholder(style, false, "OPTIONS");
    }
    for item in command
        .items
        .iter()
        .filter(|i| i.positional && !i.hide && !i.trailing)
    {
        cell.push(Ink::NONE, " ");
        push_item_placeholder(&mut cell, style, item);
    }
    if !command.subcommands.is_empty() {
        cell.push(Ink::NONE, " ");
        cell.push_placeholder(style, command.subcommand_required, "COMMAND");
    }
    line.push_str(&cell.text);
    for item in command
        .items
        .iter()
        .filter(|i| i.positional && !i.hide && i.trailing)
    {
        // The brackets and `--` are typed, so they are painted as literals.
        let mut cell = Cell::default();
        cell.push(Ink::NONE, " ");
        cell.push(style.dim(), "[");
        cell.push(style.flag(), "--");
        cell.push(Ink::NONE, " ");
        push_item_placeholder(&mut cell, style, item);
        cell.push(style.dim(), "]");
        line.push_str(&cell.text);
    }
    line
}

/// A positional's placeholder: `<NAME>` or `[NAME]`, then `...` if repeated.
fn push_item_placeholder(cell: &mut Cell, style: Style, item: &Item) {
    cell.push_placeholder(style, item.required, item.value_name.unwrap_or("VALUE"));
    if item.multiple {
        cell.push(style.dim(), "...");
    }
}

fn flag_spec(item: &Item, style: Style) -> Cell {
    let mut spec = Cell::default();
    // Every spelling: `-l, -L`, `-e, +e`, `+o`, `-v, --verbose`; a long name
    // alone is indented to line up with those after a short one.
    let shorts = item.short.iter().chain(item.more_shorts);
    let mut names: Vec<String> = shorts.map(|s| format!("-{s}")).collect();
    names.extend(item.plus.map(|c| format!("+{c}")));
    if names.is_empty() && item.long.is_some() {
        spec.push(Ink::NONE, "    ");
    }
    names.extend(item.long.map(|l| format!("--{l}")));
    names.extend(item.visible_aliases.iter().map(|name| format!("--{name}")));
    for (i, name) in names.iter().enumerate() {
        if i > 0 {
            spec.push(Ink::NONE, ", ");
        }
        spec.push(style.flag(), name);
    }
    if let Some(no) = item.negate {
        spec.push(Ink::NONE, " / ");
        spec.push(style.flag(), &format!("--{no}"));
    }
    if let Some(value) = item.value_name {
        // `<V>`, `=<V>` when only attached, in brackets when optional, and
        // once a word for `values = N`.
        let more = if item.more_values { "..." } else { "" };
        let value = if item.value_names.is_empty() {
            vec![format!("<{value}>"); item.values.max(1)].join(" ")
        } else {
            let names: Vec<String> = item.value_names.iter().map(|n| format!("<{n}>")).collect();
            names.join(" ")
        } + more;
        let (open, close) = match (item.require_equals, item.optional_value) {
            (true, true) => ("[=", "]"),
            (true, false) => ("=", ""),
            (false, true) => (" [", "]"),
            (false, false) => (" ", ""),
        };
        spec.push(Ink::NONE, open);
        spec.push(style.placeholder(), &value);
        spec.push(Ink::NONE, close);
    }
    // `<V>...` already says the flag takes more words.
    if item.multiple && !item.more_values {
        spec.push(style.dim(), "...");
    }
    spec
}

/// An item's description, then `[env: …]`, `[default: …]` and
/// `[possible values: …]`, each value painted on its own (so a line never
/// breaks inside a painted span).
fn describe(item: &Item, long: bool, style: Style) -> String {
    let help = if long && !item.long_help.is_empty() {
        item.long_help
    } else {
        item.help
    };
    let mut text = painted_marks(help, style);
    let mut add = |extra: String| {
        if !text.is_empty() {
            text.push(if long { '\n' } else { ' ' });
        }
        text.push_str(&extra);
    };
    let label = |label: &str| Style::paint(style.dim(), label);
    let close = || Style::paint(style.dim(), "]");
    if let Some(env) = item.env.filter(|_| !item.no_flag) {
        let env = Style::paint(style.env(), env);
        add(format!("{}{env}{}", label("[env: "), close()));
    }
    if let Some(default) = item.default {
        add(default_note(default, style));
    }
    let helps: Vec<&str> = match item.choice_help {
        Some(help) if long => (0..item.choices.len()).map(help).collect(),
        _ => Vec::new(),
    };
    if !item.choices.is_empty() && !item.hide_choices {
        add(choices_note(item.choices, &helps, item.choices_open, style));
    }
    for block in item
        .admonitions
        .iter()
        .filter(|b| long && !b.text.is_empty())
    {
        let label = match block.kind {
            AdmonitionKind::Warning => Style::paint(style.error(), "Warning:"),
            _ => Style::paint(style.emphasis(), "Note:"),
        };
        add(format!("{label} {}", painted_marks(block.text, style)));
    }
    if long && !item.warning.is_empty() {
        let label = Style::paint(style.error(), "Warning:");
        add(format!("{label} {}", painted_marks(item.warning, style)));
    }
    if let Some(deprecation) = item.deprecated {
        add(deprecated_note(deprecation, long, style));
    }
    text
}

/// The Environment section: the fields read from a variable only, then the
/// documented variables. The fields are inputs, on both pages as options are;
/// a documented variable is on the short page only when `in_short_help`, and
/// one a field already lists under its name is not listed twice. Out of line:
/// inlined into [`page`], it made every page slower, with variables or without.
#[inline(never)]
fn environment(out: &mut String, command: &Command, layout: Layout) {
    let Layout { long, style, .. } = layout;
    let fields: Vec<&Item> = command
        .items
        .iter()
        .filter(|i| i.no_flag && !i.hide)
        .collect();
    let mut rows: Vec<(Cell, String)> = fields
        .iter()
        .filter_map(|i| Some((variable(i.env?, style), describe(i, long, style))))
        .collect();
    let documented = command.env_vars.iter().filter(|e| {
        !e.hide && (long || e.in_short_help) && !fields.iter().any(|f| f.env == Some(e.name))
    });
    rows.extend(documented.map(|e| (variable(e.name, style), describe_env(e, long, style))));
    section(out, "Environment", None, &rows, layout);
}

/// A variable's name, as the Environment section shows it.
fn variable(name: &str, style: Style) -> Cell {
    let mut cell = Cell::default();
    cell.push(style.env(), name);
    cell
}

/// A variable's description: what it is for, its default note, the values
/// it takes and its deprecation. Nothing is read, so the values are always
/// possible ones, never suggested.
fn describe_env(env: &EnvVar, long: bool, style: Style) -> String {
    let help = if long && !env.long_help.is_empty() {
        env.long_help
    } else {
        env.help
    };
    let mut text = painted_marks(help, style);
    let mut add = |extra: String| {
        if !text.is_empty() {
            text.push(if long { '\n' } else { ' ' });
        }
        text.push_str(&extra);
    };
    if !env.default_note.is_empty() {
        add(default_note(env.default_note, style));
    }
    let helps: Vec<&str> = if long {
        let helps = env
            .choice_help
            .iter()
            .copied()
            .chain(core::iter::repeat(""));
        helps.take(env.choices.len()).collect()
    } else {
        Vec::new()
    };
    if !env.choices.is_empty() && !env.hide_choices {
        add(choices_note(env.choices, &helps, false, style));
    }
    if let Some(deprecation) = env.deprecated {
        add(deprecated_note(deprecation, long, style));
    }
    text
}

/// `[default: …]`, the value painted on its own.
fn default_note(default: &str, style: Style) -> String {
    let default = Style::paint(style.default(), default);
    let (open, close) = (
        Style::paint(style.dim(), "[default: "),
        Style::paint(style.dim(), "]"),
    );
    format!("{open}{default}{close}")
}

/// The values a flag or a variable takes: one a line with what each means
/// when one of `helps` says something, as clap's long help has them, else
/// `[possible values: …]`. `open` choices are suggested, not possible.
fn choices_note(choices: &[&str], helps: &[&str], open: bool, style: Style) -> String {
    let label = |label: &str| Style::paint(style.dim(), label);
    let (long_label, short_label) = if open {
        ("Suggested values:", "[suggested values: ")
    } else {
        ("Possible values:", "[possible values: ")
    };
    if helps.iter().any(|help| !help.is_empty()) {
        let mut list = format!("\n{}", label(long_label));
        for (choice, help) in choices.iter().zip(helps) {
            let name = Style::paint(style.choice(), choice);
            list.push_str(&format!("\n- {name}"));
            if !help.is_empty() {
                list.push_str(&format!(": {}", painted_marks(help, style)));
            }
        }
        return list;
    }
    let choices: Vec<String> = choices
        .iter()
        .map(|c| Style::paint(style.choice(), c))
        .collect();
    format!("{}{}{}", label(short_label), choices.join(", "), label("]"))
}

/// `[deprecated]`, and in the long help why and until when: `Deprecated:
/// use --new. Removed at 2.0.`
fn deprecated_note(deprecation: &crate::warn::Deprecation, long: bool, style: Style) -> String {
    if !long {
        return Style::paint(style.error(), "[deprecated]");
    }
    let mut note = Style::paint(style.error(), "Deprecated");
    let message = painted_marks(deprecation.message, style);
    if message.is_empty() {
        note.push('.');
    } else {
        note.push_str(&format!(": {message}"));
    }
    if let Some(at) = deprecation.remove_at {
        if !message.is_empty() && !message.ends_with(['.', '!', '?']) {
            note.push('.');
        }
        note.push_str(&format!(" Removed at {at}."));
    }
    note
}

/// A heading: painted as one, and a marked span of it as both a heading and
/// what its marks say, in the heading's color. `*shown*` in a bold heading is
/// bold and italic.
fn heading(out: &mut String, title: &str, style: Style) {
    let header = style.header();
    let inks = [style.code(), style.emphasis(), style.strong()];
    if style.depth == Depth::None {
        push_painted(out, header, title);
        return;
    }
    each_mark(title, inks, |ink, piece| {
        let Some(ink) = ink else {
            push_painted(out, header, piece);
            return;
        };
        let both = Paint {
            fg: header.paint.fg.or(ink.paint.fg),
            bold: header.paint.bold || ink.paint.bold,
            dim: header.paint.dim || ink.paint.dim,
            italic: header.paint.italic || ink.paint.italic,
            underline: header.paint.underline || ink.paint.underline,
        };
        push_painted(out, style.ink(both), piece);
    });
}

/// `text` with each `` `quoted` ``, `*emphasized*` and `**strong**` span
/// painted. A quoted span keeps its backticks, which say what to type; the
/// stars go, since the paint says what they did. Where nothing is painted
/// the text is as written.
/// Each word of a span is painted on its own, so wrapping never breaks inside
/// a painted run; a mark with no pair on its line is left alone.
fn painted_marks(text: &str, style: Style) -> String {
    let inks = [style.code(), style.emphasis(), style.strong()];
    if style.depth == Depth::None
        || inks.iter().all(|ink| ink.paint == Paint::NONE)
        || !text.contains(['`', '*'])
    {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len() + 16);
    for (n, line) in text.split('\n').enumerate() {
        if n > 0 {
            out.push('\n');
        }
        // Indented as a Markdown code block: an example, whose marks are text.
        if line.starts_with("    ") || line.starts_with('\t') {
            out.push_str(line);
            continue;
        }
        each_mark(line, inks, |ink, piece| {
            let Some(ink) = ink else {
                out.push_str(piece);
                return;
            };
            for (i, word) in piece.split(' ').enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                let painted = word.trim_end_matches(char::is_whitespace);
                if !painted.is_empty() {
                    push_painted(&mut out, ink, painted);
                }
                out.push_str(&word[painted.len()..]);
            }
        });
    }
    out
}

/// Call `each` with every run of plain text and every marked span of `line`.
fn each_mark<'i>(mut line: &'i str, inks: [Ink; 3], mut each: impl FnMut(Option<Ink>, &'i str)) {
    let mut plain = line;
    let mut span = span(inks, plain);
    while !line.is_empty() {
        let at = line;
        if line.starts_with(['*', '`']) {
            if let Ok((ink, body)) = span.parse_next(&mut line) {
                if at.len() < plain.len() {
                    each(None, &plain[..plain.len() - at.len()]);
                }
                each(Some(ink), body);
                plain = line;
                continue;
            }
            line = at;
        }
        let _ = skip.parse_next(&mut line);
    }
    if !plain.is_empty() {
        each(None, plain);
    }
}
/// Text up to the next ASCII mark, found by byte.
fn text<'i>(input: &mut &'i str) -> Result<&'i str, ()> {
    let len = input.bytes().position(|b| matches!(b, b'*' | b'`'));
    let (text, rest) = input.split_at(len.unwrap_or(input.len()));
    *input = rest;
    if text.is_empty() { Err(()) } else { Ok(text) }
}
/// One token that opens no span: text up to a mark, with the stars touching
/// it if it ends in a letter, digit or `\\`, or marks that opened nothing.
fn skip(input: &mut &str) -> Result<(), ()> {
    let word = |c: char| c.is_alphanumeric() || c == '\\';
    if let Ok(text) = text.parse_next(input) {
        if text.ends_with(word) {
            let _: Result<&str, ()> = take_while(0.., '*').parse_next(input);
        }
    } else {
        let run: Result<&str, ()> = take_while(1.., '*').parse_next(input);
        if run.is_err() {
            let _: Result<char, ()> = any.parse_next(input);
        }
    }
    Ok(())
}

/// A quoted span, which keeps its backticks, or what `**` or `*` enclose.
fn span(
    [code, emphasis, strong]: [Ink; 3],
    plain: &str,
) -> impl Parser<&str, (Ink, &str), ()> + '_ {
    dispatch! { peek(any);
        '`' => quoted.map(move |text| (code, text)),
        '*' => alt((starred("**", strong, plain), starred("*", emphasis, plain))),
        _ => fail,
    }
}

/// A star opens a span only after a boundary: shell globs and quoted ones
/// (`--include=*.rs`, `src/**/*.rs`, `'*.toml'`) are text, not markup.
fn can_open(before: Option<char>) -> bool {
    before.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | '[' | '{' | '<' | '"'))
}

/// A star closes a span only after a word and before a boundary; a slash
/// after it starts a path, so `*/` is text too.
fn can_close(after: Option<char>) -> bool {
    after.is_none_or(|c| {
        c.is_whitespace()
            || matches!(
                c,
                '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']' | '}' | '>' | '"' | '\'' | '-'
            )
    })
}
fn quoted<'i>(input: &mut &'i str) -> Result<&'i str, ()> {
    ("`", take_until(0.., "`"), "`").take().parse_next(input)
}
/// Stars before a non-space, up to the next run of as many, which must follow
/// a non-space and precede no word. Stars whose ink paints nothing mark no span.
fn starred<'i>(
    mark: &'static str,
    ink: Ink,
    plain: &'i str,
) -> impl Parser<&'i str, (Ink, &'i str), ()> {
    let opens = move |input: &mut &'i str| -> Result<(), ()> {
        let before = plain[..plain.len() - input.len()].chars().next_back();
        if can_open(before) { Ok(()) } else { Err(()) }
    };
    let closes = |input: &mut &'i str| -> Result<(), ()> {
        if can_close(input.chars().next()) {
            Ok(())
        } else {
            Err(())
        }
    };
    let inner = repeat::<_, _, (), _, _>(
        1..,
        dispatch! { peek(any);
            '`' => alt((quoted.void(), any.void())),
            '*' => take_while(1.., '*').verify(move |run: &str| run.len() != mark.len()).void(),
            _ => text.void(),
        },
    )
    .take()
    .verify(|text: &str| !text.ends_with(|c: char| c.is_whitespace() || c == '\\'));
    delimited(
        (
            opens,
            mark,
            peek(none_of(|c: char| c.is_whitespace() || c == '*')),
        ),
        inner,
        (mark, closes),
    )
    .verify(move |_: &str| ink.paint != Paint::NONE)
    .map(move |text| (ink, text))
}
/// A titled two-column list, after what `--help` says under the title.
fn section(
    out: &mut String,
    title: &str,
    prose: Option<&str>,
    rows: &[(Cell, String)],
    layout: Layout,
) {
    if rows.is_empty() {
        return;
    }
    heading(out, &format!("{title}:"), layout.style);
    out.push('\n');
    if let Some(prose) = prose.filter(|_| layout.long) {
        indented(out, prose, 2, layout);
        out.push('\n');
    }
    list(out, rows, layout);
    if !layout.long {
        out.push('\n');
    }
}

/// A two-column list; long help puts each description under its item.
///
/// Descriptions wrap to the width. The column is at most two fifths of the
/// page, so one long spelling does not squeeze every
/// description; an item wider than that has its description on the next line.
fn list(out: &mut String, rows: &[(Cell, String)], layout: Layout) {
    let Layout { long, width, .. } = layout;
    let longest = rows.iter().map(|(left, _)| left.width).max().unwrap_or(0);
    let available = width.saturating_sub(4);
    let column = longest.min(available / 5 * 2 + available % 5 * 2 / 5);
    // Where descriptions start, and how much room they get (never too little to read).
    let (indent, room) = if long {
        (10, width.saturating_sub(10).max(20))
    } else {
        (column + 4, width.saturating_sub(column + 4).max(20))
    };
    for (left, right) in rows {
        let beside = !long && !right.is_empty() && left.width <= column;
        out.push_str("  ");
        out.push_str(&left.text);
        if beside {
            // Padded by what shows, not by the escapes' bytes.
            let _ = write!(out, "{:pad$}  ", "", pad = column - left.width);
        } else {
            out.push('\n');
        }
        let mut first = beside;
        for line in right.lines() {
            if line.is_empty() {
                out.push('\n');
                continue;
            }
            for piece in Wrap::new(line, room) {
                if !first {
                    let _ = write!(out, "{:indent$}", "");
                }
                first = false;
                out.push_str(piece);
                out.push('\n');
            }
        }
        if long {
            // A blank line between items.
            out.push('\n');
        }
    }
}

/// `text` painted and wrapped, each line after `indent` spaces; a blank line
/// between two paragraphs stays empty.
fn indented(out: &mut String, text: &str, indent: usize, layout: Layout) {
    let text = painted_marks(text, layout.style);
    let room = layout.width.saturating_sub(indent).max(20);
    for line in text.lines() {
        if line.trim().is_empty() {
            out.push('\n');
        }
        for piece in Wrap::new(line, room) {
            let _ = writeln!(out, "{:indent$}{piece}", "");
        }
    }
}

/// Each line of `text` wrapped to `width`, blank lines kept.
fn wrap_text(text: &str, width: usize) -> String {
    let mut out = String::with_capacity(text.len() + text.len() / width.max(1));
    for (i, line) in text.lines().enumerate() {
        if i > 0 {
            out.push('\n');
        }
        // A `- ` item of a list goes on under its text, not under the dash.
        let hang = if line.starts_with("- ") { "  " } else { "" };
        let mut pieces = Wrap::new(line, width.max(20));
        if let Some(first) = pieces.next() {
            out.push_str(first);
        }
        pieces.width = pieces.width.saturating_sub(hang.len()).max(20);
        for piece in pieces {
            out.push('\n');
            out.push_str(hang);
            out.push_str(piece);
        }
    }
    out
}

/// The pieces of `line` broken at spaces into at most `width` columns; a
/// word wider than that stands alone. Leading indentation stays on the first
/// piece. Borrowed slices, so a line that fits costs one scan.
struct Wrap<'a> {
    rest: &'a str,
    width: usize,
}

impl<'a> Wrap<'a> {
    fn new(line: &'a str, width: usize) -> Self {
        Wrap {
            rest: line.trim_end(),
            width,
        }
    }
}

impl<'a> Iterator for Wrap<'a> {
    type Item = &'a str;

    fn next(&mut self) -> Option<&'a str> {
        if self.rest.is_empty() {
            return None;
        }
        // The byte after the last character that fits, and the last space before it.
        let (mut end, mut space, mut count, mut text) = (self.rest.len(), None, 0, false);
        let mut escape = false;
        for (at, c) in self.rest.char_indices() {
            // SGR sequences (`ESC [ … m`) take no columns.
            if escape {
                escape = c != 'm';
                continue;
            }
            if c == '\u{1b}' {
                escape = true;
                continue;
            }
            let width = columns(c);
            if count + width > self.width {
                end = at;
                break;
            }
            // Spaces before the first word are indentation, not a place to break.
            if c != ' ' {
                text = true;
            } else if text {
                space = Some(at);
            }
            count += width;
        }
        let cut = match (end == self.rest.len(), space) {
            (true, _) => end,
            // The next character is a space: break right there.
            (false, _) if self.rest[end..].starts_with(' ') => end,
            (false, Some(at)) => at,
            // One long word: up to its end.
            (false, None) => self.rest[end..]
                .find(' ')
                .map_or(self.rest.len(), |at| end + at),
        };
        let piece = self.rest[..cut].trim_end();
        self.rest = self.rest[cut..].trim_start();
        Some(piece)
    }
}

#[cfg(test)]
mod tests {
    use super::Wrap;

    fn wrap(line: &str, width: usize) -> Vec<&str> {
        Wrap::new(line, width).collect()
    }

    #[test]
    fn pieces_break_at_spaces_within_the_width() {
        assert_eq!(wrap("aa bb cc", 5), ["aa bb", "cc"]);
        assert_eq!(wrap("aa bb", 5), ["aa bb"]);
        assert_eq!(wrap("aa  bb   cc", 6), ["aa  bb", "cc"]);
    }

    #[test]
    fn an_item_of_a_list_goes_on_under_its_text() {
        let text = "- fast: as fast as it goes, and no faster\n- slow";
        let wrapped = super::wrap_text(text, 20);
        assert_eq!(
            wrapped,
            "- fast: as fast as\n  it goes, and no\n  faster\n- slow"
        );
    }

    #[test]
    fn a_long_word_stands_alone() {
        assert_eq!(wrap("a verylongword b", 5), ["a", "verylongword", "b"]);
    }

    #[test]
    fn indentation_stays_on_the_first_piece() {
        assert_eq!(wrap("    $ mise use node", 12), ["    $ mise", "use node"]);
    }

    #[test]
    fn escapes_take_no_columns() {
        let green = |s: &str| format!("\u{1b}[32m{s}\u{1b}[0m");
        let line = format!("[possible values: {}, {}]", green("auto"), green("never"));
        let pieces = wrap(&line, 24);
        assert_eq!(
            pieces,
            [
                format!("[possible values: {},", green("auto")),
                format!("{}]", green("never"))
            ]
        );
    }

    #[test]
    fn width_counts_characters() {
        assert_eq!(wrap("éé éé éé", 5), ["éé éé", "éé"]);
    }
}
