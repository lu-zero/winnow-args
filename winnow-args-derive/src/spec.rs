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

use winnow_syn::generics::Generics;
use winnow_syn::ty::Type;

use crate::args::OutputDoc;

/// Whether this compilation writes fragments, and where.
pub(crate) enum SpecMode {
    /// `WINNOW_ARGS_SPEC` is unset or empty.
    Off,
    /// It is set, but this is an editor's macro server: an editor expands a
    /// type again at each edit, for no build, so nothing is written. This is
    /// its own state, not an absent directory: the variable is in play.
    Suppressed,
    /// It names this directory, an absolute path.
    Emit(PathBuf),
}

impl SpecMode {
    /// This derivation's mode, read once: the variable, the executable that
    /// reads it, and the path it names, checked here rather than at a write.
    pub(crate) fn current(span: Span) -> crate::common::Result<Self> {
        let Some(dir) = std::env::var_os("WINNOW_ARGS_SPEC").filter(|dir| !dir.is_empty()) else {
            return Ok(Self::Off);
        };
        if std::env::current_exe().is_ok_and(|exe| editor(&exe)) {
            return Ok(Self::Suppressed);
        }
        let dir = PathBuf::from(dir);
        if !dir.is_absolute() {
            return Err(crate::common::Error::new(
                span,
                format!(
                    "`WINNOW_ARGS_SPEC` is `{}`, which is not an absolute path",
                    dir.display()
                ),
            ));
        }
        Ok(Self::Emit(dir))
    }

    /// The directory fragments go to, when this mode writes them.
    pub(crate) fn dir(&self) -> Option<&Path> {
        match self {
            Self::Off | Self::Suppressed => None,
            Self::Emit(dir) => Some(dir),
        }
    }

    /// Whether this mode writes fragments.
    pub(crate) fn on(&self) -> bool {
        matches!(self, Self::Emit(_))
    }
}

/// Whether an executable is an editor's macro server: it expands a type
/// again at each edit, for no build, so it writes no fragment.
fn editor(exe: &Path) -> bool {
    exe.file_stem()
        .is_some_and(|name| name.to_string_lossy().starts_with("rust-analyzer"))
}

/// What one derivation's fragment emission needs: the mode, and where the
/// type is when the mode writes. Read once per derive, passed down, so no
/// call reads another derive's context.
pub(crate) struct Spec {
    mode: SpecMode,
    scope: Option<Scope>,
    /// The span of the derived type's name, where a write reports an error.
    span: Span,
}

impl Spec {
    pub(crate) fn current(span: Span) -> crate::common::Result<Self> {
        let mode = SpecMode::current(span)?;
        let scope = mode.on().then(|| Scope::new(span));
        Ok(Self { mode, scope, span })
    }

    pub(crate) fn on(&self) -> bool {
        self.mode.on()
    }

    /// What a derived type's `SPEC` constant holds in a documentation build,
    /// `CRATE:MODULES:Name`, or the name alone in any other build.
    pub(crate) fn identity(&self, filed: &str) -> String {
        match &self.scope {
            Some(scope) => format!("{}:{}:{filed}", scope.target, scope.module()),
            None => filed.to_owned(),
        }
    }

    pub(crate) fn type_path(&self, ty: &Type) -> Option<String> {
        type_path(self.scope.as_ref()?, ty)
    }

    pub(crate) fn spec_type(
        &self,
        stated: Option<String>,
        ty: &Type,
    ) -> crate::common::Result<String> {
        stated.or_else(|| self.type_path(ty)).ok_or_else(|| {
            crate::common::Error::new(
                ty.span(),
                "this type needs a name when `WINNOW_ARGS_SPEC` is set: state it, as `spec = \"Name\"`",
            )
        })
    }

