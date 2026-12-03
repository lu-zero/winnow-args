#![doc = include_str!("../README.md")]

use std::collections::BTreeMap;
use std::collections::HashSet;
use std::fmt;
use std::fs;
use std::path::Path;
use std::sync::LazyLock;

use toml::Table;
use toml::Value;

pub mod marks;
pub mod words;

/// A failure while reading or stitching fragments, or naming their pages.
#[derive(Debug)]
pub struct Error {
    message: String,
}

impl Error {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for Error {}

/// One command after its flattens and subcommands have been followed.
///
/// Fields are added as the derive documents more: a value built by hand ends
/// in `..Default::default()`, and so keeps compiling when one is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Command {
    /// Program or subcommand word. Empty when the fragment gave none.
    pub name: String,
    /// First paragraph of the description.
    pub about: String,
    /// The whole description.
    pub long_about: String,
    /// Text after the lists.
    pub after_help: String,
    /// Longer text after the lists.
    pub after_long_help: String,
    /// Text before the description.
    pub before_help: String,
    /// Longer text before the description.
    pub before_long_help: String,
    /// Usage lines, as written, in place of the made one. Empty when none.
    pub usage: String,
    /// Flags and positionals, in the stitched order.
    pub items: Vec<Item>,
    /// Subcommands, in the stitched order.
    pub subcommands: Vec<Sub>,
    /// A subcommand word is required.
    pub subcommand_required: bool,
    /// `--help` is supplied.
    pub help_flag: bool,
    /// The supplied help flag also has `-h`.
    pub help_short: bool,
    /// `--help` prints the short page, as `-h` does.
    pub brief_help: bool,
    /// A long name may also be spelled with one dash.
    pub long_only: bool,
    /// Unknown flag-like words are positional values.
    pub unknown_flags_value: bool,
    /// Text of `-V`/`--version`, when those flags are supplied.
    pub package_version: Option<String>,
    /// Who wrote it, `:` between several authors, as Cargo has them.
    pub author: Option<String>,
    /// The subcommand a line that names none runs.
    pub default_subcommand: Option<String>,
    /// Command lines to try.
    pub examples: Vec<Example>,
    /// What is said under a heading, before its entries: the command's own,
    /// then those of what it flattens.
    pub headings: Vec<Heading>,
    /// The audience this command is for, as the program names it.
    pub surface: Option<String>,
    /// Conditions under which the command is available.
    pub available_if: Vec<String>,
    /// What running it does to what it works on.
    pub effect: Option<Effect>,
    /// The forms its output takes.
    pub outputs: Vec<Output>,
    /// What each exit status means.
    pub exit_codes: Vec<ExitCode>,
    /// A word that names no subcommand is an external one (`#[arg(external)]`).
    pub external_subcommands: bool,
    /// Run under a subcommand's name, the program is that subcommand.
    pub multicall: bool,
    /// Environment variables the command documents but no flag reads.
    pub env_vars: Vec<EnvVar>,
}

/// A command line to try.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Example {
    /// The line, as typed.
    pub code: String,
    /// What it is an example of. Empty for none.
    pub header: String,
    /// What it does. Empty for none.
    pub help: String,
}

/// What a section of a page says before its entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Heading {
    /// The heading, as an item's `heading` spells it.
    pub title: String,
    /// The paragraph under it.
    pub help: String,
}

/// An environment variable a command documents but no flag reads.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EnvVar {
    /// Its name, as the environment spells it.
    pub name: String,
    /// What it is for, in short help.
    pub help: String,
    /// What it is for, in the long help, when longer.
    pub long_help: String,
    /// The text the pages show for its default, when the program documents one.
    pub default_note: String,
    /// Why, and until when, it is deprecated.
    pub deprecated: Option<Deprecated>,
    /// Left out of the list.
    pub hide: bool,
    /// Listed by the short page too, not only by `--help`.
    pub in_short_help: bool,
    /// The values it takes, shown in the pages.
    pub choices: Vec<String>,
    /// What each choice means, parallel to `choices`; empty when none says.
    pub choice_help: Vec<String>,
    /// The choices are left out of the pages.
    pub hide_choices: bool,
}

impl EnvVar {
    /// Description used on a long page: the long text, or the short one.
    pub fn prose(&self) -> &str {
        if self.long_help.is_empty() {
            &self.help
        } else {
            &self.long_help
        }
    }

    /// The choices with what each means, `(name, help)`, for a page to list
    /// one a line: when they are shown and one of them says something.
    /// [`description`](Self::description) then leaves them out.
    pub fn listed_choices(&self) -> Option<Vec<(&str, &str)>> {
        let said = self.choice_help.iter().any(|help| !help.is_empty());
        (said && !self.hide_choices).then(|| {
            let help = self.choice_help.iter().map(String::as_str);
            let names = self.choices.iter().map(String::as_str);
            names.zip(help.chain(std::iter::repeat(""))).collect()
        })
    }

    /// [`prose`](Self::prose) plus the notes the pages append.
    pub fn description(&self) -> String {
        let mut text = self.prose().to_owned();
        if !self.default_note.is_empty() {
            append_note(&mut text, &format!("[default: {}]", self.default_note));
        }
        if self.listed_choices().is_none() && !self.choices.is_empty() && !self.hide_choices {
            append_note(
                &mut text,
                &format!("[possible values: {}]", self.choices.join(", ")),
            );
        }
        if let Some(deprecated) = &self.deprecated {
            append_note(&mut text, &deprecated.note());
        }
        text
    }
}

/// What an [`Admonition`] says it is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum AdmonitionKind {
    /// What to know.
    Note,
    /// What to know before using it.
    Warning,
}

impl AdmonitionKind {
    /// The label a page puts before the text.
    pub fn label(self) -> &'static str {
        match self {
            AdmonitionKind::Note => "Note",
            AdmonitionKind::Warning => "Warning",
        }
    }
}

/// A `note` or `warning` on a flag or positional.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Admonition {
    /// Which label it has.
    pub kind: AdmonitionKind,
    /// What it says.
    pub text: String,
}

/// What a command, or a flag, does to what it works on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum Effect {
    /// It only reads.
    Read,
    /// It changes state.
    Write,
    /// It may delete, or overwrite what cannot be brought back.
    Destructive,
}

impl Effect {
    /// The effect a fragment spells `name`.
    fn named(name: &str) -> Result<Self, Error> {
        match name {
            "read" => Ok(Effect::Read),
            "write" => Ok(Effect::Write),
            "destructive" => Ok(Effect::Destructive),
            other => Err(Error::new(format!("unknown effect `{other}`"))),
        }
    }

    /// The effect as a page says it.
    pub fn label(self) -> &'static str {
        match self {
            Effect::Read => "read-only",
            Effect::Write => "modifies state",
            Effect::Destructive => "destructive (may delete or irreversibly overwrite)",
        }
    }
}

/// A form a command's output takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Output {
    /// Its name, as the flag that selects it spells it.
    pub name: String,
    /// The one written when none is asked for.
    pub default: bool,
    /// How documents are delimited: `json`, `jsonl`. Empty for plain text.
    pub framing: String,
    /// What it is. Empty for none.
    pub help: String,
}

/// An exit status and what it means.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExitCode {
    /// The status.
    pub code: u8,
    /// What it means.
    pub help: String,
}

/// A subcommand entry on its parent's page.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sub {
    /// The word that selects it.
    pub name: String,
    /// Other words, shown beside the name.
    pub aliases: Vec<String>,
    /// Words that select it too, and are not shown.
    pub hidden_aliases: Vec<String>,
    /// The one-line description on the parent page.
    pub about: String,
    /// Left out of the rendered pages.
    pub hide: bool,
    /// Why, and until when, it is deprecated.
    pub deprecated: Option<Deprecated>,
    /// The command itself.
    pub command: Command,
}

/// Why a flag, a positional or a subcommand is deprecated, and when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Deprecated {
    /// The author's reason; empty when none is given.
    pub message: String,
    /// The release warnings start at.
    pub warn_at: Option<String>,
    /// The release it goes away in.
    pub remove_at: Option<String>,
}

impl Deprecated {
    /// What a page says of it, as the long help does: `Deprecated: use
    /// --new. Removed at 2.0.`
    pub fn note(&self) -> String {
        let mut note = String::from("Deprecated");
        if self.message.is_empty() {
            note.push('.');
        } else {
            note.push_str(&format!(": {}", self.message));
        }
        if let Some(at) = &self.remove_at {
            if !self.message.is_empty() && !self.message.ends_with(['.', '!', '?']) {
                note.push('.');
            }
            note.push_str(&format!(" Removed at {at}."));
        }
        note
    }
}

/// A flag or positional.
///
/// A value built by hand ends in `..Default::default()`, as a [`Command`]
/// does.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Item {
    /// `-c`.
    pub short: Option<char>,
    /// Further short letters.
    pub more_shorts: Vec<char>,
    /// `+c`.
    pub plus: Option<char>,
    /// `--name`.
    pub long: Option<String>,
    /// Further long names. Help does not show them, and neither do the pages.
    pub aliases: Vec<String>,
    /// Further long names, shown beside the long name.
    pub visible_aliases: Vec<String>,
    /// `--no-name`, the spelling that sets the flag false.
    pub negate: Option<String>,
    /// Placeholder, without brackets.
    pub value_name: Option<String>,
    /// First paragraph of the description.
    pub help: String,
    /// The whole description.
    pub long_help: String,
    /// Grouping heading. Empty means the ordinary Options or Arguments list.
    pub heading: Option<String>,
    /// Left out of the rendered pages.
    pub hide: bool,
    /// A positional word rather than a flag.
    pub positional: bool,
    /// The invocation must supply it.
    pub required: bool,
    /// It repeats.
    pub multiple: bool,
    /// Only words after `--` fill it.
    pub trailing: bool,
    /// Shown default.
    pub default: Option<String>,
    /// Environment variable.
    pub env: Option<String>,
    /// The only values accepted, unless `choices_open`.
    pub choices: Vec<String>,
    /// What each of `choices` means, in their order; empty when none is said.
    pub choice_help: Vec<String>,
    /// The pages leave the choices out.
    pub hide_choices: bool,
    /// The choices are suggestions: any other value is accepted.
    pub choices_open: bool,
    /// More environment variables after `env`, read in order.
    pub env_fallback: Vec<String>,
    /// Old names of `env`, read last.
    pub deprecated_env: Vec<String>,
    /// Why, and until when, it is deprecated.
    pub deprecated: Option<Deprecated>,
    /// Read from [`env`](Item::env) only: no word sets it, and the pages list
    /// it under the environment rather than among the options.
    pub no_flag: bool,
    /// The value must be attached (`--name=value`).
    pub require_equals: bool,
    /// Also accepted on subcommands of this command.
    pub global: bool,
    /// A bare flag is a value (`--name` and `--name=value`).
    pub optional_value: bool,
    /// How many words one occurrence takes; absent means 1. A written `0` is
    /// rejected when the fragment is read; a hand-written item with 0 still
    /// renders as one value.
    pub values: usize,
    /// A placeholder for each of `values`, in place of the value name
    /// repeated. Empty when there are none.
    pub value_names: Vec<String>,
    /// Further words are accepted while they are not flag-like.
    pub more_values: bool,
    /// Under `long_only`, this long name refuses a one-dash spelling.
    pub two_dashes: bool,
    /// A short letter takes the rest of its word.
    pub prefix: bool,
    /// Flags stop once this positional has a value.
    pub stop_flags: bool,
    /// Its notes and warnings, in the order they were given.
    pub admonitions: Vec<Admonition>,
    /// What to know before using it, after the `admonitions`. Empty for none.
    pub warning: String,
    /// What giving it does to what the command works on.
    pub effect: Option<Effect>,
    /// The audience this flag or positional is for.
    pub surface: Option<String>,
    /// Conditions under which it is available.
    pub available_if: Vec<String>,
    /// The flags of a `-z` keyword vocabulary.
    pub vocabulary: Option<Box<Command>>,
}

