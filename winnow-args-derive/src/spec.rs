//! One TOML fragment per derived type, when `WINNOW_ARGS_SPEC` names a directory.
//!
//! The derives expand to a constant that reads the variable, so Cargo
//! compiles the crate again when its value changes. The directory is an
//! absolute path, and one Cargo does not watch (`target/spec`).

use std::collections::HashMap;
use std::path::Component;
use std::path::Path;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::PoisonError;

use proc_macro2::Delimiter;
use proc_macro2::Span;
use proc_macro2::TokenStream;
use proc_macro2::TokenTree;

/// Whether this compilation should write fragments.
pub(crate) fn enabled() -> bool {
    dir().is_some()
}

fn dir() -> Option<PathBuf> {
    let dir = std::env::var_os("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty())?;
    // An editor's macro server expands a type again at each edit, for no
    // build: with the variable in its environment it writes nothing.
    let editor = std::env::current_exe().is_ok_and(|exe| {
        exe.file_stem()
            .is_some_and(|name| name.to_string_lossy().starts_with("rust-analyzer"))
    });
    (!editor).then(|| PathBuf::from(dir))
}

#[derive(Default)]
pub(crate) struct ArgsDoc {
    pub ident: String,
    pub name: String,
    pub about: String,
    pub long_about: String,
    pub after_help: String,
    pub after_long_help: String,
    pub before_help: String,
    pub before_long_help: String,
    /// Usage lines in place of the made one.
    pub usage: String,
    pub package_version: Option<String>,
    /// The authors, `:` between several, as Cargo has them.
    pub author: Option<String>,
    pub items: Vec<ItemDoc>,
    pub flatten: Vec<String>,
    /// A group's name, filed under `ArgGroup`; its members go last, as in help.
    pub groups: Vec<String>,
    pub sequence: Option<String>,
    pub subcommand: Option<String>,
    pub subcommand_required: bool,
    pub help_flag: bool,
    pub help_short: bool,
    pub brief_help: bool,
    pub long_only: bool,
    pub unknown_flags_value: bool,
    pub multicall: bool,
    pub default_subcommand: Option<String>,
    /// Each a line, its header and what it does.
    pub examples: Vec<[String; 3]>,
    /// Each a title and the paragraph under it.
    pub headings: Vec<(String, String)>,
    pub surface: Option<String>,
    pub available_if: Vec<String>,
    pub effect: Option<String>,
    pub outputs: Vec<OutputDoc>,
    /// Each a status and what it means.
    pub exit_codes: Vec<(u8, String)>,
    /// Each an environment variable the command documents but no flag reads.
    pub env_vars: Vec<EnvDoc>,
}

/// A documented environment variable: `env("NAME", …)` on a command.
#[derive(Default)]
pub(crate) struct EnvDoc {
    pub name: String,
    pub help: String,
    pub long_help: String,
    pub default_note: String,
    pub deprecated: Option<(String, Option<String>, Option<String>)>,
    pub hide: bool,
    pub in_short_help: bool,
    pub choices: Vec<String>,
    pub choice_help: Vec<String>,
    pub hide_choices: bool,
}

/// A form a command's output takes.
pub(crate) struct OutputDoc {
    pub name: String,
    pub default: bool,
    pub framing: String,
    pub help: String,
}

#[derive(Default)]
pub(crate) struct VariantDoc {
    pub name: String,
    pub aliases: Vec<String>,
    /// The spellings help does not show.
    pub hidden_aliases: Vec<String>,
    pub about: String,
    /// The whole description of a variant with no type of its own.
    pub long_about: String,
    pub hide: bool,
    pub surface: Option<String>,
    pub available_if: Vec<String>,
    pub ty: Option<String>,
    /// `(message, warn_at, remove_at)`.
    pub deprecated: Option<(String, Option<String>, Option<String>)>,
}

#[derive(Default)]
pub(crate) struct ItemDoc {
    pub short: Option<char>,
    pub more_shorts: Vec<char>,
    pub plus: Option<char>,
    pub long: Option<String>,
    pub aliases: Vec<String>,
    /// Long names help lists after `long`.
    pub visible_aliases: Vec<String>,
    /// A placeholder for each value of a flag that takes several.
    pub value_names: Vec<String>,
    pub negate: Option<String>,
    pub value_name: Option<String>,
    pub help: String,
    pub long_help: String,
    pub heading: Option<String>,
    pub surface: Option<String>,
    pub available_if: Vec<String>,
    pub hide: bool,
    pub positional: bool,
    pub required: bool,
    pub multiple: bool,
    pub trailing: bool,
    pub default: Option<String>,
    pub env: Option<String>,
    pub choices: Vec<String>,
    pub choice_help: Vec<String>,
    pub hide_choices: bool,
    pub choices_open: bool,
    pub env_fallback: Vec<String>,
    pub deprecated_env: Vec<String>,
    /// `(message, warn_at, remove_at)`.
    pub deprecated: Option<(String, Option<String>, Option<String>)>,
    /// Read from `env` only.
    pub no_flag: bool,
    pub choices_ty: Option<String>,
    pub require_equals: bool,
    pub global: bool,
    pub optional_value: bool,
    /// Zero and one are both one word, and are not written.
    pub values: usize,
    pub more_values: bool,
    pub two_dashes: bool,
    pub prefix: bool,
    pub stop_flags: bool,
    pub keywords: Option<String>,
    /// `[kind, text]` for each `note` and `warning`, in order.
    pub admonitions: Vec<[String; 2]>,
    pub effect: Option<String>,
}

pub(crate) fn write_args(span: Span, doc: &ArgsDoc) -> syn::Result<()> {
    write_at(span, &doc.ident, &args_toml(doc))
}

/// A `Subcommand` enum, for its fragment.
pub(crate) struct SubsDoc<'a> {
    pub about: &'a str,
    pub long_about: &'a str,
    pub variants: &'a [VariantDoc],
    /// A word that names no variant is an external subcommand.
    pub external: bool,
    pub multicall: bool,
}