    pub(crate) fn spec_check(
        &self,
        generics: &Generics,
        ty: Option<&Type>,
        stated: Option<&String>,
    ) -> Option<TokenStream> {
        spec_check(self.scope.as_ref()?, generics, ty, stated)
    }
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

pub(crate) fn write_args(spec: &Spec, doc: &ArgsDoc) -> crate::common::Result<()> {
    let (Some(root), Some(scope)) = (spec.mode.dir(), &spec.scope) else {
        return Ok(());
    };
    write_at(root, scope, spec.span, &doc.ident, &args_toml(doc))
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

pub(crate) fn write_subcommands(
    spec: &Spec,
    ident: &str,
    doc: &SubsDoc<'_>,
) -> crate::common::Result<()> {
    let (Some(root), Some(scope)) = (spec.mode.dir(), &spec.scope) else {
        return Ok(());
    };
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
    write_at(root, scope, spec.span, ident, &out)
}

pub(crate) fn write_occurrence(
    spec: &Spec,
    ident: &str,
    items: &[ItemDoc],
) -> crate::common::Result<()> {
    let (Some(root), Some(scope)) = (spec.mode.dir(), &spec.scope) else {
        return Ok(());
    };
    let mut out = String::new();
    header(&mut out, "occurrence", ident);
    for item in items {
        out.push('\n');
        out.push_str(&item_toml(item));
    }
    write_at(root, scope, spec.span, ident, &out)
}

/// An `ArgGroup` enum, for its fragment: one row a member.
pub(crate) fn write_group(
    spec: &Spec,
    ident: &str,
    items: &[ItemDoc],
) -> crate::common::Result<()> {
    let (Some(root), Some(scope)) = (spec.mode.dir(), &spec.scope) else {
        return Ok(());
    };
    let mut out = String::new();
    header(&mut out, "group", ident);
    for item in items {
        out.push('\n');
        out.push_str(&item_toml(item));
    }
    write_at(root, scope, spec.span, ident, &out)
}

pub(crate) fn write_choices(
    spec: &Spec,
    ident: &str,
    choices: &[String],
    help: &[String],
) -> crate::common::Result<()> {
    let (Some(root), Some(scope)) = (spec.mode.dir(), &spec.scope) else {
        return Ok(());
    };
    let mut out = String::new();
    header(&mut out, "choices", ident);
    strings(&mut out, "choices", choices);
    strings(&mut out, "help", help);
    write_at(root, scope, spec.span, ident, &out)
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
    quote_basic(out, value);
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
    if values.is_empty() {
        return;
    }
    out.push_str(key);
    out.push_str(" = [");
    for (index, value) in values.iter().enumerate() {
        if index > 0 {
            out.push_str(", ");
        }
        let mut text = [0u8; 4];
        quote_basic(out, value.encode_utf8(&mut text));
    }
    out.push_str("]\n");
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
        quote_basic(out, first);
        out.push_str(", ");
        quote_basic(out, second);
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
        quote_basic(out, value);
    }
    out.push_str("]\n");
}

/// A TOML basic string, so `true`, `no` and `4` stay text.
fn quote_basic(out: &mut String, text: &str) {
    out.push('"');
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
}

/// Fragments this process has written, by directory, source file and name.
/// A second body under one of them is a second type filed there.
static WRITTEN: Mutex<Option<HashMap<Filed, String>>> = Mutex::new(None);
/// Names each partial file apart from another write in this process.
static PARTIAL: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);

/// A fragment's directory, source file and name.
type Filed = (String, String, String);

/// Where a type is, read once from its span: the directory of its crate's
/// fragments, its source file from the package's directory, and its modules,
/// both with `/` between their parts; the file the marks of its `mod` blocks
/// belong to; and the `mod name { … }` blocks around it. Two types of one
/// name are told apart by them.
pub(crate) struct Scope {
    /// The source file, absolute: its names are read from it.
    path: PathBuf,
    /// The directory of the crate's fragments, the binary's told from the
    /// library's.
    target: String,
    /// The source file from the package's directory.
    file: String,
    /// The type's full module path, a part a module.
    modules: Vec<String>,
    /// The `mod name { … }` blocks around the type, when the file says which
    /// they are, with the marks of the other blocks among them.
    around: Option<Vec<String>>,
}

impl Scope {
    fn new(span: Span) -> Self {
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
        Self {
            path: local,
            target,
            file: parts.join("/"),
            modules,
            around,
        }
    }