/// Visible flags and positionals in the order help lists them.
#[derive(Debug)]
pub struct Grouped<'a> {
    /// Positionals.
    pub arguments: Vec<&'a Item>,
    /// Flags with no heading of their own.
    pub options: Vec<&'a Item>,
    /// Custom headings, in the order they first appear.
    pub headings: Vec<(&'a str, Vec<&'a Item>)>,
}

/// One command in a walk of the tree, with the global flags of its parents.
#[derive(Debug)]
#[non_exhaustive]
pub struct Page<'a> {
    /// Program name, then each subcommand word. A `multicall` program's
    /// commands are programs of their own: their paths start at their name.
    pub path: Vec<String>,
    /// For a `multicall` program's command, the path from the program's
    /// name, which runs it too: `busybox ls` for `ls`. Empty otherwise.
    pub full_path: Vec<String>,
    /// The command this page documents.
    pub command: &'a Command,
    /// Global flags inherited from parents, in the order they were declared.
    pub globals: Vec<&'a Item>,
    /// Why, and until when, the command is deprecated, as its parent says.
    pub deprecated: Option<&'a Deprecated>,
}

/// Fragments loaded from a directory or from strings, by crate.
#[derive(Debug, Default)]
pub struct Catalog {
    /// Fragments given without a crate are under `""`.
    crates: BTreeMap<String, Vec<Entry>>,
}

/// One type: the name it is filed under, and the source file it is in.
#[derive(Debug)]
struct Entry {
    ident: String,
    /// From the package's directory, `/` between its parts. Empty for a
    /// fragment written by hand that does not say.
    file: String,
    /// The modules the type is in: those of its file, then those written in
    /// the file around it. Empty when the fragment gives neither.
    modules: Vec<String>,
    fragment: Fragment,
}

/// A fragment found, and its crate.
type Found<'a> = (&'a str, &'a Entry);

/// Where a name is read: the crate and the source file of the type that
/// holds it. Both are empty for a name given from outside.
#[derive(Clone, Copy)]
struct At<'a> {
    krate: &'a str,
    file: &'a str,
}

const OUTSIDE: At<'static> = At {
    krate: "",
    file: "",
};

#[derive(Debug)]
enum Fragment {
    Args(Box<ArgsFrag>),
    Subcommands(SubsFrag),
    Occurrence(Vec<ItemDraft>),
    /// An `ArgGroup` enum's members, spliced into the holding command's page.
    Group(Vec<ItemDraft>),
    /// A value enum's choices, and what each means (empty when none says).
    Choices(Vec<String>, Vec<String>),
}

#[derive(Debug)]
struct ArgsFrag {
    name: String,
    about: String,
    long_about: String,
    after_help: String,
    after_long_help: String,
    before_help: String,
    before_long_help: String,
    usage: String,
    items: Vec<ItemDraft>,
    flatten: Vec<String>,
    /// A group's name, filed under `ArgGroup`; its members go last, as in help.
    groups: Vec<String>,
    sequence: Option<String>,
    subcommand: Option<String>,
    subcommand_required: bool,
    help_flag: bool,
    help_short: bool,
    brief_help: bool,
    long_only: bool,
    unknown_flags_value: bool,
    multicall: bool,
    package_version: Option<String>,
    author: Option<String>,
    default_subcommand: Option<String>,
    examples: Vec<Example>,
    headings: Vec<Heading>,
    surface: Option<String>,
    available_if: Vec<String>,
    effect: Option<Effect>,
    outputs: Vec<Output>,
    exit_codes: Vec<ExitCode>,
    env_vars: Vec<EnvVar>,
}

#[derive(Debug)]
struct SubsFrag {
    about: String,
    long_about: String,
    variants: Vec<VariantFrag>,
    external: bool,
    multicall: bool,
}

#[derive(Debug)]
struct VariantFrag {
    name: String,
    aliases: Vec<String>,
    hidden_aliases: Vec<String>,
    about: String,
    long_about: String,
    hide: bool,
    surface: Option<String>,
    available_if: Vec<String>,
    ty: Option<String>,
    deprecated: Option<Deprecated>,
}

#[derive(Debug)]
struct ItemDraft {
    item: Item,
    choices_ty: Option<String>,
    keywords: Option<String>,
}

impl Catalog {
    /// Every `*.toml` file under `dir`. A subdirectory is a crate, as the
    /// derive writes one, and a file directly in `dir` has none. A fragment
    /// says which source file its type is in; the directories below a crate's
    /// only keep two of one name apart.
    pub fn load(dir: &Path) -> Result<Self, Error> {
        let mut files = Vec::new();
        collect(dir, &mut files)?;
        files.sort();
        let mut catalog = Self::default();
        for path in files {
            let text = fs::read_to_string(&path)
                .map_err(|error| Error::new(format!("reading {}: {error}", path.display())))?;
            let mut inside = path.strip_prefix(dir).unwrap_or(&path).components();
            let krate = match (inside.next(), inside.next()) {
                (Some(first), Some(_)) => first.as_os_str().to_string_lossy().into_owned(),
                _ => String::new(),
            };
            catalog.insert(&krate, &path.display().to_string(), &text)?;
        }
        Ok(catalog)
    }

    /// Fragments already in memory, of no crate. `name` is only used in errors.
    pub fn from_pairs<N, T>(pairs: impl IntoIterator<Item = (N, T)>) -> Result<Self, Error>
    where
        N: AsRef<str>,
        T: AsRef<str>,
    {
        let mut catalog = Self::default();
        for (name, text) in pairs {
            catalog.insert("", name.as_ref(), text.as_ref())?;
        }
        Ok(catalog)
    }

    fn insert(&mut self, krate: &str, name: &str, text: &str) -> Result<(), Error> {
        let entry = parse_fragment(text).map_err(|error| Error::new(format!("{name}: {error}")))?;
        let entries = self.crates.entry(krate.to_owned()).or_default();
        let twice = |other: &Entry| other.ident == entry.ident && other.file == entry.file;
        if entries.iter().any(twice) {
            return Err(Error::new(format!(
                "{name}: a second fragment named `{}`",
                entry.ident
            )));
        }
        entries.push(entry);
        Ok(())
    }

    /// The command a type names, with every link followed.
    ///
    /// `root` is a type's name. When several types have it, its module or
    /// its crate tells them apart: `add::Opts`, `my_crate::Opts`.
    pub fn stitch(&self, root: &str) -> Result<Command, Error> {
        let mut stack = Vec::new();
        self.command(OUTSIDE, root, &mut stack)
    }

    /// The command no other fragment names.
    ///
    /// A documentation build of a program has one such command, the program.
    /// A crate with several is asked for its [`roots`](Self::roots).
    pub fn root(&self) -> Result<String, Error> {
        let mut roots = self.roots();
        match roots.len() {
            1 => Ok(roots.remove(0)),
            0 => Err(Error::new("no unreferenced command")),
            _ => Err(Error::new(format!(
                "more than one unreferenced command: {}",
                roots.join(", ")
            ))),
        }
    }

    /// Every command no other fragment names, sorted, each as
    /// [`stitch`](Self::stitch) takes it.
    ///
    /// Flatten, sequence, subcommand and keywords count as names. A subcommand
    /// enum nothing names is a command: a program may be one.
    pub fn roots(&self) -> Vec<String> {
        let mut referenced = HashSet::new();
        for (krate, entries) in &self.crates {
            for entry in entries {
                let at = At {
                    krate,
                    file: &entry.file,
                };
                let links: Vec<(&String, Kind)> = match &entry.fragment {
                    Fragment::Args(args) => args
                        .flatten
                        .iter()
                        .map(|name| (name, COMMAND))
                        .chain(args.sequence.iter().map(|name| (name, OCCURRENCE)))
                        .chain(args.subcommand.iter().map(|name| (name, SUBCOMMANDS)))
                        .chain(args.groups.iter().map(|name| (name, GROUP)))
                        .chain(
                            args.items
                                .iter()
                                .filter_map(|item| Some((item.keywords.as_ref()?, COMMAND))),
                        )
                        .collect(),
                    Fragment::Subcommands(subs) => subs
                        .variants
                        .iter()
                        .filter_map(|variant| Some((variant.ty.as_ref()?, COMMAND)))
                        .collect(),
                    Fragment::Occurrence(_) | Fragment::Group(_) | Fragment::Choices(..) => {
                        Vec::new()
                    }
                };
                for (name, kind) in links {
                    match self.find(at, name, kind) {
                        Ok(Some((_, to))) => {
                            referenced.insert(std::ptr::from_ref(to));
                        }
                        Ok(None) => {}
                        // Stitching says which the name may be. None of them
                        // is a command nothing names.
                        Err(_) => {
                            let ident = name.rsplit("::").next().unwrap_or(name);
                            let all = self.crates.values().flatten();
                            referenced.extend(
                                all.filter(|entry| entry.ident == ident)
                                    .map(std::ptr::from_ref),
                            );
                        }
                    }
                }
            }
        }
        let mut roots = Vec::new();
        for (krate, entries) in &self.crates {
            for entry in entries {
                if !COMMAND(&entry.fragment) || referenced.contains(&std::ptr::from_ref(entry)) {
                    continue;
                }
                // The shortest of its names that finds it.
                let whole = whole_name(krate, entry);
                let names = [entry.ident.clone(), format!("{krate}::{}", entry.ident)];
                let found = |name: &String| matches!(self.find(OUTSIDE, name, COMMAND), Ok(Some((_, to))) if std::ptr::eq(to, entry));
                roots.push(names.into_iter().find(found).unwrap_or(whole));
            }
        }
        roots.sort();
        roots
    }
}

/// `winnow_args::complete::Shell`, whose choices no derive writes.
static SHELL: LazyLock<Entry> = LazyLock::new(|| Entry {
    ident: "Shell".to_owned(),
    file: "src/complete.rs".to_owned(),
    modules: vec!["src".to_owned(), "complete".to_owned()],
    fragment: Fragment::Choices(
        ["bash", "zsh", "fish", "elvish", "powershell"]
            .map(str::to_owned)
            .to_vec(),
        Vec::new(),
    ),
});