pub(crate) fn write_subcommands(span: Span, ident: &str, doc: &SubsDoc<'_>) -> syn::Result<()> {
    let mut out = String::new();
    header(&mut out, "subcommands", ident);
    field(&mut out, "about", doc.about);
    field(&mut out, "long_about", doc.long_about);
    flag(&mut out, "external", doc.external);
    flag(&mut out, "multicall", doc.multicall);
    for variant in doc.variants {
        out.push('\n');
        out.push_str("[[variant]]\n");
        field(&mut out, "name", &variant.name);
        strings(&mut out, "aliases", &variant.aliases);
        strings(&mut out, "hidden_aliases", &variant.hidden_aliases);
        field(&mut out, "about", &variant.about);
        field(&mut out, "long_about", &variant.long_about);
        flag(&mut out, "hide", variant.hide);
        opt(&mut out, "surface", &variant.surface);
        strings(&mut out, "available_if", &variant.available_if);
        deprecated(&mut out, &variant.deprecated);
        opt(&mut out, "ty", &variant.ty);
    }
    write_at(span, ident, &out)
}

pub(crate) fn write_occurrence(span: Span, ident: &str, items: &[ItemDoc]) -> syn::Result<()> {
    let mut out = String::new();
    header(&mut out, "occurrence", ident);
    for item in items {
        out.push('\n');
        out.push_str(&item_toml(item));
    }
    write_at(span, ident, &out)
}

/// An `ArgGroup` enum, for its fragment: one row a member.
pub(crate) fn write_group(span: Span, ident: &str, items: &[ItemDoc]) -> syn::Result<()> {
    let mut out = String::new();
    header(&mut out, "group", ident);
    for item in items {
        out.push('\n');
        out.push_str(&item_toml(item));
    }
    write_at(span, ident, &out)
}

pub(crate) fn write_choices(
    span: Span,
    ident: &str,
    choices: &[String],
    help: &[String],
) -> syn::Result<()> {
    let mut out = String::new();
    header(&mut out, "choices", ident);
    strings(&mut out, "choices", choices);
    strings(&mut out, "help", help);
    write_at(span, ident, &out)
}