    /// The module path, `/` between its parts, as an identity writes it.
    fn module(&self) -> String {
        self.modules.join("/")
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
pub(crate) fn above(scope: &Scope, supers: usize) -> Option<Vec<String>> {
    scope.around.as_ref()?;
    let kept = scope.modules.len().checked_sub(supers)?;
    (kept >= 2).then(|| scope.modules[..kept].to_vec())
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

/// Where the bare `name` is from, read where the type being derived is: in
/// the same `mod name { … }` blocks of its file.
pub(crate) fn origin(scope: &Scope, name: &str) -> Origin {
    let Some(around) = &scope.around else {
        return Origin::Unknown;
    };
    names(&scope.path, |names| {
        // A block sees what it declares and imports, then what the blocks
        // around it do, up to its module; a module sees only its own.
        let mut current = around.as_slice();
        loop {
            let here = |declared: &Vec<(Vec<String>, bool)>| {
                declared
                    .iter()
                    .any(|(inside, _)| inside.as_slice() == current)
            };
            if names.declared.get(name).is_some_and(here) {
                return Origin::Here;
            }
            match imported(names, current, name) {
                Some(Some(path)) => return Origin::Imported(path.clone()),
                Some(None) => return Origin::Unknown,
                None => {}
            }
            if !current.last().is_some_and(|part| is_block(part)) {
                return Origin::Unknown;
            }
            current = &current[..current.len() - 1];
        }
    })
}

/// The path a `use` brings `name` in by at `scope`, if one does: none when
/// none does, `Some(None)` when two do from different places. The key is
/// compared rather than built, so a lookup allocates nothing.
fn imported<'a>(names: &'a Names, scope: &[String], name: &str) -> Option<&'a Option<Vec<String>>> {
    names
        .imported
        .iter()
        .find(|((inside, imported), _)| inside.as_slice() == scope && imported.as_str() == name)
        .map(|(_, path)| path)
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
                if let Some(TokenTree::Group(attribute)) = tokens.peek() {
                    if attribute.delimiter() == Delimiter::Bracket {
                        derived |= derives(attribute.stream());
                        tokens.next();
                    }
                }
            }
            TokenTree::Punct(end) if end.as_char() == ';' => derived = false,
            TokenTree::Ident(word) if word == "mod" => {
                let Some(TokenTree::Ident(name)) = tokens.next() else {
                    continue;
                };
                if let Some(TokenTree::Group(body)) = tokens.peek() {
                    if body.delimiter() == Delimiter::Brace {
                        inside.push(unraw(&name));
                        declare(body.stream(), inside, names);
                        inside.pop();
                        tokens.next();
                    }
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

/// What an earlier write of a fragment under one key left.
enum Filing {
    /// Nothing: this one writes.
    Fresh,
    /// The same body: the file is there already.
    Same,
    /// Another body: a second type is filed under one name.
    Conflict,
}

fn write_at(
    root: &Path,
    scope: &Scope,
    span: Span,
    ident: &str,
    body: &str,
) -> crate::common::Result<()> {
    let error = |message: String| crate::common::Error::new(span, message);
    if ident.is_empty() || ident.contains(['/', '\\']) {
        return Err(error(format!("`{ident}` is not a file name")));
    }
    // With the other keys of the fragment, before its first table.
    let (version, rest) = body.split_once('\n').unwrap_or((body, ""));
    let mut body = format!("{version}\n");
    field(&mut body, "file", &scope.file);
    field(&mut body, "module", &scope.module());
    body.push_str(rest);
    // Where a file system has one name for `Opts` and `OPTS`, so has this.
    let key = (
        scope.target.clone(),
        scope.file.clone(),
        ident.to_lowercase(),
    );
    // Decided under the lock, written outside it. The record is of what is on
    // disk, so it is kept only after the write: a failed one leaves no key,
    // and a later expansion writes instead of answering that it did.
    let filing = {
        let mut written = WRITTEN.lock().unwrap_or_else(PoisonError::into_inner);
        match written.get_or_insert_default().get(&key) {
            Some(earlier) if earlier.as_str() == body.as_str() => Filing::Same,
            Some(_) => Filing::Conflict,
            None => Filing::Fresh,
        }
    };
    match filing {
        Filing::Same => return Ok(()),
        Filing::Conflict => {
            return Err(error(format!(
                "two types of this file are filed under `{ident}`: give one another name for the documentation, as `#[arg(spec = \"Name\")]`, and state it again where a field or a variant holds that type"
            )));
        }
        Filing::Fresh => {}
    }
    // One directory a source file: a type of the same name in another file
    // has its own.
    let dir = root.join(&scope.target).join(&scope.file);
    std::fs::create_dir_all(&dir)
        .map_err(|source| error(format!("creating {}: {source}", dir.display())))?;
    // Another target of this crate may be writing the same file. A rename
    // replaces it whole, so a reader never sees half of one.
    let file = dir.join(format!("{ident}.toml"));
    // Two writes in one process must not share a partial name: each is
    // renamed whole, and the loser of a shared one would lose its file.
    let partial = dir.join(format!(
        "{ident}.toml.{}.{}",
        std::process::id(),
        PARTIAL.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    ));
    std::fs::write(&partial, &body)
        .and_then(|()| std::fs::rename(&partial, &file))
        .map_err(|source| {
            let _ = std::fs::remove_file(&partial);
            error(format!("writing {}: {source}", file.display()))
        })?;
    WRITTEN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get_or_insert_default()
        .insert(key, body);
    Ok(())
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

    /// Only a mode that emits names a directory; an editor is suppressed, not
    /// off, but writes nothing either.
    #[test]
    fn only_an_emitted_mode_writes() {
        assert!(!SpecMode::Off.on() && SpecMode::Off.dir().is_none());
        assert!(!SpecMode::Suppressed.on() && SpecMode::Suppressed.dir().is_none());
        let emit = SpecMode::Emit(PathBuf::from("/tmp/spec"));
        assert!(emit.on());
        assert_eq!(emit.dir(), Some(Path::new("/tmp/spec")));
    }

    #[test]
    fn an_editor_s_macro_server_is_recognized() {
        assert!(editor(Path::new("/x/rust-analyzer")));
        assert!(editor(Path::new("/x/rust-analyzer-proc-macro-srv")));
        assert!(!editor(Path::new("/x/rustc")));
        assert!(!editor(Path::new("/x/cargo")));
    }

    /// A directory of one test, empty, gone at its end.
    fn scratch(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("winnow-args-spec-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn scope(
        dir: &Path,
        target: &str,
        file: &str,
        modules: &[&str],
        around: Option<&[&str]>,
    ) -> Scope {
        let owned = |parts: &[&str]| parts.iter().map(|part| (*part).to_owned()).collect();
        Scope {
            path: dir.join(file),
            target: target.to_owned(),
            file: file.to_owned(),
            modules: owned(modules),
            around: around.map(owned),
        }
    }

    /// A write that fails leaves nothing recorded, so the next try writes.
    /// Recorded before the write, it would answer `Ok` with no file.
    #[test]
    fn a_failed_write_is_tried_again() {
        let root = scratch("retry");
        // A file where the fragment's directory belongs: creating it fails.
        let blocked = root.join("crate-retry");
        std::fs::write(&blocked, "not a directory").unwrap();
        let scope = scope(&root, "crate-retry", "retry.rs", &["retry"], None);
        let body = "version = 1\nkind = \"args\"\nident = \"Retry\"\n";
        let failed = write_at(&root, &scope, Span::call_site(), "Retry", body);
        assert!(failed.is_err(), "{failed:?}");
        std::fs::remove_file(&blocked).unwrap();
        write_at(&root, &scope, Span::call_site(), "Retry", body).unwrap();
        assert!(root.join("crate-retry/retry.rs/Retry.toml").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Two bodies under one name are two types, and an error; the same body
    /// again is the file already there.
    #[test]
    fn two_types_under_one_name_are_an_error() {
        let root = scratch("twice");
        let scope = scope(&root, "crate-twice", "twice.rs", &["twice"], None);
        let first = "version = 1\nkind = \"args\"\nident = \"Same\"\n";
        write_at(&root, &scope, Span::call_site(), "Same", first).unwrap();
        let second = "version = 1\nkind = \"args\"\nident = \"Same\"\nabout = \"other\"\n";
        let error = write_at(&root, &scope, Span::call_site(), "Same", second);
        assert!(error.is_err(), "{error:?}");
        write_at(&root, &scope, Span::call_site(), "Same", first).unwrap();
        let _ = std::fs::remove_dir_all(&root);
    }

    /// What a name is from is read in the scope it is given: two files answer
    /// for themselves, in either order. A last-written context would not.
    #[test]
    fn a_scope_reads_its_own_file_in_either_order() {
        let dir = scratch("scopes");
        std::fs::write(dir.join("a.rs"), "use alpha::Thing;").unwrap();
        std::fs::write(dir.join("b.rs"), "mod outer { use beta::Thing; }").unwrap();
        let a = scope(&dir, "crate-scopes", "a.rs", &["a"], Some(&[]));
        let b = scope(
            &dir,
            "crate-scopes",
            "b.rs",
            &["b", "outer"],
            Some(&["outer"]),
        );
        let read = |scope: &Scope| match origin(scope, "Thing") {
            Origin::Imported(path) => path,
            _ => panic!("Thing is imported"),
        };
        for _ in 0..2 {
            assert_eq!(read(&a), ["alpha", "Thing"]);
            assert_eq!(read(&b), ["beta", "Thing"]);
        }
        // The modules above are the scope's own too.
        assert_eq!(above(&b, 0), Some(vec!["b".to_owned(), "outer".to_owned()]));
        assert_eq!(above(&b, 1), None);
        assert_eq!(above(&a, 0), None);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The types a documentation build names: `T` in `Box<T>`, as the derive
/// looks inside a boxed field.
fn boxed(ty: &Type) -> Option<&Type> {
    let Type::Path(path) = ty else {
        return None;
    };
    let last = path.segments.last()?;
    (last.ident == "Box")
        .then(|| last.args.types().next())
        .flatten()
}

/// A type as it is written, `add::Opts`: its modules tell two types of one
/// name apart. `crate`, `self` and `super` are no module's name. `self` and
/// `super` are written as the modules they are, from `crate`; where those
/// are not known, as `crate` alone, which says the type is this crate's.
///
/// A bare name is the path its file's `use` brings it in by, when one does.
/// One the file neither declares nor brings in by name is `?::Opts`: it may
/// be any type of that name, or none the documentation knows.
pub fn type_path(scope: &Scope, ty: &Type) -> Option<String> {
    let Type::Path(path) = boxed(ty).unwrap_or(ty) else {
        return None;
    };
    if path.qself.is_some() {
        return None;
    }
    let mut names: Vec<String> = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .map(|name| name.trim_start_matches("r#").to_owned())
        .collect();
    if let [name] = &names[..] {
        match origin(scope, name) {
            Origin::Here => {}
            Origin::Imported(from) => names = from,
            Origin::Unknown => names.insert(0, "?".to_owned()),
        }
    }
    let rooted = names
        .iter()
        .take_while(|name| matches!(name.as_str(), "crate" | "self" | "super"))
        .count();
    if rooted > 0 {
        let supers = names[..rooted]
            .iter()
            .filter(|name| *name == "super")
            .count();
        let relative = names[0] != "crate";
        let modules = relative.then(|| above(scope, supers)).flatten();
        let root = ["crate".to_owned()].into_iter();
        names.splice(..rooted, root.chain(modules.unwrap_or_default()));
    }
    (names.len() > usize::from(rooted > 0)).then(|| names.join("::"))
}

/// A documentation build fails where a type is looked for under a name it is
/// not filed under, so that a page never describes another type of that name.
/// A generic type is not checked: a constant cannot name its parameters.
pub fn spec_filed(
    generics: &Generics,
    kind: TokenStream,
    ty: &Type,
    name: &str,
) -> Option<TokenStream> {
    if !generics.params.is_empty() {
        return None;
    }
    let ty = boxed(ty).unwrap_or(ty);
    let name = name.strip_prefix("?::").unwrap_or(name);
    let predicate = quote::quote!(::winnow_args::__private::filed_as(<#ty as ::winnow_args::#kind>::SPEC, #name));
    Some(spec_assert(
        ty.span(),
        predicate,
        "the documentation does not find this type by this path: it is named through an alias or a re-export, its module goes by another name here, or it states a `spec`. State the name it is filed under, as `spec = \"Name\"`",
    ))
}

/// A documentation build fails where a value has choices its fragment cannot
/// name, so that a page never leaves them out. A generic type is not checked:
/// a constant cannot name its parameters.
fn spec_check(
    scope: &Scope,
    generics: &Generics,
    ty: Option<&Type>,
    stated: Option<&String>,
) -> Option<TokenStream> {
    let ty = ty.filter(|_| generics.params.is_empty())?;
    let name = stated.cloned().or_else(|| type_path(scope, ty))?;
    let name = name.strip_prefix("?::").unwrap_or(&name);
    Some(spec_assert(
        ty.span(),
        quote::quote!(::winnow_args::__private::documented_choices::<#ty>(#name)),
        "the documentation cannot find the choices of this value: its type is named through an alias or a re-export, states a `spec`, or implements `FromArg` by hand. State the name they are filed under, as `spec = \"Name\"`, or the choices, as `choices(\"a\", \"b\")`",
    ))
}

/// The compile-time check both spec assertions share: one `const` and one
/// `assert!`, spanned at the type.
fn spec_assert(span: Span, predicate: TokenStream, message: &str) -> TokenStream {
    quote::quote_spanned! {span=>
        const _: () = ::core::assert!(#predicate, #message);
    }
}