/// Which fragments a name may be: a flatten is not a list of choices.
type Kind = fn(&Fragment) -> bool;

const COMMAND: Kind = |fragment| matches!(fragment, Fragment::Args(_) | Fragment::Subcommands(_));
const SUBCOMMANDS: Kind = |fragment| matches!(fragment, Fragment::Subcommands(_));
const OCCURRENCE: Kind = |fragment| matches!(fragment, Fragment::Occurrence(_));
const GROUP: Kind = |fragment| matches!(fragment, Fragment::Group(_));
const CHOICES: Kind = |fragment| matches!(fragment, Fragment::Choices(..));

/// `src/cli/add.rs` as the modules a path to its types may name: `src`,
/// `cli`, `add`. A `mod.rs` is its directory's module. The derive writes
/// them itself; this is for a fragment that only says its file.
fn modules_of(file: &str) -> Vec<String> {
    let mut modules: Vec<&str> = file.split('/').filter(|part| !part.is_empty()).collect();
    if let Some(last) = modules.pop() {
        let stem = last.rsplit_once('.').map_or(last, |(stem, _)| stem);
        if stem != "mod" {
            modules.push(stem);
        }
    }
    modules.into_iter().map(str::to_owned).collect()
}

/// How surely `modules`, written before a type's name, lead to `entry` of
/// the crate `krate`. Not at all: 0. By the modules it is in, which they end
/// with: 3. By modules above it, which they name one after the other, where
/// a `pub use` brings it out: 2. By its crate alone, which they start with
/// (`rooted`, as `crate::`, for the crate they are read in), the rest being
/// wherever that crate brings it out: 1.
///
/// So `cli::Opts` is the `Opts` of `cli` before the one of `cli::add`.
///
/// The derive holds a field to the same rule when the documentation is
/// built (`filed_as` in `winnow-args`), so a path that leads here is the
/// type's, and one that does not is another type's of that name. A fragment
/// that gives no module is only told from another crate's.
fn leads(modules: &[&str], rooted: bool, krate: &str, entry: &Entry, crates: &[&str]) -> u8 {
    // 3 where `written` ends the type's modules, 2 where it is among them.
    let among = |written: &[&str]| {
        let mut runs = entry.modules.windows(written.len().max(1));
        if written.is_empty() {
            2
        } else if written.len() <= entry.modules.len()
            && entry.modules[entry.modules.len() - written.len()..]
                .iter()
                .eq(written)
        {
            3
        } else {
            u8::from(runs.any(|run| run.iter().eq(written))) * 2
        }
    };
    let Some(first) = modules.first() else {
        return 2;
    };
    if entry.modules.is_empty() {
        return if rooted || *first == krate || !crates.contains(first) {
            2
        } else {
            0
        };
    }
    let named = *first == krate;
    let by_crate = if named { among(&modules[1..]) } else { 0 };
    match among(modules).max(by_crate) {
        0 => u8::from(named || rooted),
        sure => sure,
    }
}

/// A type by its crate, its file's modules and its name: no other has all three.
fn whole_name(krate: &str, entry: &Entry) -> String {
    let modules = entry.modules.iter().map(String::as_str);
    let parts: Vec<&str> = [krate]
        .into_iter()
        .filter(|krate| !krate.is_empty())
        .chain(modules)
        .chain([entry.ident.as_str()])
        .collect();
    parts.join("::")
}

impl Command {
    /// `prog [OPTIONS] <FILE> [COMMAND]`, or the command's own usage lines.
    pub fn usage(&self, path: &[String]) -> String {
        if !self.usage.is_empty() {
            return self.usage.clone();
        }
        let mut line = path.join(" ");
        if self
            .items
            .iter()
            .any(|item| !item.positional && item.listed())
            || self.help_flag
        {
            line.push_str(" [OPTIONS]");
        }
        for item in self
            .items
            .iter()
            .filter(|item| item.positional && !item.hide && !item.trailing)
        {
            line.push(' ');
            line.push_str(&positional_placeholder(item));
        }
        if !self.subcommands.is_empty() {
            line.push_str(if self.subcommand_required {
                " <COMMAND>"
            } else {
                " [COMMAND]"
            });
        }
        for item in self
            .items
            .iter()
            .filter(|item| item.positional && !item.hide && item.trailing)
        {
            line.push_str(" [-- ");
            line.push_str(&positional_placeholder(item));
            line.push(']');
        }
        line
    }

    /// The visible fields read from a variable only, which the pages list
    /// under the environment, before the variables it documents.
    pub fn env_fields(&self) -> impl Iterator<Item = &Item> {
        self.items.iter().filter(|item| item.no_flag && !item.hide)
    }

    /// The documented variables the pages list: the visible ones no `no_flag`
    /// field already lists under its name.
    pub fn listed_env_vars(&self) -> impl Iterator<Item = &EnvVar> {
        let read: Vec<&str> = self
            .env_fields()
            .filter_map(|item| item.env.as_deref())
            .collect();
        self.env_vars
            .iter()
            .filter(move |e| !e.hide && !read.contains(&e.name.as_str()))
    }

    /// Visible items in help's section order.
    pub fn grouped(&self) -> Grouped<'_> {
        let (arguments, flags): (Vec<&Item>, Vec<&Item>) = self
            .items
            .iter()
            .filter(|item| item.listed())
            .partition(|item| item.positional);
        let mut options = Vec::new();
        let mut headings: Vec<(&str, Vec<&Item>)> = Vec::new();
        for item in flags {
            match item.heading.as_deref() {
                None => options.push(item),
                Some(heading) => match headings.iter_mut().find(|(name, _)| *name == heading) {
                    Some((_, rows)) => rows.push(item),
                    None => headings.push((heading, vec![item])),
                },
            }
        }
        Grouped {
            arguments,
            options,
            headings,
        }
    }

    /// Description used on a long page: the long text, or the short one.
    pub fn prose(&self) -> &str {
        if self.long_about.is_empty() {
            &self.about
        } else {
            &self.long_about
        }
    }

    /// Text before the description on a long page: the long text, or the short one.
    pub fn before(&self) -> &str {
        if self.before_long_help.is_empty() {
            &self.before_help
        } else {
            &self.before_long_help
        }
    }

    /// Text after the lists on a long page: the long text, or the short one.
    pub fn after(&self) -> &str {
        if self.after_long_help.is_empty() {
            &self.after_help
        } else {
            &self.after_long_help
        }
    }

    /// What is said under the heading `title`.
    pub fn heading_help(&self, title: &str) -> Option<&str> {
        let heading = self.headings.iter().find(|h| h.title == title)?;
        Some(heading.help.as_str()).filter(|help| !help.is_empty())
    }

    /// What the list of commands says of `sub`: its line, then
    /// `(default)` and `(deprecated)` when they apply.
    pub fn sub_about(&self, sub: &Sub) -> String {
        let marks = [
            self.is_default(sub).then_some("(default)"),
            sub.deprecated.as_ref().map(|_| "(deprecated)"),
        ];
        let mut about = sub.about.clone();
        for mark in marks.into_iter().flatten() {
            if !about.is_empty() {
                about.push(' ');
            }
            about.push_str(mark);
        }
        about
    }

    /// Whether a line that names no subcommand runs `sub`.
    pub fn is_default(&self, sub: &Sub) -> bool {
        self.default_subcommand.as_deref().is_some_and(|name| {
            let aliases = sub.aliases.iter().chain(&sub.hidden_aliases);
            name == sub.name || aliases.into_iter().any(|alias| alias == name)
        })
    }

    /// The supplied help and version flags, as `(synopsis, description)`.
    pub fn builtins(&self) -> Vec<(&'static str, &'static str)> {
        let mut rows = Vec::new();
        if self.help_flag {
            rows.push(match (self.help_short, self.brief_help) {
                (true, false) => ("-h, --help", "Print help (see a summary with '-h')"),
                (true, true) => ("-h, --help", "Print help"),
                (false, _) => ("--help", "Print help"),
            });
        }
        if self.package_version.is_some() {
            rows.push(("-V, --version", "Print version"));
        }
        rows
    }

    /// What the rows of a page do not say about how this command reads its
    /// words: `long_only`, `unknown_flags = "value"`, an external subcommand
    /// and `multicall`.
    pub fn notes(&self) -> Vec<&'static str> {
        let mut notes = Vec::new();
        if self.long_only {
            notes.push("A long option may also be spelled with one dash.");
        }
        if self.unknown_flags_value {
            notes.push("A word that looks like a flag and names none is a positional value.");
        }
        if self.external_subcommands {
            notes
                .push("A word that names no command is an external one, given the words after it.");
        }
        if self.multicall {
            notes.push("Run under the name of one of its commands, it is that command.");
        }
        notes
    }
}

impl Item {
    /// Whether the pages list it among the options or the arguments: shown,
    /// and set by the command line.
    pub fn listed(&self) -> bool {
        !self.hide && !self.no_flag
    }

    /// The value placeholder that follows the spellings, including its separator.
    pub fn value_suffix(&self) -> String {
        let Some(name) = self.value_name.as_deref() else {
            return if self.multiple && !self.positional {
                "...".to_owned()
            } else {
                String::new()
            };
        };
        let count = self.values.max(1);
        let mut value = if self.value_names.is_empty() {
            vec![format!("<{name}>"); count].join(" ")
        } else {
            let names: Vec<String> = self.value_names.iter().map(|n| format!("<{n}>")).collect();
            names.join(" ")
        };
        if self.more_values {
            value.push_str("...");
        }
        let wrapped = match (self.require_equals, self.optional_value) {
            (true, true) => format!("[={value}]"),
            (true, false) => format!("={value}"),
            (false, true) => format!(" [{value}]"),
            (false, false) => format!(" {value}"),
        };
        // `<V>...` already says the flag takes more words.
        if self.multiple && !self.more_values {
            format!("{wrapped}...")
        } else {
            wrapped
        }
    }

    /// Description used on a long page: the long text, or the short one.
    pub fn prose(&self) -> &str {
        if self.long_help.is_empty() {
            &self.help
        } else {
            &self.long_help
        }
    }

    /// The choices with what each means, `(name, help)`, for a page to list
    /// one a line: when they are shown and one of them says something.
    /// [`description`](Self::description) then leaves them out.
    pub fn listed_choices(&self) -> Option<Vec<(&str, &str)>> {
        let said = self.choice_help.iter().any(|help| !help.is_empty());
        (said && !self.hide_choices).then(|| {
            let help = self.choice_help.iter().map(String::as_str);
            let names = self.choices.iter().map(String::as_str);
            names.zip(help.chain(std::iter::repeat(""))).collect()
        })
    }