fn args_toml(doc: &ArgsDoc) -> String {
    let mut out = String::new();
    header(&mut out, "args", &doc.ident);
    field(&mut out, "name", &doc.name);
    field(&mut out, "about", &doc.about);
    field(&mut out, "long_about", &doc.long_about);
    field(&mut out, "after_help", &doc.after_help);
    field(&mut out, "after_long_help", &doc.after_long_help);
    field(&mut out, "before_help", &doc.before_help);
    field(&mut out, "before_long_help", &doc.before_long_help);
    field(&mut out, "usage", &doc.usage);
    opt(&mut out, "surface", &doc.surface);
    strings(&mut out, "available_if", &doc.available_if);
    opt(&mut out, "package_version", &doc.package_version);
    opt(&mut out, "author", &doc.author);
    strings(&mut out, "flatten", &doc.flatten);
    strings(&mut out, "groups", &doc.groups);
    opt(&mut out, "sequence", &doc.sequence);
    opt(&mut out, "subcommand", &doc.subcommand);
    flag(&mut out, "subcommand_required", doc.subcommand_required);
    flag(&mut out, "help_flag", doc.help_flag);
    flag(&mut out, "help_short", doc.help_short);
    flag(&mut out, "brief_help", doc.brief_help);
    flag(&mut out, "long_only", doc.long_only);
    flag(&mut out, "unknown_flags_value", doc.unknown_flags_value);
    flag(&mut out, "multicall", doc.multicall);
    opt(&mut out, "default_subcommand", &doc.default_subcommand);
    opt(&mut out, "effect", &doc.effect);
    for item in &doc.items {
        out.push('\n');
        out.push_str(&item_toml(item));
    }
    for [code, header, help] in &doc.examples {
        out.push_str("\n[[example]]\n");
        pair(&mut out, "code", code);
        field(&mut out, "header", header);
        field(&mut out, "help", help);
    }
    for (title, help) in &doc.headings {
        out.push_str("\n[[heading]]\n");
        pair(&mut out, "title", title);
        field(&mut out, "help", help);
    }
    for output in &doc.outputs {
        out.push_str("\n[[output]]\n");
        pair(&mut out, "name", &output.name);
        flag(&mut out, "default", output.default);
        field(&mut out, "framing", &output.framing);
        field(&mut out, "help", &output.help);
    }
    for (code, help) in &doc.exit_codes {
        out.push_str("\n[[exit_code]]\n");
        out.push_str(&format!("code = {code}\n"));
        field(&mut out, "help", help);
    }
    for env in &doc.env_vars {
        out.push_str("\n[[env]]\n");
        pair(&mut out, "name", &env.name);
        field(&mut out, "help", &env.help);
        field(&mut out, "long_help", &env.long_help);
        field(&mut out, "default_note", &env.default_note);
        deprecated(&mut out, &env.deprecated);
        flag(&mut out, "hide", env.hide);
        flag(&mut out, "in_short_help", env.in_short_help);
        strings(&mut out, "choices", &env.choices);
        strings(&mut out, "choice_help", &env.choice_help);
        flag(&mut out, "hide_choices", env.hide_choices);
    }
    out
}

fn item_toml(item: &ItemDoc) -> String {
    let mut out = String::from("[[item]]\n");
    opt_char(&mut out, "short", item.short);
    chars(&mut out, "more_shorts", &item.more_shorts);
    opt_char(&mut out, "plus", item.plus);
    opt(&mut out, "long", &item.long);
    strings(&mut out, "aliases", &item.aliases);
    strings(&mut out, "visible_aliases", &item.visible_aliases);
    strings(&mut out, "value_names", &item.value_names);
    opt(&mut out, "negate", &item.negate);
    opt(&mut out, "value_name", &item.value_name);
    field(&mut out, "help", &item.help);
    field(&mut out, "long_help", &item.long_help);
    opt(&mut out, "heading", &item.heading);
    opt(&mut out, "surface", &item.surface);
    strings(&mut out, "available_if", &item.available_if);
    flag(&mut out, "hide", item.hide);
    flag(&mut out, "positional", item.positional);
    flag(&mut out, "required", item.required);
    flag(&mut out, "multiple", item.multiple);
    flag(&mut out, "trailing", item.trailing);
    opt(&mut out, "default", &item.default);
    opt(&mut out, "env", &item.env);
    strings(&mut out, "choices", &item.choices);
    strings(&mut out, "choice_help", &item.choice_help);
    flag(&mut out, "hide_choices", item.hide_choices);
    flag(&mut out, "choices_open", item.choices_open);
    strings(&mut out, "env_fallback", &item.env_fallback);
    strings(&mut out, "deprecated_env", &item.deprecated_env);
    deprecated(&mut out, &item.deprecated);
    flag(&mut out, "no_flag", item.no_flag);
    opt(&mut out, "choices_ty", &item.choices_ty);
    flag(&mut out, "require_equals", item.require_equals);
    flag(&mut out, "global", item.global);
    flag(&mut out, "optional_value", item.optional_value);
    if item.values > 1 {
        out.push_str("values = ");
        out.push_str(&item.values.to_string());
        out.push('\n');
    }
    flag(&mut out, "more_values", item.more_values);
    flag(&mut out, "two_dashes", item.two_dashes);
    flag(&mut out, "prefix", item.prefix);
    flag(&mut out, "stop_flags", item.stop_flags);
    opt(&mut out, "keywords", &item.keywords);
    pairs(&mut out, "admonitions", &item.admonitions);
    opt(&mut out, "effect", &item.effect);
    out
}

fn header(out: &mut String, kind: &str, ident: &str) {
    out.push_str("version = 1\n");
    field(out, "kind", kind);
    field(out, "ident", ident);
}

/// Text that is absent when empty.
fn field(out: &mut String, key: &str, value: &str) {
    if !value.is_empty() {
        pair(out, key, value);
    }
}

/// Text that may be present and empty: `default = ""` is a default.
fn opt(out: &mut String, key: &str, value: &Option<String>) {
    if let Some(value) = value {
        pair(out, key, value);
    }
}

fn pair(out: &mut String, key: &str, value: &str) {
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&quote_basic(value));
    out.push('\n');
}

fn flag(out: &mut String, key: &str, value: bool) {
    if value {
        out.push_str(key);
        out.push_str(" = true\n");
    }
}

fn opt_char(out: &mut String, key: &str, value: Option<char>) {
    if let Some(value) = value {
        pair(out, key, &value.to_string());
    }
}

fn chars(out: &mut String, key: &str, values: &[char]) {
    let owned: Vec<String> = values.iter().map(char::to_string).collect();
    strings(out, key, &owned);
}

/// `deprecated = "…"` (empty when no reason is given), and its releases.
fn deprecated(out: &mut String, doc: &Option<(String, Option<String>, Option<String>)>) {
    let Some((message, warn_at, remove_at)) = doc else {
        return;
    };
    pair(out, "deprecated", message);
    opt(out, "deprecated_warn_at", warn_at);
    opt(out, "deprecated_remove_at", remove_at);
}

fn pairs(out: &mut String, key: &str, values: &[[String; 2]]) {
    if values.is_empty() {
        return;
    }
    out.push_str(key);
    out.push_str(" = [");
    for (index, [first, second]) in values.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push('[');
        out.push_str(&quote_basic(first));
        out.push_str(", ");
        out.push_str(&quote_basic(second));
        out.push(']');
    }
    out.push_str("]\n");
}

fn strings(out: &mut String, key: &str, values: &[String]) {
    if values.is_empty() {
        return;
    }
    out.push_str(key);
    out.push_str(" = [");
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        out.push_str(&quote_basic(value));
    }
    out.push_str("]\n");
}

/// A TOML basic string, so `true`, `no` and `4` stay text.
fn quote_basic(text: &str) -> String {
    let mut out = String::from("\"");
    for char in text.chars() {
        match char {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            char if char.is_control() => {
                out.push_str(&format!("\\u{:04X}", u32::from(char)));
            }
            char => out.push(char),
        }
    }
    out.push('"');
    out
}