    /// [`prose`](Self::prose) plus the notes help appends.
    pub fn description(&self) -> String {
        let mut text = self.prose().to_owned();
        if self.no_flag {
            // Listed under its variable: only the others are said.
            if !self.env_fallback.is_empty() {
                let also = self.env_fallback.join(", ");
                append_note(&mut text, &format!("[also: {also}]"));
            }
        } else if let Some(env) = &self.env {
            let names: Vec<&str> = std::iter::once(env.as_str())
                .chain(self.env_fallback.iter().map(String::as_str))
                .collect();
            append_note(&mut text, &format!("[env: {}]", names.join(", ")));
        }
        if !self.deprecated_env.is_empty() {
            let old = self.deprecated_env.join(", ");
            append_note(&mut text, &format!("[deprecated env: {old}]"));
        }
        if let Some(default) = &self.default {
            append_note(&mut text, &format!("[default: {default}]"));
        }
        if self.listed_choices().is_none() && !self.choices.is_empty() && !self.hide_choices {
            let label = if self.choices_open {
                "suggested values"
            } else {
                "possible values"
            };
            append_note(
                &mut text,
                &format!("[{label}: {}]", self.choices.join(", ")),
            );
        }
        if self.prefix {
            append_note(&mut text, "The rest of the word is the value.");
        }
        if self.stop_flags {
            append_note(&mut text, "Flags stop once this argument has a value.");
        }
        if self.two_dashes {
            append_note(&mut text, "Spelled with two dashes only.");
        }
        if let Some(effect) = self.effect {
            append_note(&mut text, &format!("Effect: {}.", effect.label()));
        }
        for block in self.admonitions.iter().filter(|b| !b.text.is_empty()) {
            append_note(
                &mut text,
                &format!("{}: {}", block.kind.label(), block.text),
            );
        }
        if !self.warning.is_empty() {
            append_note(&mut text, &format!("Warning: {}", self.warning));
        }
        if let Some(deprecated) = &self.deprecated {
            append_note(&mut text, &deprecated.note());
        }
        text
    }

    /// The left-hand spelling help prints for this item.
    pub fn synopsis(&self) -> String {
        let mut line = self.names();
        if !self.positional {
            line.push_str(&self.value_suffix());
        }
        line
    }

    /// [`synopsis`](Self::synopsis) without the value placeholder of a flag.
    ///
    /// A long name is shown with two dashes, as help shows it. Under
    /// `long_only` its one-dash spelling is a sentence of the page, in
    /// [`Command::notes`].
    pub fn names(&self) -> String {
        if self.positional {
            return positional_placeholder(self);
        }
        let mut names = Vec::new();
        if let Some(short) = self.short {
            names.push(format!("-{short}"));
        }
        for short in &self.more_shorts {
            names.push(format!("-{short}"));
        }
        if let Some(plus) = self.plus {
            names.push(format!("+{plus}"));
        }
        if let Some(long) = &self.long {
            names.push(format!("--{long}"));
        }
        for alias in &self.visible_aliases {
            names.push(format!("--{alias}"));
        }
        let mut line = names.join(", ");
        if let Some(negate) = &self.negate {
            if !line.is_empty() {
                line.push_str(" / ");
            }
            line.push_str("--");
            line.push_str(negate);
        }
        line
    }
}

/// A one-line description takes the note after a space. One of several lines
/// takes it on a line of its own, as `--help` does, so that a list or a code
/// fence that ends the description stays closed.
fn append_note(text: &mut String, note: &str) {
    if note.starts_with('[') {
        if !text.is_empty() {
            text.push(if text.contains('\n') { '\n' } else { ' ' });
        }
        text.push_str(note);
    } else {
        append_sentence(text, note);
    }
}

/// Append `sentence` to `text`, with a period first when `text` ends in
/// none: a description is often written without one, as help shows it, and
/// a page that runs the next sentence on would read as one. A text of
/// several lines takes the sentence on a line of its own.
pub fn append_sentence(text: &mut String, sentence: &str) {
    if let Some(last) = text.chars().next_back() {
        if !matches!(last, '.' | '!' | '?' | ':' | ']') {
            text.push('.');
        }
        text.push(if text.contains('\n') { '\n' } else { ' ' });
    }
    text.push_str(sentence);
}

impl Page<'_> {
    /// The file name without its extension: the path joined with `-`.
    pub fn stem(&self) -> String {
        self.path.join("-")
    }

    /// The stem of `sub`'s page: this one's and its name, or its name
    /// alone under a `multicall` program.
    pub fn sub_stem(&self, sub: &Sub) -> String {
        if self.multicall_root() {
            sub.name.clone()
        } else {
            format!("{}-{}", self.stem(), sub.name)
        }
    }

    /// The usage lines, under each name that runs the command.
    pub fn usage(&self) -> String {
        let mut usage = self.command.usage(&self.path);
        if !self.full_path.is_empty() && self.command.usage.is_empty() {
            usage.push('\n');
            usage.push_str(&self.command.usage(&self.full_path));
        }
        usage
    }

    fn multicall_root(&self) -> bool {
        self.command.multicall && self.path.len() == 1 && self.full_path.is_empty()
    }
}

/// The root page, then one page per visible subcommand, at every depth.
/// A `multicall` program's commands are paged under their own names.
///
/// A page is a file named after its path, so an empty word or one with a
/// path separator is an error, and so are two paths that join to one name. `tool use add` and
/// `tool use-add` would be the same file, and the second page would replace
/// the first.
pub fn pages<'a>(root: &'a Command, bin: &str) -> Result<Vec<Page<'a>>, Error> {
    let mut out = Vec::new();
    let root_path = vec![bin.to_owned()];
    walk(root, root_path, Vec::new(), &[], None, &mut out);
    unique_stems(out.iter().map(|page| page.path.clone()))?;
    Ok(out)
}

/// Whether each path is a file name, and no two join to one.
fn unique_stems(paths: impl Iterator<Item = Vec<String>>) -> Result<(), Error> {
    let mut seen = HashSet::new();
    for path in paths {
        if let Some(word) = path
            .iter()
            .find(|word| word.is_empty() || word.contains(['/', '\\']))
        {
            return Err(Error::new(format!(
                "`{word}` cannot be part of a file name"
            )));
        }
        let stem = path.join("-");
        if !seen.insert(stem.clone()) {
            return Err(Error::new(format!("two pages would be named {stem}")));
        }
    }
    Ok(())
}

/// The shown aliases of a `multicall` program's commands, each with the
/// name it stands for: run under the alias, the program is that command,
/// so a manual has a page by that name that points to the command's.
/// The `pages` argument is the one [`pages`] returns for `root`: a name that
/// cannot be a file name, or that two pages would share, is an error.
pub fn applet_aliases<'a>(
    root: &'a Command,
    pages: &[Page<'_>],
) -> Result<Vec<(&'a str, &'a str)>, Error> {
    if !root.multicall {
        return Ok(Vec::new());
    }
    let subs = root.subcommands.iter().filter(|sub| !sub.hide);
    let aliases: Vec<(&str, &str)> = subs
        .flat_map(|sub| {
            sub.aliases
                .iter()
                .map(|alias| (alias.as_str(), sub.name.as_str()))
        })
        .collect();
    let named = aliases.iter().map(|(alias, _)| vec![(*alias).to_owned()]);
    unique_stems(pages.iter().map(|page| page.path.clone()).chain(named))?;
    Ok(aliases)
}

fn walk<'a>(
    command: &'a Command,
    path: Vec<String>,
    full_path: Vec<String>,
    ancestors: &[&'a Item],
    deprecated: Option<&'a Deprecated>,
    out: &mut Vec<Page<'a>>,
) {
    let globals = ancestors
        .iter()
        .copied()
        .filter(|item| !item.hide && !item.positional)
        .collect();
    let mut next = ancestors.to_vec();
    next.extend(command.items.iter().filter(|item| item.global));
    let page = Page {
        path,
        full_path,
        command,
        globals,
        deprecated,
    };
    let multicall = page.multicall_root();
    let (path, full_path) = (page.path.clone(), page.full_path.clone());
    out.push(page);
    for sub in command.subcommands.iter().filter(|sub| !sub.hide) {
        // Under a `multicall` program a command's path starts at its name,
        // and the full one at the program's.
        let (mut child, mut full) = match multicall {
            true => (Vec::new(), path.clone()),
            false => (path.clone(), full_path.clone()),
        };
        child.push(sub.name.clone());
        if !full.is_empty() {
            full.push(sub.name.clone());
        }
        walk(
            &sub.command,
            child,
            full,
            &next,
            sub.deprecated.as_ref(),
            out,
        );
    }
}

fn positional_placeholder(item: &Item) -> String {
    let name = item.value_name.as_deref().unwrap_or("VALUE");
    let mut text = if item.required {
        format!("<{name}>")
    } else {
        format!("[{name}]")
    };
    if item.multiple {
        text.push_str("...");
    }
    text
}

fn collect(dir: &Path, files: &mut Vec<std::path::PathBuf>) -> Result<(), Error> {
    let entries = fs::read_dir(dir)
        .map_err(|error| Error::new(format!("reading {}: {error}", dir.display())))?;
    for entry in entries {
        let entry =
            entry.map_err(|error| Error::new(format!("reading {}: {error}", dir.display())))?;
        let path = entry.path();
        if path.is_dir() {
            collect(&path, files)?;
        } else if path.extension().is_some_and(|ext| ext == "toml") {
            files.push(path);
        }
    }
    Ok(())
}

fn parse_fragment(text: &str) -> Result<Entry, Error> {
    let table: Table = text
        .parse()
        .map_err(|error| Error::new(format!("not TOML: {error}")))?;
    let version = int(&table, "version")?.ok_or_else(|| Error::new("missing `version`"))?;
    if version != 1 {
        return Err(Error::new(format!("version {version} is not supported")));
    }
    let ident = req_str(&table, "ident")?;
    let kind = req_str(&table, "kind")?;
    let fragment = match kind.as_str() {
        "args" => Fragment::Args(Box::new(parse_args(&table)?)),
        "subcommands" => Fragment::Subcommands(SubsFrag {
            about: opt_str(&table, "about")?,
            long_about: opt_str(&table, "long_about")?,
            variants: parse_variants(&table)?,
            external: flag(&table, "external")?,
            multicall: flag(&table, "multicall")?,
        }),
        "occurrence" => Fragment::Occurrence(parse_items(&table)?),
        "group" => Fragment::Group(parse_items(&table)?),
        "choices" => Fragment::Choices(strings(&table, "choices")?, strings(&table, "help")?),
        other => return Err(Error::new(format!("unknown kind `{other}`"))),
    };
    let file = opt_str(&table, "file")?;
    let modules = match opt_present(&table, "module")? {
        Some(module) => module.split('/').map(str::to_owned).collect(),
        None => modules_of(&file),
    };
    Ok(Entry {
        ident,
        file,
        modules,
        fragment,
    })
}

fn parse_args(table: &Table) -> Result<ArgsFrag, Error> {
    Ok(ArgsFrag {
        name: opt_str(table, "name")?,
        about: opt_str(table, "about")?,
        long_about: opt_str(table, "long_about")?,
        after_help: opt_str(table, "after_help")?,
        after_long_help: opt_str(table, "after_long_help")?,
        before_help: opt_str(table, "before_help")?,
        before_long_help: opt_str(table, "before_long_help")?,
        usage: opt_str(table, "usage")?,
        items: parse_items(table)?,
        flatten: strings(table, "flatten")?,
        groups: strings(table, "groups")?,
        sequence: opt_present(table, "sequence")?,
        subcommand: opt_present(table, "subcommand")?,
        subcommand_required: flag(table, "subcommand_required")?,
        help_flag: flag(table, "help_flag")?,
        help_short: flag(table, "help_short")?,
        brief_help: flag(table, "brief_help")?,
        long_only: flag(table, "long_only")?,
        unknown_flags_value: flag(table, "unknown_flags_value")?,
        multicall: flag(table, "multicall")?,
        package_version: opt_present(table, "package_version")?,
        author: opt_present(table, "author")?,
        default_subcommand: opt_present(table, "default_subcommand")?,
        examples: rows(table, "example", |row| {
            Ok(Example {
                code: req_str(row, "code")?,
                header: opt_str(row, "header")?,
                help: opt_str(row, "help")?,
            })
        })?,
        headings: rows(table, "heading", |row| {
            Ok(Heading {
                title: req_str(row, "title")?,
                help: opt_str(row, "help")?,
            })
        })?,
        surface: opt_present(table, "surface")?,
        available_if: strings(table, "available_if")?,
        effect: effect(table)?,
        outputs: rows(table, "output", |row| {
            Ok(Output {
                name: req_str(row, "name")?,
                default: flag(row, "default")?,
                framing: opt_str(row, "framing")?,
                help: opt_str(row, "help")?,
            })
        })?,
        exit_codes: rows(table, "exit_code", |row| {
            let code = int(row, "code")?.ok_or_else(|| Error::new("missing `code`"))?;
            let code = u8::try_from(code)
                .map_err(|_| Error::new(format!("exit code {code} is not in 0..=255")))?;
            Ok(ExitCode {
                code,
                help: opt_str(row, "help")?,
            })
        })?,
        env_vars: rows(table, "env", |row| {
            Ok(EnvVar {
                name: req_str(row, "name")?,
                help: opt_str(row, "help")?,
                long_help: opt_str(row, "long_help")?,
                default_note: opt_str(row, "default_note")?,
                deprecated: deprecated(row)?,
                hide: flag(row, "hide")?,
                in_short_help: flag(row, "in_short_help")?,
                choices: strings(row, "choices")?,
                choice_help: strings(row, "choice_help")?,
                hide_choices: flag(row, "hide_choices")?,
            })
        })?,
    })
}

/// Each table of the array `key`, read by `read`.
fn rows<T>(
    table: &Table,
    key: &str,
    read: impl Fn(&Table) -> Result<T, Error>,
) -> Result<Vec<T>, Error> {
    let mut out = Vec::new();
    for value in array(table, key)? {
        let row = value
            .as_table()
            .ok_or_else(|| Error::new(format!("`{key}` entries are tables")))?;
        out.push(read(row)?);
    }
    Ok(out)
}

/// `deprecated = "…"` and its releases, when the row has it.
fn deprecated(table: &Table) -> Result<Option<Deprecated>, Error> {
    let Some(message) = opt_present(table, "deprecated")? else {
        return Ok(None);
    };
    Ok(Some(Deprecated {
        message,
        warn_at: opt_present(table, "deprecated_warn_at")?,
        remove_at: opt_present(table, "deprecated_remove_at")?,
    }))
}

fn admonitions(table: &Table) -> Result<Vec<Admonition>, Error> {
    let mut out = Vec::new();
    for value in array(table, "admonitions")? {
        let pair = value.as_array().map(Vec::as_slice);
        let [kind, text] = pair.unwrap_or_default() else {
            return Err(Error::new("`admonitions` holds a pair of strings each"));
        };
        let (Some(kind), Some(text)) = (kind.as_str(), text.as_str()) else {
            return Err(Error::new("`admonitions` holds a non-string"));
        };
        let kind = match kind {
            "note" => AdmonitionKind::Note,
            "warning" => AdmonitionKind::Warning,
            other => return Err(Error::new(format!("unknown admonition `{other}`"))),
        };
        out.push(Admonition {
            kind,
            text: text.to_owned(),
        });
    }
    Ok(out)
}

fn effect(table: &Table) -> Result<Option<Effect>, Error> {
    opt_present(table, "effect")?
        .map(|name| Effect::named(&name))
        .transpose()
}

fn parse_variants(table: &Table) -> Result<Vec<VariantFrag>, Error> {
    let mut variants = Vec::new();
    for value in array(table, "variant")? {
        let row = value
            .as_table()
            .ok_or_else(|| Error::new("`variant` entries are tables"))?;
        variants.push(VariantFrag {
            name: req_str(row, "name")?,
            aliases: strings(row, "aliases")?,
            hidden_aliases: strings(row, "hidden_aliases")?,
            about: opt_str(row, "about")?,
            long_about: opt_str(row, "long_about")?,
            hide: flag(row, "hide")?,
            surface: opt_present(row, "surface")?,
            available_if: strings(row, "available_if")?,
            ty: opt_present(row, "ty")?,
            deprecated: deprecated(row)?,
        });
    }
    Ok(variants)
}

fn parse_items(table: &Table) -> Result<Vec<ItemDraft>, Error> {
    let mut items = Vec::new();
    for value in array(table, "item")? {
        let row = value
            .as_table()
            .ok_or_else(|| Error::new("`item` entries are tables"))?;
        items.push(ItemDraft {
            item: Item {
                short: one_char(row, "short")?,
                more_shorts: chars(row, "more_shorts")?,
                plus: one_char(row, "plus")?,
                long: opt_present(row, "long")?,
                aliases: strings(row, "aliases")?,
                visible_aliases: strings(row, "visible_aliases")?,
                value_names: strings(row, "value_names")?,
                negate: opt_present(row, "negate")?,
                value_name: opt_present(row, "value_name")?,
                help: opt_str(row, "help")?,
                long_help: opt_str(row, "long_help")?,
                heading: opt_present(row, "heading")?,
                surface: opt_present(row, "surface")?,
                available_if: strings(row, "available_if")?,
                hide: flag(row, "hide")?,
                positional: flag(row, "positional")?,
                required: flag(row, "required")?,
                multiple: flag(row, "multiple")?,
                trailing: flag(row, "trailing")?,
                default: opt_present(row, "default")?,
                env: opt_present(row, "env")?,
                choices: strings(row, "choices")?,
                choice_help: strings(row, "choice_help")?,
                hide_choices: flag(row, "hide_choices")?,
                choices_open: flag(row, "choices_open")?,
                env_fallback: strings(row, "env_fallback")?,
                deprecated_env: strings(row, "deprecated_env")?,
                deprecated: deprecated(row)?,
                no_flag: flag(row, "no_flag")?,
                require_equals: flag(row, "require_equals")?,
                global: flag(row, "global")?,
                optional_value: flag(row, "optional_value")?,
                values: value_count(row)?,
                more_values: flag(row, "more_values")?,
                two_dashes: flag(row, "two_dashes")?,
                prefix: flag(row, "prefix")?,
                stop_flags: flag(row, "stop_flags")?,
                admonitions: admonitions(row)?,
                warning: opt_str(row, "warning")?,
                effect: effect(row)?,
                vocabulary: None,
            },
            choices_ty: opt_present(row, "choices_ty")?,
            keywords: opt_present(row, "keywords")?,
        });
    }
    Ok(items)
}

impl Catalog {
    /// The fragment `name` refers to where it is read.
    ///
    /// The last part of `name` is what the type is filed under, and only a
    /// fragment of the `kind` asked for, in the modules `name` gives, is one
    /// ([`leads`]). It is looked for in the crate it is read in, then in all
    /// the others. Where several types are left, the one in the file `name`
    /// is read in is meant.
    ///
    /// A `use` may bring a dependency's type under a bare name. So where the
    /// crate it is read in and another both have the name, this crate's is
    /// meant only in its own file, by its module, or as `crate::Type`.
    fn find(&self, at: At<'_>, name: &str, kind: Kind) -> Result<Option<Found<'_>>, Error> {
        let name = name.strip_prefix("?::").unwrap_or(name);
        let mut modules: Vec<&str> = name.split("::").collect();
        let ident = modules.pop().unwrap_or(name);
        let local = modules.first() == Some(&"crate");
        if local {
            modules.remove(0);
        }
        let modules = &modules[..];
        let crates: Vec<&str> = self.crates.keys().map(String::as_str).collect();
        // Those the path leads to most surely.
        let named = |krates: &mut dyn Iterator<Item = &str>| -> Vec<Found<'_>> {
            let mut found = Vec::new();
            for krate in krates {
                let Some((krate, entries)) = self.crates.get_key_value(krate) else {
                    continue;
                };
                let named = entries
                    .iter()
                    .filter(|entry| entry.ident == ident && kind(&entry.fragment));
                found.extend(named.map(|entry| {
                    let sure = leads(modules, local, krate, entry, &crates);
                    (sure, (krate.as_str(), entry))
                }));
            }
            let most = found.iter().map(|(sure, _)| *sure).max().unwrap_or(0);
            found.retain(|(sure, _)| *sure == most && most > 0);
            found.into_iter().map(|(_, found)| found).collect()
        };
        let own = named(&mut [at.krate].into_iter());
        // `crate::Type` is another crate's where this one brings it out.
        let mut elsewhere = crates
            .iter()
            .copied()
            .filter(|krate| *krate != at.krate && (!local || own.is_empty()));
        let others = named(&mut elsewhere);
        let Some((krate, entry)) = pick(own, at.file, name)? else {
            return match pick(others, at.file, name)? {
                // A type of the library, which has no derive to write it.
                None if !local
                    && ident == "Shell"
                    && kind(&SHELL.fragment)
                    && leads(modules, false, "winnow_args", &SHELL, &crates) > 0 =>
                {
                    Ok(Some(("winnow_args", &*SHELL)))
                }
                one => Ok(one),
            };
        };
        let here = local || entry.file == at.file || !modules.is_empty();
        if let Some((other, _)) = others.first()
            && !here
        {
            return Err(Error::new(format!(
                "`{name}` may be `{}` or a type of `{other}`: where it is named, write it from \
                 `crate::` or from `{other}::`, or give one of the types another name for the \
                 documentation, as `#[arg(spec = \"Name\")]`",
                whole_name(krate, entry)
            )));
        }
        Ok(Some((krate, entry)))
    }