/// Fragments this process has written, by directory, source file and name.
/// A second body under one of them is a second type filed there.
static WRITTEN: Mutex<Option<HashMap<Filed, String>>> = Mutex::new(None);

/// A fragment's directory, source file and name.
type Filed = (String, String, String);

/// Where a type is: the directory of its crate's fragments, its source file
/// from the package's directory, and its modules, both with `/` between
/// their parts. Two types of one name are told apart by them.
struct Place {
    target: String,
    file: String,
    module: String,
}

fn place(span: Span) -> Place {
    // A library and a binary of one package have one crate name, and may each
    // have a type of one name: the binary's directory says which it is.
    let mut target = std::env::var("CARGO_CRATE_NAME").unwrap_or_else(|_| "_".to_owned());
    if std::env::var_os("CARGO_BIN_NAME").is_some() {
        target.push_str("-bin");
    }
    let local = span.unwrap().local_file().unwrap_or_default();
    let local = std::path::absolute(&local).unwrap_or(local);
    let parts = normal(&local);
    let package = std::env::var_os("CARGO_MANIFEST_DIR").map(|dir| normal(Path::new(&dir)));
    // A file outside the package (`path = "../examples/x.rs"`) is told from
    // where the two part ways.
    let shared = package.map_or(0, |package| {
        let same = parts.iter().zip(&package).take_while(|(a, b)| a == b);
        same.count().min(parts.len().saturating_sub(1))
    });
    let parts = &parts[shared..];
    // `cli/add.rs` and `cli/add/mod.rs` are both the module `cli::add`.
    let mut modules = parts.to_vec();
    if let Some(last) = modules.pop() {
        let stem = last
            .rsplit_once('.')
            .map_or(last.as_str(), |(stem, _)| stem);
        if stem != "mod" {
            modules.push(stem.to_owned());
        }
    }
    let ident = span.unwrap().source_text().unwrap_or_default();
    let around = inline_modules(&local, ident.trim_start_matches("r#"));
    modules.extend(
        around
            .iter()
            .flatten()
            .filter(|part| !is_block(part))
            .cloned(),
    );
    *AROUND.lock().unwrap_or_else(PoisonError::into_inner) =
        around.map(|around| (around, modules.clone()));
    Place {
        target,
        file: parts.join("/"),
        module: modules.join("/"),
    }
}

/// What a source file says of the names in it. A derive is given its type
/// and not what is around it, so the file is read for the rest.
#[derive(Default)]
struct Names {
    /// The types the file declares, with the blocks of the file around each,
    /// and whether it has a derive of this crate: one entry a declaration.
    /// A `mod name { … }` is its name, any other block (a function's body)
    /// a mark of its own, `{` and a number.
    declared: HashMap<String, Vec<(Vec<String>, bool)>>,
    /// The names its `use` lines bring in, by the blocks around the `use`,
    /// with the path of each: none for a name two of them bring in from
    /// different places.
    imported: Imported,
    /// The blocks marked so far.
    blocks: usize,
}

/// Whether a part of a scope is a block's mark, not a module.
fn is_block(part: &str) -> bool {
    part.starts_with('{')
}

type Imported = HashMap<(Vec<String>, String), Option<Vec<String>>>;

/// The `mod name { … }` blocks around the type being derived, when its file
/// says which they are, and all its modules: what the names its fields write
/// are read in.
static AROUND: Mutex<Option<(Vec<String>, Vec<String>)>> = Mutex::new(None);

static NAMES: Mutex<Option<HashMap<PathBuf, Names>>> = Mutex::new(None);

fn names<T>(file: &Path, read: impl FnOnce(&Names) -> T) -> T {
    let mut files = NAMES.lock().unwrap_or_else(PoisonError::into_inner);
    let names = files
        .get_or_insert_default()
        .entry(file.to_owned())
        .or_insert_with(|| {
            let mut names = Names::default();
            let tokens = std::fs::read_to_string(file)
                .ok()
                .and_then(|text| text.parse::<TokenStream>().ok());
            declare(tokens.unwrap_or_default(), &mut Vec::new(), &mut names);
            names
        });
    read(names)
}

/// The modules written in `file` around the type `ident`, when one of its
/// declarations is the derived one: the only one with a derive of this
/// crate, or the only one.
fn inline_modules(file: &Path, ident: &str) -> Option<Vec<String>> {
    names(file, |names| {
        let declared = names.declared.get(ident)?;
        let derived: Vec<_> = declared.iter().filter(|(_, derived)| *derived).collect();
        match (derived.as_slice(), declared.as_slice()) {
            ([(once, _)], _) | ([], [(once, _)]) => Some(once.clone()),
            _ => None,
        }
    })
}

/// The modules `self` and `super` are, in the path of a field of the type
/// being derived: its own, and those above. None where they are not known,
/// or where `super` is the crate's root, whose file no fragment says.
pub(crate) fn above(supers: usize) -> Option<Vec<String>> {
    let around = AROUND.lock().unwrap_or_else(PoisonError::into_inner);
    let (_, modules) = around.as_ref()?;
    let kept = modules.len().checked_sub(supers)?;
    (kept >= 2).then(|| modules[..kept].to_vec())
}

/// Where a type written as one bare name is from.
pub(crate) enum Origin {
    /// The file that names it declares it.
    Here,
    /// A `use` of that file brings it in by name, from this path.
    Imported(Vec<String>),
    /// Neither: a glob import, the prelude, a type parameter, an alias.
    Unknown,
}

/// Where the bare `name` at `span` is from, read where the type being
/// derived is: in the same `mod name { … }` blocks of its file.
pub(crate) fn origin(span: Span, name: &str) -> Origin {
    let around = AROUND.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((around, _)) = around.as_ref() else {
        return Origin::Unknown;
    };
    let local = span.unwrap().local_file().unwrap_or_default();
    let local = std::path::absolute(&local).unwrap_or(local);
    names(&local, |names| {
        // A block sees what it declares and imports, then what the blocks
        // around it do, up to its module; a module sees only its own.
        let mut scope = around.clone();
        loop {
            let here = |declared: &Vec<(Vec<String>, bool)>| {
                declared.iter().any(|(inside, _)| *inside == scope)
            };
            if names.declared.get(name).is_some_and(here) {
                return Origin::Here;
            }
            match names.imported.get(&(scope.clone(), name.to_owned())) {
                Some(Some(path)) => return Origin::Imported(path.clone()),
                Some(None) => return Origin::Unknown,
                None => {}
            }
            if !scope.last().is_some_and(|part| is_block(part)) {
                return Origin::Unknown;
            }
            scope.pop();
        }
    })
}

fn unraw(ident: &proc_macro2::Ident) -> String {
    ident.to_string().trim_start_matches("r#").to_owned()
}

/// Whether an attribute's tokens have a `derive(…)` that names a derive of
/// this crate, by itself or in a `cfg_attr`.
fn derives(attribute: TokenStream) -> bool {
    let mut tokens = attribute.into_iter().peekable();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Ident(word) if word == "derive" => {
                if let Some(TokenTree::Group(list)) = tokens.peek() {
                    let ours = |token: TokenTree| {
                        matches!(token, TokenTree::Ident(name)
                            if ["Args", "Subcommand", "ValueEnum", "Occurrence"]
                                .iter()
                                .any(|ours| name == ours))
                    };
                    if list.stream().into_iter().any(ours) {
                        return true;
                    }
                }
            }
            TokenTree::Group(group) if derives(group.stream()) => return true,
            _ => {}
        }
    }
    false
}