    /// The fragment `name` refers to, which is `what`: "a command".
    fn fragment(&self, at: At<'_>, name: &str, kind: Kind, what: &str) -> Result<Found<'_>, Error> {
        if let Some(found) = self.find(at, name, kind)? {
            return Ok(found);
        }
        Err(Error::new(match self.find(at, name, |_| true) {
            Ok(None) => format!("no fragment named `{name}`"),
            _ => format!("`{name}` is not {what}"),
        }))
    }

    fn command(
        &self,
        at: At<'_>,
        name: &str,
        stack: &mut Vec<*const Entry>,
    ) -> Result<Command, Error> {
        let (krate, entry) = self.fragment(at, name, COMMAND, "a command")?;
        let ident = &entry.ident;
        if stack.contains(&std::ptr::from_ref(entry)) {
            return Err(Error::new(format!("`{ident}` refers to itself")));
        }
        let at = At {
            krate,
            file: &entry.file,
        };
        let args = match &entry.fragment {
            Fragment::Args(args) => args,
            // An enum that is the whole command line.
            Fragment::Subcommands(subs) => {
                stack.push(entry);
                let subcommands = self.variants(at, subs, stack)?;
                stack.pop();
                return Ok(Command {
                    about: subs.about.clone(),
                    long_about: subs.long_about.clone(),
                    subcommands,
                    subcommand_required: true,
                    help_flag: true,
                    help_short: true,
                    external_subcommands: subs.external,
                    multicall: subs.multicall,
                    ..Command::default()
                });
            }
            _ => return Err(Error::new(format!("`{ident}` is not a command"))),
        };
        stack.push(entry);
        let mut items = Vec::new();
        for draft in &args.items {
            items.push(self.item(at, draft, stack)?);
        }
        let (mut subcommands, mut external) = self.subs(at, args.subcommand.as_deref(), stack)?;
        // What this command says of a heading is read before what a
        // flattened one does.
        let mut headings = args.headings.clone();
        let mut outputs = args.outputs.clone();
        let mut exit_codes = args.exit_codes.clone();
        let mut env_vars = args.env_vars.clone();
        for name in &args.flatten {
            let flattened = self.command(at, name, stack)?;
            items.extend(flattened.items);
            subcommands.extend(flattened.subcommands);
            external |= flattened.external_subcommands;
            headings.extend(flattened.headings);
            outputs.extend(flattened.outputs);
            exit_codes.extend(flattened.exit_codes);
            env_vars.extend(flattened.env_vars);
        }
        if let Some(sequence) = &args.sequence {
            let (krate, entry) = self.fragment(at, sequence, OCCURRENCE, "an occurrence enum")?;
            let Fragment::Occurrence(drafts) = &entry.fragment else {
                return Err(Error::new(format!(
                    "`{sequence}` is not an occurrence enum"
                )));
            };
            let at = At {
                krate,
                file: &entry.file,
            };
            for draft in drafts {
                items.push(self.item(at, draft, stack)?);
            }
        }
        // A group's members go last, as in help.
        for name in &args.groups {
            let (krate, entry) = self.fragment(at, name, GROUP, "a group enum")?;
            let Fragment::Group(drafts) = &entry.fragment else {
                return Err(Error::new(format!("`{name}` is not a group enum")));
            };
            let at = At {
                krate,
                file: &entry.file,
            };
            for draft in drafts {
                items.push(self.item(at, draft, stack)?);
            }
        }
        stack.pop();
        Ok(Command {
            name: args.name.clone(),
            about: args.about.clone(),
            long_about: args.long_about.clone(),
            after_help: args.after_help.clone(),
            after_long_help: args.after_long_help.clone(),
            before_help: args.before_help.clone(),
            before_long_help: args.before_long_help.clone(),
            usage: args.usage.clone(),
            items,
            subcommands,
            subcommand_required: args.subcommand_required,
            help_flag: args.help_flag,
            help_short: args.help_short,
            brief_help: args.brief_help,
            long_only: args.long_only,
            unknown_flags_value: args.unknown_flags_value,
            package_version: args.package_version.clone(),
            author: args.author.clone(),
            default_subcommand: args.default_subcommand.clone(),
            examples: args.examples.clone(),
            headings,
            surface: args.surface.clone(),
            available_if: args.available_if.clone(),
            effect: args.effect,
            outputs,
            exit_codes,
            external_subcommands: external,
            multicall: args.multicall,
            env_vars,
        })
    }

    /// The subcommands of the enum `name`, and whether it has an external one.
    fn subs(
        &self,
        at: At<'_>,
        name: Option<&str>,
        stack: &mut Vec<*const Entry>,
    ) -> Result<(Vec<Sub>, bool), Error> {
        let Some(name) = name else {
            return Ok((Vec::new(), false));
        };
        let (krate, entry) = self.fragment(at, name, SUBCOMMANDS, "a subcommand enum")?;
        let Fragment::Subcommands(subs) = &entry.fragment else {
            return Err(Error::new(format!("`{name}` is not a subcommand enum")));
        };
        let at = At {
            krate,
            file: &entry.file,
        };
        Ok((self.variants(at, subs, stack)?, subs.external))
    }

    fn variants(
        &self,
        at: At<'_>,
        frag: &SubsFrag,
        stack: &mut Vec<*const Entry>,
    ) -> Result<Vec<Sub>, Error> {
        let mut subs = Vec::new();
        for variant in &frag.variants {
            let mut command = match &variant.ty {
                Some(ty) => self.command(at, ty, stack)?,
                None => Command {
                    name: variant.name.clone(),
                    about: variant.about.clone(),
                    long_about: variant.long_about.clone(),
                    help_flag: true,
                    help_short: true,
                    ..Command::default()
                },
            };
            if command.name.is_empty() {
                command.name = variant.name.clone();
            }
            if variant.surface.is_some() {
                command.surface = variant.surface.clone();
            }
            for condition in &variant.available_if {
                if !command.available_if.contains(condition) {
                    command.available_if.push(condition.clone());
                }
            }
            let about = if variant.about.is_empty() {
                command.about.clone()
            } else {
                variant.about.clone()
            };
            subs.push(Sub {
                name: variant.name.clone(),
                aliases: variant.aliases.clone(),
                hidden_aliases: variant.hidden_aliases.clone(),
                about,
                hide: variant.hide,
                deprecated: variant.deprecated.clone(),
                command,
            });
        }
        Ok(subs)
    }

    fn item(
        &self,
        at: At<'_>,
        draft: &ItemDraft,
        stack: &mut Vec<*const Entry>,
    ) -> Result<Item, Error> {
        let mut item = draft.item.clone();
        if let Some(ty) = draft.choices_ty.as_deref() {
            // A name with no value enum under it is an open value (`String`,
            // a number), or a type that parses itself.
            if let Some((krate, entry)) = self.find(at, ty, CHOICES)?
                && let Fragment::Choices(choices, help) = &entry.fragment
            {
                // A name its file neither declares nor brings in by name:
                // an enum of another file may be it, and so may a type of
                // that name no derive wrote.
                if let Some(bare) = ty.strip_prefix("?::")
                    && (krate != at.krate || entry.file != at.file)
                {
                    return Err(Error::new(format!(
                        "`{bare}` in `{}` may be `{}`, or a type that has no choices: nothing \
                         there says where it is from. Bring it in by name with a `use` or \
                         write its path; if it is that enum, `spec = \"{bare}\"` on the field \
                         says so too",
                        at.file,
                        whole_name(krate, entry)
                    )));
                }
                if item.choices.is_empty() {
                    item.choices.clone_from(choices);
                    item.choice_help.clone_from(help);
                } else if !help.is_empty() {
                    // Stated on the field: what the type says of each, by
                    // name, where the field says nothing.
                    let said = |name: &String| {
                        let at = choices.iter().position(|choice| choice == name)?;
                        help.get(at).cloned()
                    };
                    let written = std::mem::take(&mut item.choice_help);
                    item.choice_help = item
                        .choices
                        .iter()
                        .enumerate()
                        .map(|(at, name)| {
                            let own = written.get(at).filter(|text| !text.is_empty());
                            own.cloned().or_else(|| said(name)).unwrap_or_default()
                        })
                        .collect();
                }
            }
        }
        item.vocabulary = draft
            .keywords
            .as_deref()
            .map(|ty| self.command(at, ty, stack).map(Box::new))
            .transpose()?;
        Ok(item)
    }
}

/// The one of `found` that `name` means, when it may be each of them: for a
/// bare name, the one in the file it is read in. A path was written to name
/// another type than that one, so it is not guessed.
fn pick<'a>(mut found: Vec<Found<'a>>, file: &str, name: &str) -> Result<Option<Found<'a>>, Error> {
    if found.len() < 2 {
        return Ok(found.pop());
    }
    let here = |(_, entry): &Found<'_>| entry.file == file && !name.contains("::");
    if let [one] = found.iter().copied().filter(here).collect::<Vec<_>>()[..] {
        return Ok(Some(one));
    }
    let all: Vec<String> = found
        .iter()
        .map(|(krate, entry)| format!("`{}`", whole_name(krate, entry)))
        .collect();
    Err(Error::new(format!(
        "`{name}` may be {}: where it is named, state the module too, or give one of the types \
         another name for the documentation, as `#[arg(spec = \"Name\")]`",
        all.join(" or ")
    )))
}