fn declare(tokens: TokenStream, inside: &mut Vec<String>, names: &mut Names) {
    let mut tokens = tokens.into_iter().peekable();
    // Whether the attributes read since the last item have such a derive.
    let mut derived = false;
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Punct(hash) if hash.as_char() == '#' => {
                if let Some(TokenTree::Group(attribute)) = tokens.peek()
                    && attribute.delimiter() == Delimiter::Bracket
                {
                    derived |= derives(attribute.stream());
                    tokens.next();
                }
            }
            TokenTree::Punct(end) if end.as_char() == ';' => derived = false,
            TokenTree::Ident(word) if word == "mod" => {
                let Some(TokenTree::Ident(name)) = tokens.next() else {
                    continue;
                };
                if let Some(TokenTree::Group(body)) = tokens.peek()
                    && body.delimiter() == Delimiter::Brace
                {
                    inside.push(unraw(&name));
                    declare(body.stream(), inside, names);
                    inside.pop();
                    tokens.next();
                }
            }
            TokenTree::Ident(word) if word == "struct" || word == "enum" => {
                if let Some(TokenTree::Ident(name)) = tokens.peek() {
                    let declared = names.declared.entry(unraw(name)).or_default();
                    declared.push((inside.clone(), derived));
                }
                derived = false;
            }
            // `impl Sized + use<'a>` is no import.
            TokenTree::Ident(word)
                if word == "use"
                    && !matches!(tokens.peek(), Some(TokenTree::Punct(p)) if p.as_char() == '<') =>
            {
                let ends =
                    |token: &TokenTree| matches!(token, TokenTree::Punct(p) if p.as_char() == ';');
                let tree: Vec<TokenTree> =
                    tokens.by_ref().take_while(|token| !ends(token)).collect();
                import(&tree, Vec::new(), inside, &mut names.imported);
            }
            // A body ends its item; `pub(crate)` does not. A block's `use`
            // lines are its own.
            TokenTree::Group(group) if group.delimiter() == Delimiter::Brace => {
                derived = false;
                names.blocks += 1;
                inside.push(format!("{{{}", names.blocks));
                declare(group.stream(), inside, names);
                inside.pop();
            }
            TokenTree::Group(group) => declare(group.stream(), inside, names),
            _ => {}
        }
    }
}

/// One `use` tree: `a::b::{c, d as e, f::*}` brings in `c` and `e`.
fn import(tree: &[TokenTree], mut path: Vec<String>, inside: &[String], imported: &mut Imported) {
    let mut bring = |name: String, path: Vec<String>| {
        imported
            .entry((inside.to_vec(), name))
            .and_modify(|other| {
                if other.as_ref() != Some(&path) {
                    *other = None;
                }
            })
            .or_insert(Some(path));
    };
    let mut tokens = tree.iter();
    while let Some(token) = tokens.next() {
        match token {
            TokenTree::Ident(word) if word == "as" => {
                if let Some(TokenTree::Ident(name)) = tokens.next() {
                    bring(unraw(name), path);
                }
                return;
            }
            TokenTree::Ident(name) => path.push(unraw(name)),
            TokenTree::Group(group) => {
                let inner: Vec<TokenTree> = group.stream().into_iter().collect();
                let comma =
                    |token: &TokenTree| matches!(token, TokenTree::Punct(p) if p.as_char() == ',');
                for tree in inner.split(comma) {
                    import(tree, path.clone(), inside, imported);
                }
                return;
            }
            // A glob names nothing.
            TokenTree::Punct(punct) if punct.as_char() == '*' => return,
            _ => {}
        }
    }
    // `a::{self}` is `a`.
    if path.last().is_some_and(|last| last == "self") {
        path.pop();
    }
    if let Some(name) = path.last().cloned() {
        bring(name, path);
    }
}

/// What a derived type's `SPEC` constant holds in a documentation build:
/// `CRATE:MODULES:Name`, for the check where a field names the type. Any
/// other build has the name alone, and no file is read for it.
pub(crate) fn identity(span: Span, filed: &str) -> String {
    if !enabled() {
        return filed.to_owned();
    }
    let place = place(span);
    format!("{}:{}:{filed}", place.target, place.module)
}

/// The names in a path, `..` followed.
fn normal(path: &Path) -> Vec<String> {
    let mut parts = Vec::new();
    for part in path.components() {
        match part {
            Component::Normal(name) => parts.push(name.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            _ => {}
        }
    }
    parts
}

fn write_at(span: Span, ident: &str, body: &str) -> syn::Result<()> {
    let Some(root) = dir() else {
        return Ok(());
    };
    let error = |message: String| syn::Error::new(span, message);
    if !root.is_absolute() {
        return Err(error(format!(
            "`WINNOW_ARGS_SPEC` is `{}`, which is not an absolute path",
            root.display()
        )));
    }
    if ident.is_empty() || ident.contains(['/', '\\']) {
        return Err(error(format!("`{ident}` is not a file name")));
    }
    let Place {
        target,
        file: source,
        module,
    } = place(span);
    // With the other keys of the fragment, before its first table.
    let (version, rest) = body.split_once('\n').unwrap_or((body, ""));
    let mut body = format!("{version}\n");
    field(&mut body, "file", &source);
    field(&mut body, "module", &module);
    body.push_str(rest);
    // Where a file system has one name for `Opts` and `OPTS`, so has this.
    let key = (target.clone(), source.clone(), ident.to_lowercase());
    let mut written = WRITTEN.lock().unwrap_or_else(PoisonError::into_inner);
    match written.get_or_insert_default().insert(key, body.clone()) {
        Some(earlier) if earlier == body => return Ok(()),
        Some(_) => {
            return Err(error(format!(
                "two types of this file are filed under `{ident}`: give one another name for the documentation, as `#[arg(spec = \"Name\")]`, and state it again where a field or a variant holds that type"
            )));
        }
        None => {}
    }
    // One directory a source file: a type of the same name in another file
    // has its own.
    let dir = root.join(target).join(&source);
    std::fs::create_dir_all(&dir)
        .map_err(|source| error(format!("creating {}: {source}", dir.display())))?;
    // Another target of this crate may be writing the same file. A rename
    // replaces it whole, so a reader never sees half of one.
    let file = dir.join(format!("{ident}.toml"));
    let partial = dir.join(format!("{ident}.toml.{}", std::process::id()));
    std::fs::write(&partial, body)
        .and_then(|()| std::fs::rename(&partial, &file))
        .map_err(|source| {
            let _ = std::fs::remove_file(&partial);
            error(format!("writing {}: {source}", file.display()))
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_use_in_a_macros_braces_is_not_the_modules() {
        let tokens = "use std::net::IpAddr; macro_rules! keep { ($($t:tt)*) => {} } \
                      keep! { use other::IpAddr; }"
            .parse::<TokenStream>()
            .unwrap();
        let mut names = Names::default();
        declare(tokens, &mut Vec::new(), &mut names);
        let module: Vec<_> = names.imported[&(Vec::new(), "IpAddr".to_owned())]
            .as_ref()
            .unwrap()
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(module, ["std", "net", "IpAddr"]);
        let ((scope, name), path) = names
            .imported
            .iter()
            .find(|(_, path)| path.as_ref().is_some_and(|path| path[0] == "other"))
            .unwrap();
        assert_eq!(name, "IpAddr");
        assert_eq!(scope.len(), 1);
        assert!(is_block(&scope[0]));
        let path: Vec<_> = path.as_ref().unwrap().iter().map(String::as_str).collect();
        assert_eq!(path, ["other", "IpAddr"]);
    }

    #[test]
    fn strings_stay_text_and_empty_fields_are_omitted() {
        let item = ItemDoc {
            long: Some("ok".to_owned()),
            help: "true".to_owned(),
            choices: vec!["no".to_owned(), "4".to_owned()],
            ..ItemDoc::default()
        };
        let doc = ArgsDoc {
            ident: "Cli".to_owned(),
            about: "say \"hi\"\nnext".to_owned(),
            items: vec![item],
            ..ArgsDoc::default()
        };
        let text = args_toml(&doc);
        assert!(
            text.contains("about = \"say \\\"hi\\\"\\nnext\"\n"),
            "{text}"
        );
        assert!(text.contains("help = \"true\"\n"), "{text}");
        assert!(text.contains("choices = [\"no\", \"4\"]\n"), "{text}");
        assert!(!text.contains("help_flag"), "{text}");
        assert!(!text.contains("heading"), "{text}");
        assert!(!text.contains("name ="), "{text}");
        assert!(!text.contains("values ="), "{text}");
    }
}