fn req_str(table: &Table, key: &str) -> Result<String, Error> {
    match table.get(key) {
        Some(Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(Error::new(format!("`{key}` is not a string"))),
        None => Err(Error::new(format!("missing `{key}`"))),
    }
}

fn opt_str(table: &Table, key: &str) -> Result<String, Error> {
    Ok(opt_present(table, key)?.unwrap_or_default())
}

fn opt_present(table: &Table, key: &str) -> Result<Option<String>, Error> {
    match table.get(key) {
        Some(Value::String(text)) => Ok(Some(text.clone())),
        Some(_) => Err(Error::new(format!("`{key}` is not a string"))),
        None => Ok(None),
    }
}

fn flag(table: &Table, key: &str) -> Result<bool, Error> {
    match table.get(key) {
        Some(Value::Boolean(value)) => Ok(*value),
        Some(_) => Err(Error::new(format!("`{key}` is not a boolean"))),
        None => Ok(false),
    }
}

fn value_count(table: &Table) -> Result<usize, Error> {
    match int(table, "values")? {
        None => Ok(1),
        Some(value) if value >= 1 => Ok(usize::try_from(value).unwrap_or(usize::MAX)),
        Some(value) => Err(Error::new(format!("`values` is {value}"))),
    }
}

fn int(table: &Table, key: &str) -> Result<Option<i64>, Error> {
    match table.get(key) {
        Some(Value::Integer(value)) => Ok(Some(*value)),
        Some(_) => Err(Error::new(format!("`{key}` is not an integer"))),
        None => Ok(None),
    }
}

fn strings(table: &Table, key: &str) -> Result<Vec<String>, Error> {
    let mut out = Vec::new();
    for value in array(table, key)? {
        let Some(text) = value.as_str() else {
            return Err(Error::new(format!("`{key}` holds a non-string")));
        };
        out.push(text.to_owned());
    }
    Ok(out)
}

fn chars(table: &Table, key: &str) -> Result<Vec<char>, Error> {
    strings(table, key)?
        .into_iter()
        .map(|text| one(&text, key))
        .collect()
}

fn one_char(table: &Table, key: &str) -> Result<Option<char>, Error> {
    opt_present(table, key)?
        .map(|text| one(&text, key))
        .transpose()
}

fn one(text: &str, key: &str) -> Result<char, Error> {
    let mut chars = text.chars();
    match (chars.next(), chars.next()) {
        (Some(char), None) => Ok(char),
        _ => Err(Error::new(format!("`{key}` is not one character"))),
    }
}

fn array<'a>(table: &'a Table, key: &str) -> Result<&'a [Value], Error> {
    match table.get(key) {
        Some(Value::Array(values)) => Ok(values),
        Some(_) => Err(Error::new(format!("`{key}` is not an array"))),
        None => Ok(&[]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stitched() -> Command {
        Catalog::from_pairs([
            (
                "Cli",
                r#"
                version = 1
                kind = "args"
                ident = "Cli"
                name = "tool"
                about = "A tool."
                subcommand = "Command"
                subcommand_required = true
                help_flag = true
                help_short = true
                flatten = ["Globals"]

                [[item]]
                positional = true
                value_name = "names"
                multiple = true
                help = "Names."
                "#,
            ),
            (
                "Globals",
                r#"
                version = 1
                kind = "args"
                ident = "Globals"

                [[item]]
                short = "v"
                long = "verbose"
                global = true
                help = "Verbose."
                "#,
            ),
            (
                "Command",
                r#"
                version = 1
                kind = "subcommands"
                ident = "Command"

                [[variant]]
                name = "use"
                aliases = ["u"]
                about = "Install."
                ty = "UseArgs"

                [[variant]]
                name = "true"
                about = "Success."
                "#,
            ),
            (
                "UseArgs",
                r#"
                version = 1
                kind = "args"
                ident = "UseArgs"
                subcommand = "UseMore"

                [[item]]
                long = "global"
                value_name = "VER"
                help = "A version."
                choices_ty = "When"
                "#,
            ),
            (
                "UseMore",
                r#"
                version = 1
                kind = "subcommands"
                ident = "UseMore"

                [[variant]]
                name = "add"
                ty = "AddArgs"
                "#,
            ),
            (
                "AddArgs",
                r#"
                version = 1
                kind = "args"
                ident = "AddArgs"
                about = "Add one."
                "#,
            ),
            (
                "When",
                r#"
                version = 1
                kind = "choices"
                ident = "When"
                choices = ["auto", "always"]
                "#,
            ),
        ])
        .unwrap()
        .stitch("Cli")
        .unwrap()
    }

    #[test]
    fn a_variable_a_no_flag_field_reads_is_listed_once() {
        let command = Command {
            items: vec![Item {
                env: Some("BOTH_MODE".to_owned()),
                no_flag: true,
                ..Item::default()
            }],
            env_vars: vec![
                EnvVar {
                    name: "BOTH_MODE".to_owned(),
                    ..EnvVar::default()
                },
                EnvVar {
                    name: "OTHER".to_owned(),
                    ..EnvVar::default()
                },
            ],
            ..Command::default()
        };
        let fields: Vec<_> = command
            .env_fields()
            .filter_map(|item| item.env.as_deref())
            .collect();
        assert_eq!(fields, ["BOTH_MODE"]);
        let listed: Vec<_> = command
            .listed_env_vars()
            .map(|env| env.name.as_str())
            .collect();
        assert_eq!(listed, ["OTHER"]);
    }

    #[test]
    fn order_follows_own_items_then_flattens_then_nested_commands() {
        let command = stitched();
        let names: Vec<_> = command
            .items
            .iter()
            .map(|item| item.value_name.as_deref().or(item.long.as_deref()).unwrap())
            .collect();
        assert_eq!(names, ["names", "verbose"]);
        assert_eq!(command.subcommands.len(), 2);
        assert_eq!(command.subcommands[0].name, "use");
        assert_eq!(command.subcommands[0].aliases, ["u"]);
        let use_cmd = &command.subcommands[0].command;
        assert_eq!(use_cmd.items[0].choices, ["auto", "always"]);
        assert_eq!(use_cmd.subcommands[0].name, "add");
        assert_eq!(use_cmd.subcommands[0].command.about, "Add one.");
        assert!(command.subcommands[1].command.items.is_empty());
    }

    #[test]
    fn a_group_s_members_go_after_the_commands_own_items() {
        let command = Catalog::from_pairs([
            (
                "Cli",
                r#"
                version = 1
                kind = "args"
                ident = "Cli"
                groups = ["Mode"]

                [[item]]
                long = "first"
                help = "One."

                [[item]]
                long = "last"
                help = "Two."
                "#,
            ),
            (
                "Mode",
                r#"
                version = 1
                kind = "group"
                ident = "Mode"

                [[item]]
                long = "fast"
                help = "Fast."

                [[item]]
                short = "s"
                long = "slow"
                value_name = "LEVEL"
                help = "Slow."
                "#,
            ),
        ])
        .unwrap()
        .stitch("Cli")
        .unwrap();
        let names: Vec<_> = command
            .items
            .iter()
            .map(|item| item.long.clone().unwrap())
            .collect();
        assert_eq!(names, ["first", "last", "fast", "slow"]);
        assert_eq!(command.items[3].value_name.as_deref(), Some("LEVEL"));
    }

    #[test]
    fn a_flatten_may_contribute_subcommands() {
        let command = Catalog::from_pairs([
            (
                "Parent",
                r#"
            version = 1
            kind = "args"
            ident = "Parent"
            flatten = ["Child"]
            "#,
            ),
            (
                "Child",
                r#"
            version = 1
            kind = "args"
            ident = "Child"
            subcommand = "Ops"
            "#,
            ),
            (
                "Ops",
                r#"
            version = 1
            kind = "subcommands"
            ident = "Ops"

            [[variant]]
            name = "run"
            "#,
            ),
        ])
        .unwrap()
        .stitch("Parent")
        .unwrap();
        assert_eq!(command.subcommands[0].name, "run");
    }

    #[test]
    fn pages_carry_parent_globals_in_declaration_order() {
        let command = stitched();
        let pages = pages(&command, "tool").unwrap();
        assert_eq!(
            pages
                .iter()
                .map(|page| page.path.join(" "))
                .collect::<Vec<_>>(),
            ["tool", "tool use", "tool use add", "tool true"]
        );
        assert!(
            pages[1]
                .globals
                .iter()
                .any(|global| global.long.as_deref() == Some("verbose"))
        );
        assert!(pages[0].globals.is_empty());
    }

    #[test]
    fn hyphen_joined_paths_that_are_one_file_are_an_error() {
        let command = Catalog::from_pairs([
            (
                "Cli",
                r#"
                version = 1
                kind = "args"
                ident = "Cli"
                subcommand = "Ops"
                "#,
            ),
            (
                "Ops",
                r#"
                version = 1
                kind = "subcommands"
                ident = "Ops"

                [[variant]]
                name = "use"
                ty = "Use"

                [[variant]]
                name = "use-add"
                "#,
            ),
            (
                "Use",
                r#"
                version = 1
                kind = "args"
                ident = "Use"
                subcommand = "More"
                "#,
            ),
            (
                "More",
                r#"
                version = 1
                kind = "subcommands"
                ident = "More"

                [[variant]]
                name = "add"
                "#,
            ),
        ])
        .unwrap()
        .stitch("Cli")
        .unwrap();
        let error = pages(&command, "tool").unwrap_err();
        assert!(error.to_string().contains("tool-use-add"), "{error}");
    }

    #[test]
    fn the_root_is_the_unreferenced_command() {
        let catalog = Catalog::from_pairs([
            (
                "Parent",
                r#"
                version = 1
                kind = "args"
                ident = "Parent"
                flatten = ["Child"]
                subcommand = "Ops"
                "#,
            ),
            (
                "Child",
                r#"
                version = 1
                kind = "args"
                ident = "Child"
                "#,
            ),
            (
                "Ops",
                r#"
                version = 1
                kind = "subcommands"
                ident = "Ops"

                [[variant]]
                name = "run"
                ty = "Child"
                "#,
            ),
        ])
        .unwrap();
        assert_eq!(catalog.root().unwrap(), "Parent");

        let two = Catalog::from_pairs([
            (
                "One",
                r#"
                version = 1
                kind = "args"
                ident = "One"
                "#,
            ),
            (
                "Two",
                r#"
                version = 1
                kind = "args"
                ident = "Two"
                "#,
            ),
        ])
        .unwrap();
        assert_eq!(two.roots(), ["One", "Two"]);
        let error = two.root().unwrap_err();
        assert!(error.to_string().contains("One"), "{error}");
        assert!(error.to_string().contains("Two"), "{error}");
    }

    #[test]
    fn a_name_is_its_own_crate_s_type_first() {
        let args = |ident: &str, rest: &str| {
            format!("version = 1\nkind = \"args\"\nident = \"{ident}\"\n{rest}")
        };
        let mut catalog = Catalog::default();
        for (krate, text) in [
            (
                "app",
                args("Cli", "name = \"app\"\nflatten = [\"Common\", \"Shared\"]"),
            ),
            ("app", args("Common", "[[item]]\nlong = \"mine\"")),
            ("dep", args("Cli", "name = \"dep\"")),
            ("dep", args("Common", "[[item]]\nlong = \"theirs\"")),
            ("dep", args("Shared", "[[item]]\nlong = \"shared\"")),
        ] {
            catalog.insert(krate, krate, &text).unwrap();
        }
        assert_eq!(catalog.roots(), ["app::Cli", "dep::Cli", "dep::Common"]);
        let error = catalog.stitch("Cli").unwrap_err();
        assert!(error.to_string().contains("app::Cli"), "{error}");
        let command = catalog.stitch("app::Cli").unwrap();
        let longs: Vec<_> = command
            .items
            .iter()
            .map(|item| item.long.as_deref().unwrap())
            .collect();
        assert_eq!(longs, ["mine", "shared"]);
    }

    #[test]
    fn a_module_or_the_same_file_tells_two_types_of_one_name_apart() {
        let args = |file: &str, ident: &str, rest: &str| {
            format!("version = 1\nfile = \"{file}\"\nkind = \"args\"\nident = \"{ident}\"\n{rest}")
        };
        let mut catalog = Catalog::default();
        for (krate, text) in [
            (
                "app",
                args(
                    "src/main.rs",
                    "Cli",
                    "flatten = [\"Opts\", \"cli::add::Opts\", \"dep::Opts\"]",
                ),
            ),
            (
                "app",
                args("src/main.rs", "Opts", "[[item]]\nlong = \"main\""),
            ),
            (
                "app",
                args("src/cli/add.rs", "Opts", "[[item]]\nlong = \"add\""),
            ),
            (
                "app",
                args(
                    "src/cli/remove/mod.rs",
                    "Opts",
                    "[[item]]\nlong = \"remove\"",
                ),
            ),
            ("app", args("src/other.rs", "Lost", "flatten = [\"Opts\"]")),
            (
                "dep",
                args("src/lib.rs", "Opts", "[[item]]\nlong = \"dep\""),
            ),
        ] {
            catalog.insert(krate, krate, &text).unwrap();
        }
        let command = catalog.stitch("Cli").unwrap();
        let longs: Vec<_> = command
            .items
            .iter()
            .map(|item| item.long.as_deref().unwrap())
            .collect();
        assert_eq!(longs, ["main", "add", "dep"]);
        // `Lost` may mean any `Opts`, the one nothing else names too.
        assert_eq!(catalog.roots(), ["Cli", "Lost"]);
        let one = catalog.stitch("app::src::cli::remove::Opts").unwrap();
        assert_eq!(one.items[0].long.as_deref(), Some("remove"));
        assert_eq!(
            catalog.stitch("remove::Opts").unwrap().items[0]
                .long
                .as_deref(),
            Some("remove")
        );
        // No module, and no `Opts` in the file that names it: any of three.
        let error = catalog.stitch("Lost").unwrap_err().to_string();
        assert!(error.contains("`Opts` may be"), "{error}");
        assert!(error.contains("app::src::cli::add::Opts"), "{error}");
        assert!(!error.contains("dep::"), "{error}");
    }

    #[test]
    fn a_path_is_the_type_of_its_modules_before_one_below_them() {
        let args = |file: &str, ident: &str, rest: &str| {
            format!("version = 1\nfile = \"{file}\"\nkind = \"args\"\nident = \"{ident}\"\n{rest}")
        };
        let mut catalog = Catalog::default();
        for text in [
            args("src/cli.rs", "Opts", "[[item]]\nlong = \"common\""),
            args("src/cli/add.rs", "Opts", "[[item]]\nlong = \"own\""),
            args("src/cli/remove.rs", "Opts", "[[item]]\nlong = \"other\""),
            // In a file with an `Opts` of its own, the path names another.
            args(
                "src/cli/add.rs",
                "Above",
                "flatten = [\"crate::cli::Opts\"]",
            ),
            args(
                "src/cli/add.rs",
                "Same",
                "flatten = [\"crate::src::cli::add::Opts\"]",
            ),
            args("src/cli/add.rs", "Bare", "flatten = [\"Opts\"]"),
            // From the crate alone, it may be each of the three.
            args("src/cli/add.rs", "Rooted", "flatten = [\"crate::Opts\"]"),
        ] {
            catalog.insert("app", "app", &text).unwrap();
        }
        let long = |root: &str| {
            let command = catalog
                .stitch(root)
                .unwrap_or_else(|error| panic!("{error}"));
            command.items[0].long.clone().unwrap()
        };
        assert_eq!(long("Above"), "common");
        assert_eq!(long("Same"), "own");
        assert_eq!(long("Bare"), "own");
        assert_eq!(long("cli::Opts"), "common");
        let error = catalog.stitch("Rooted").unwrap_err().to_string();
        assert!(error.contains("`crate::Opts` may be"), "{error}");
        assert_eq!(catalog.roots(), ["Above", "Bare", "Rooted", "Same"]);
    }

    #[test]
    fn a_name_two_crates_have_is_this_crate_s_only_where_that_is_sure() {
        let frag = |file: &str, kind: &str, ident: &str, rest: &str| {
            format!(
                "version = 1\nfile = \"{file}\"\nkind = \"{kind}\"\nident = \"{ident}\"\n{rest}"
            )
        };
        let load = |flatten: &str, mode: &str| {
            let mut catalog = Catalog::default();
            let item = format!("[[item]]\nlong = \"mode\"\nchoices_ty = \"{mode}\"");
            for (krate, text) in [
                (
                    "app",
                    frag(
                        "src/main.rs",
                        "args",
                        "Cli",
                        &format!("flatten = [\"{flatten}\"]\n{item}"),
                    ),
                ),
                (
                    "app",
                    frag("src/sub.rs", "args", "Opts", "[[item]]\nlong = \"mine\""),
                ),
                ("app", frag("src/sub.rs", "args", "Mode", "")),
                (
                    "dep",
                    frag("src/lib.rs", "args", "Opts", "[[item]]\nlong = \"theirs\""),
                ),
                (
                    "dep",
                    frag(
                        "src/lib.rs",
                        "choices",
                        "Mode",
                        "choices = [\"fast\", \"slow\"]",
                    ),
                ),
            ] {
                catalog.insert(krate, krate, &text).unwrap();
            }
            catalog
        };
        let longs = |catalog: &Catalog| {
            let command = catalog.stitch("Cli").unwrap();
            let longs: Vec<_> = command
                .items
                .iter()
                .map(|item| item.long.clone().unwrap())
                .collect();
            (longs, command.items[0].choices.clone())
        };
        // `use dep::Opts` or `use sub::Opts`: the name alone does not say.
        let error = load("Opts", "Mode").stitch("Cli").unwrap_err().to_string();
        assert!(
            error.contains("`app::src::sub::Opts` or a type of `dep`"),
            "{error}"
        );
        assert_eq!(load("Opts", "Mode").roots(), ["Cli", "Mode"]);
        // A struct named as the value's type is not its choices.
        let choices = ["fast".to_owned(), "slow".to_owned()];
        assert_eq!(
            longs(&load("crate::sub::Opts", "Mode")),
            (vec!["mode".into(), "mine".into()], choices.to_vec())
        );
        assert_eq!(longs(&load("sub::Opts", "dep::Mode")).0, ["mode", "mine"]);
        assert_eq!(longs(&load("dep::Opts", "Mode")).0, ["mode", "theirs"]);
        // `Mode` with no `use` that names it: the enum of another file, or not.
        let error = load("dep::Opts", "?::Mode")
            .stitch("Cli")
            .unwrap_err()
            .to_string();
        assert!(
            error.contains("may be `dep::src::lib::Mode`, or a type that has no choices"),
            "{error}"
        );
        // A path from a crate's root is wherever that crate brings the type out.
        assert_eq!(
            longs(&load("crate::prelude::Opts", "dep::prelude::Mode")),
            (vec!["mode".into(), "mine".into()], choices.to_vec())
        );
        assert_eq!(longs(&load("dep::Opts", "std::net::Mode")).1, [""; 0]);
        // The library's own shells, and a program's when it has an enum of the name.
        let shells = load("dep::Opts", "Shell");
        assert_eq!(longs(&shells).1.len(), 5);
        let mut own = load("dep::Opts", "Shell");
        let text = frag("src/sub.rs", "choices", "Shell", "choices = [\"sh\"]");
        own.insert("app", "app", &text).unwrap();
        assert_eq!(longs(&own).1, ["sh"]);
    }

    #[test]
    fn a_subcommand_enum_nothing_names_is_the_program() {
        let catalog = Catalog::from_pairs([
            (
                "Tool",
                r#"
                version = 1
                kind = "subcommands"
                ident = "Tool"
                about = "A tool."

                [[variant]]
                name = "run"
                ty = "Run"
                "#,
            ),
            (
                "Run",
                r#"
                version = 1
                kind = "args"
                ident = "Run"
                "#,
            ),
        ])
        .unwrap();
        assert_eq!(catalog.root().unwrap(), "Tool");
        let command = catalog.stitch("Tool").unwrap();
        assert_eq!(command.about, "A tool.");
        assert!(command.subcommand_required);
        assert_eq!(
            command.usage(&["tool".to_owned()]),
            "tool [OPTIONS] <COMMAND>"
        );
    }

    #[test]
    fn a_cycle_is_an_error_and_a_missing_vocabulary_is_too() {
        let catalog = Catalog::from_pairs([
            (
                "Parent",
                r#"
                version = 1
                kind = "args"
                ident = "Parent"
                flatten = ["Child"]
                "#,
            ),
            (
                "Child",
                r#"
                version = 1
                kind = "args"
                ident = "Child"
                flatten = ["Parent"]
                "#,
            ),
        ])
        .unwrap();
        let error = catalog.stitch("Parent").unwrap_err();
        assert!(error.to_string().contains("refers to itself"), "{error}");

        let missing = Catalog::from_pairs([(
            "Flag",
            r#"
            version = 1
            kind = "args"
            ident = "Flag"

            [[item]]
            long = "z"
            keywords = "Missing"
            "#,
        )])
        .unwrap();
        let error = missing.stitch("Flag").unwrap_err();
        assert!(
            error.to_string().contains("no fragment named `Missing`"),
            "{error}"
        );
    }

    #[test]
    fn a_sentence_after_a_description_follows_a_period() {
        let after = |text: &str| {
            let mut text = text.to_owned();
            super::append_sentence(&mut text, "The default.");
            text
        };
        assert_eq!(after("For people"), "For people. The default.");
        assert_eq!(after("For people."), "For people. The default.");
        assert_eq!(after("[default: 4]"), "[default: 4] The default.");
        assert_eq!(after("One.\n\nTwo"), "One.\n\nTwo.\nThe default.");
        assert_eq!(after(""), "The default.");
    }

    #[test]
    fn value_names_name_each_word_of_the_synopsis() {
        let point = Item {
            long: Some("point".to_owned()),
            value_name: Some("POINT".to_owned()),
            values: 2,
            value_names: vec!["X".to_owned(), "Y".to_owned()],
            ..Item::default()
        };
        assert_eq!(point.synopsis(), "--point <X> <Y>");
    }

    #[test]
    fn synopsis_follows_help_and_an_open_choice_stays_empty() {
        let command = Catalog::from_pairs([(
            "Tool",
            r#"
            version = 1
            kind = "args"
            ident = "Tool"
            long_only = true
            package_version = "1.2.3"

            [[item]]
            short = "f"
            long = "force"
            aliases = ["really"]
            visible_aliases = ["push"]
            negate = "no-force"
            value_name = "MODE"
            require_equals = true
            choices_ty = "String"
            help = "Force it."
            default = "on"
            prefix = true

            [[item]]
            positional = true
            required = true
            multiple = true
            value_name = "FILE"

            [[item]]
            long = "tag"
            multiple = true
            more_values = true
            value_name = "TAG"
            "#,
        )])
        .unwrap()
        .stitch("Tool")
        .unwrap();
        assert_eq!(command.package_version.as_deref(), Some("1.2.3"));
        assert_eq!(
            command.items[0].synopsis(),
            "-f, --force, --push / --no-force=<MODE>"
        );
        assert!(command.items[0].choices.is_empty());
        assert_eq!(command.items[1].synopsis(), "<FILE>...");
        assert_eq!(command.items[2].synopsis(), "--tag <TAG>...");
        assert_eq!(
            command.notes(),
            ["A long option may also be spelled with one dash."]
        );
        assert_eq!(
            command.items[0].description(),
            "Force it. [default: on] The rest of the word is the value."
        );
    }
}
