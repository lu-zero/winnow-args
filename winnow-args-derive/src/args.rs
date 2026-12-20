//! `Args` derive, written against winnow-syn's native AST only.
//!
//! Each option of a field or struct attribute is read by its own grammar, in
//! [`field_option`] and [`struct_option`], with the value parsers in
//! `crate::grammar`.  No syn-shaped AST or parse-stream emulation is used here.

use proc_macro2::{Delimiter, Ident, Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::{format_ident, quote};
use winnow_syn::TokenStream;
use winnow_syn::attrs::{AttrKind, Attribute, unquote};
use winnow_syn::derive::{Data, DeriveInput, Field as SynField, Fields};
use winnow_syn::emit::type_tokens;
use winnow_syn::path::GenericArgs;
use winnow_syn::ty::Type;

use crate::common::{self, DOC_LEFT_OUT, Error, Result};
use crate::grammar::{
    self, ENV_READ, TEXT_EXPECTED, entry_end, entry_span, expression, names, needs_group, one_of,
    skip_value, text_of, text_only,
};
use winnow::combinator::{alt, eof, opt, peek, preceded, terminated};
use winnow::prelude::*;
use winnow::token::any;
use winnow_syn::attrs::{item_or, parens, parens_list, value_or};
use winnow_syn::{P, SpanError, Tokens};

const DEFAULT_AND_EXTERNAL: &str =
    "`default_subcommand` takes every word an `external` variant would take";

// ---- native attribute helpers ---------------------------------------------

pub(crate) fn first_span(tokens: &TokenStream, fallback: Span) -> Span {
    tokens
        .clone()
        .into_iter()
        .next()
        .map(|tt| tt.span())
        .unwrap_or(fallback)
}

fn err(span: Span, message: impl Into<winnow_syn::SharedStr>) -> Error {
    Error::new(span, message)
}

fn lit_str(text: &str) -> TokenStream2 {
    let literal = Literal::string(text);
    quote!(#literal)
}

fn lit_bytes(text: &str) -> TokenStream2 {
    let literal = Literal::byte_string(text.as_bytes());
    quote!(#literal)
}

fn lit_char(c: char) -> TokenStream2 {
    let literal = common::char_literal(c);
    quote!(#literal)
}

fn byte_patterns(names: &[String]) -> TokenStream2 {
    common::byte_patterns(names.iter().map(String::as_str))
}

fn matches_name(names: &[String]) -> TokenStream2 {
    if names.is_empty() {
        quote!(false)
    } else {
        let names = byte_patterns(names);
        quote!(matches!(__name, #names))
    }
}

/// `env!("VAR")`, read at derive time.  A derive cannot ask rustc to expand it,
/// so the value is baked into a literal and the variable is named in a
/// generated `env!` to keep Cargo's rebuild tracking.
fn env_text(stream: &TokenStream, fallback: Span) -> Result<String> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    let macro_span = first_span(stream, fallback);
    match &all[..] {
        [
            TokenTree::Ident(name),
            TokenTree::Punct(bang),
            TokenTree::Group(args),
        ] if name == "env"
            && bang.as_char() == '!'
            && args.delimiter() == Delimiter::Parenthesis =>
        {
            let parts =
                winnow_syn::split_commas(&args.stream().clone().into_iter().collect::<Vec<_>>());
            let string_of = |part: &[TokenTree]| -> Option<(String, Span)> {
                match part {
                    [TokenTree::Literal(lit)] => {
                        let mut one = TokenStream::new();
                        one.extend(std::iter::once(TokenTree::Literal(lit.clone())));
                        Some((unquote(&one)?.to_string(), lit.span()))
                    }
                    _ => None,
                }
            };
            let (Some(var), message) = (parts.first().and_then(|p| string_of(p)), parts.get(1))
            else {
                return Err(err(macro_span, TEXT_EXPECTED));
            };
            if parts.len() > 2 {
                return Err(err(
                    macro_span,
                    "`env!` takes a variable name and a message",
                ));
            }
            let text = std::env::var(&var.0).map_err(|error| {
                let said = match (error, message.and_then(|p| string_of(p))) {
                    (std::env::VarError::NotPresent, Some(message)) => message.0,
                    (std::env::VarError::NotPresent, None) => {
                        format!(
                            "environment variable `{}` not defined at compile time",
                            var.0
                        )
                    }
                    (std::env::VarError::NotUnicode(_), _) => {
                        format!("environment variable `{}` not valid unicode", var.0)
                    }
                };
                err(var.1, said)
            })?;
            ENV_READ.with_borrow_mut(|read| read.push(var.0.clone()));
            Ok(text)
        }
        _ => Err(err(macro_span, TEXT_EXPECTED)),
    }
}

/// Help prose: text the pages say too, or a constant only help reads.
#[derive(Clone, Default)]
struct Said {
    text: String,
    constant: Option<TokenStream2>,
}

impl Said {
    fn page(&self, fallback: &str) -> String {
        match self.constant {
            Some(_) => fallback.to_owned(),
            None => self.text.clone(),
        }
    }

    fn help(&self) -> TokenStream2 {
        match &self.constant {
            Some(constant) => quote!(::winnow_args::__text!(@expr #constant)),
            None => text(&self.text),
        }
    }
}

fn text(prose: &str) -> TokenStream2 {
    if prose.is_empty() {
        quote!("")
    } else {
        quote!(::winnow_args::__text!(#prose))
    }
}

/// A `#[doc = …]`'s text: a literal or `env!("VAR")`.
pub(crate) fn doc_text(stream: &TokenStream, fallback: Span) -> Result<Option<String>> {
    let all: Vec<TokenTree> = stream.clone().into_iter().collect();
    if let [TokenTree::Literal(lit)] = &all[..] {
        let mut one = TokenStream::new();
        one.extend(std::iter::once(TokenTree::Literal(lit.clone())));
        return Ok(unquote(&one).map(|s| s.to_string()));
    }
    if matches!(&all[..], [TokenTree::Ident(name), TokenTree::Punct(bang), ..] if name == "env" && bang.as_char() == '!')
    {
        return env_text(stream, fallback).map(Some);
    }
    DOC_LEFT_OUT.with_borrow_mut(|spans| spans.push(first_span(stream, fallback)));
    Ok(None)
}

/// Short and long doc comments of an item.
pub(crate) fn docs(attrs: &[Attribute], verbatim: bool) -> Result<(String, String)> {
    let mut lines = Vec::new();
    for attr in attrs.iter().filter(|a| a.is_doc()) {
        let value = match attr.kind() {
            AttrKind::Value(value) => value.clone(),
            AttrKind::Flag | AttrKind::List(_) => TokenStream::new(),
        };
        lines.extend(doc_text(&value, attr.span())?);
    }
    let lines = lines.into_iter().map(|line| {
        line.strip_prefix(' ')
            .unwrap_or(&line)
            .trim_end()
            .to_owned()
    });
    let mut long = String::new();
    let mut joins = false;
    for line in lines {
        let kept = verbatim || line.starts_with([' ', '\t']);
        if joins && !kept && !line.is_empty() {
            long.push(' ');
        } else if !long.is_empty() {
            long.push('\n');
        }
        long.push_str(&line);
        joins = !kept && !line.is_empty();
    }
    let long = long.trim().to_owned();
    let short = long
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .replace('\n', " ");
    Ok((short, long))
}

fn ours(attr: &Attribute) -> bool {
    common::ours(attr)
}

fn field_span(f: &SynField) -> Span {
    f.attrs
        .iter()
        .find(|a| ours(a))
        .map(|a| a.span())
        .unwrap_or(f.span)
}

fn worded(error: TokenStream2, message: Option<&str>) -> TokenStream2 {
    match message {
        Some(message) => {
            let message = lit_str(message);
            quote!(__wa::worded(#error, #message))
        }
        None => error,
    }
}

fn opt_str(s: Option<&str>) -> TokenStream2 {
    match s {
        Some(s) => {
            let s = lit_str(s);
            quote!(::core::option::Option::Some(#s))
        }
        None => quote!(::core::option::Option::None),
    }
}

fn opt_char(c: Option<char>) -> TokenStream2 {
    match c {
        Some(c) => {
            let c = lit_char(c);
            quote!(::core::option::Option::Some(#c))
        }
        None => quote!(::core::option::Option::None),
    }
}

/// Which label an admonition has.
#[derive(Clone, Copy)]
enum Admonition {
    Note,
    Warning,
}

impl Admonition {
    #[cfg(doc_fragments)]
    fn name(self) -> &'static str {
        match self {
            Admonition::Note => "note",
            Admonition::Warning => "warning",
        }
    }

    fn tokens(self) -> TokenStream2 {
        match self {
            Admonition::Note => quote!(::winnow_args::help::AdmonitionKind::Note),
            Admonition::Warning => quote!(::winnow_args::help::AdmonitionKind::Warning),
        }
    }
}

fn choice_help_fn(
    written: &[String],
    declared: Option<&[String]>,
    ty: Option<&Type>,
) -> TokenStream2 {
    let arms = written
        .iter()
        .enumerate()
        .filter(|(_, help)| !help.is_empty())
        .map(|(index, help)| {
            let help = text(help);
            quote!(#index => #help,)
        });
    let default = quote!(match __index { #(#arms)* _ => "" });
    let said = written.iter().any(|help| !help.is_empty());
    let help_text = quote!(::winnow_args::__private::HELP_TEXT);
    let ask = match (ty, declared) {
        (Some(ty), Some(declared)) => {
            let ty = type_tokens(ty);
            let declared = declared.iter().map(|s| lit_str(s));
            quote! {
                let __declared: &[&str] = &[#(#declared),*];
                let __choices = <#ty as ::winnow_args::FromArg>::CHOICES;
                match __choices.iter().position(|c| __declared.get(__index) == Some(c)) {
                    ::core::option::Option::Some(__at) => {
                        <#ty as ::winnow_args::FromArg>::choice_help(__at, #default)
                    }
                    ::core::option::Option::None => #default,
                }
            }
        }
        (Some(ty), None) => {
            let ty = type_tokens(ty);
            quote!(<#ty as ::winnow_args::FromArg>::choice_help(__index, #default))
        }
        (None, _) => default,
    };
    let describes = match ty {
        Some(ty) => {
            let ty = type_tokens(ty);
            quote!(<#ty as ::winnow_args::FromArg>::DESCRIBES_CHOICES)
        }
        None => quote!(false),
    };
    quote! {
        if (#said && #help_text) || #describes {
            ::core::option::Option::Some(|__index: usize| { #ask })
        } else {
            ::core::option::Option::None
        }
    }
}

// ---- type inspection -------------------------------------------------------

#[derive(Clone)]
struct Segment {
    ident: Ident,
    args: GenericArgs,
}

fn last_segment(ty: &Type) -> Option<Segment> {
    let Type::Path(path) = ty else {
        return None;
    };
    // A qualified path's last segment is not the type's own name; the
    // released derive's last_segment requires no qself.
    if path.qself.is_some() {
        return None;
    }
    path.segments.last().map(|s| Segment {
        ident: s.ident.clone(),
        args: s.args.clone(),
    })
}

fn inner(segment: &Segment) -> Option<Type> {
    segment.args.types().next().cloned()
}

fn is_bool(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == "bool" && s.args.is_empty())
}

fn is_bytes(ty: &Type) -> bool {
    last_segment(ty).is_some_and(|s| s.ident == "u8" && s.args.is_empty())
}

/// `T` of a `(bool, T)` tuple.
fn signed(ty: &Type) -> Option<Type> {
    let Type::Tuple { elems, .. } = ty else {
        return None;
    };
    match &elems[..] {
        [sign, value] if is_bool(sign) => Some(value.clone()),
        _ => None,
    }
}

fn kind(ty: &Type) -> Kind {
    if is_bool(ty) {
        return Kind::Switch;
    }
    if let Some(last) = last_segment(ty)
        && let Some(inner) = inner(&last)
    {
        if last.ident == "Option" {
            return Kind::Optional(inner);
        }
        if last.ident == "Vec" {
            return Kind::Many(inner);
        }
    }
    Kind::Required(ty.clone())
}

enum Kind {
    Switch,
    Count(Type),
    Optional(Type),
    Required(Type),
    Many(Type),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Shape {
    Plain,
    MaybeValue,
    OptionalVec,
    Grouped,
    Each,
    Signed,
}

enum Role {
    Flag {
        short: Option<char>,
        long: Option<String>,
        aliases: Vec<String>,
        global: bool,
    },
    Positional {
        name: String,
        double_dash: DoubleDash,
    },
    Subcommand,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum DoubleDash {
    Optional,
    Required,
    Automatic,
    Preserve,
}

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum OverrideSelf {
    #[default]
    Last,
    First,
    Error,
}

/// `deprecated`, `deprecated = "…"`, `deprecated_warn_at` and
/// `deprecated_remove_at`.
#[derive(Clone, Default)]
struct DeprecationDoc {
    message: Said,
    warn_at: Option<String>,
    remove_at: Option<String>,
}

impl DeprecationDoc {
    fn tokens(doc: Option<&Self>) -> TokenStream2 {
        let Some(doc) = doc else {
            return quote!(::core::option::Option::None);
        };
        let message = doc
            .message
            .constant
            .clone()
            .unwrap_or_else(|| lit_str(&doc.message.text));
        let (warn_at, remove_at) = (
            opt_str(doc.warn_at.as_deref()),
            opt_str(doc.remove_at.as_deref()),
        );
        quote!(::core::option::Option::Some({
            const __DEPRECATION: ::winnow_args::warn::Deprecation =
                ::winnow_args::warn::Deprecation::new(#message, #warn_at, #remove_at);
            &__DEPRECATION
        }))
    }

    fn record_argument(doc: Option<&Self>, name: &str) -> TokenStream2 {
        let Some(doc) = doc else {
            return quote!();
        };
        let deprecation = Self::tokens(Some(doc));
        let name = lit_str(name);
        quote! {
            if let ::core::option::Option::Some(__deprecation) = #deprecation {
                __wa::deprecated_argument(#name, __deprecation);
            }
        }
    }
}

/// The value object a field's attributes describe.
struct Field {
    ident: Ident,
    /// `no_flag`: read from `env` only, no word sets it.
    no_flag: bool,
    kind: Kind,
    role: Role,
    delimiter: Option<u8>,
    choices: Option<Vec<String>>,
    choice_help: Vec<String>,
    hide_choices: bool,
    choices_open: bool,
    help_expr: Option<TokenStream2>,
    long_help_expr: Option<TokenStream2>,
    deprecation: Option<DeprecationDoc>,
    env_fallback: Vec<String>,
    deprecated_env: Vec<String>,
    env: Option<String>,
    defaults: Vec<String>,
    conflicts: Vec<(String, Option<String>)>,
    overrides: Vec<String>,
    override_self: Option<OverrideSelf>,
    requires: Vec<(String, Option<String>)>,
    required: bool,
    required_unless: Vec<String>,
    required_unless_all: Vec<String>,
    required_ifs: Vec<(String, Option<String>)>,
    required_if_all: Vec<(String, Option<String>)>,
    requires_ifs: Vec<(String, String)>,
    exclusive: bool,
    group: Option<String>,
    /// `#[arg(arg_group)]`: the field holds an enum deriving `ArgGroup`, whose
    /// variants are this group's member flags; the type is the enum's.
    arg_group: Option<Type>,
    default_missing: Option<String>,
    help: String,
    long_help: String,
    heading: Option<String>,
    #[cfg_attr(not(doc_fragments), allow(dead_code))]
    surface: Option<String>,
    #[cfg_attr(not(doc_fragments), allow(dead_code))]
    available_if: Vec<String>,
    #[cfg_attr(not(doc_fragments), allow(dead_code))]
    effect: Option<String>,
    /// `spec = "Name"`: the name the pages file this type's value under.
    #[cfg_attr(not(doc_fragments), allow(dead_code))]
    spec: Option<String>,
    hide: bool,
    value_name: Option<String>,
    hint: Option<String>,
    complete: Option<TokenStream2>,
    admonitions: Vec<(Admonition, Said)>,
    hide_default_value: bool,
    hide_env: bool,
    display_order: Option<usize>,
    from_str: bool,
    parse_with: Option<TokenStream2>,
    negative_numbers: bool,
    /// A signed number is a value: a flag's detached value, or a positional's word.
    numeric_numbers: bool,
    hyphen_values: bool,
    require_equals: bool,
    keep_equals: bool,
    detached_only: bool,
    negate: Option<String>,
    two_dashes: bool,
    values: usize,
    values_max: Option<usize>,
    value_terminator: Option<String>,
    default_fn: Option<TokenStream2>,
    default_from: Option<(Vec<Ident>, TokenStream2)>,
    default_note: Option<Said>,
    default_ifs: Vec<(String, Option<String>, String)>,
    stop_flags: bool,
    plus: Option<char>,
    tristate: bool,
    shape: Shape,
    bool_value: bool,
    keywords: bool,
    short_aliases: Vec<char>,
    visible_aliases: Vec<String>,
    value_names: Vec<String>,
    prefix: bool,
}

fn value_type(field: &Field) -> Option<Type> {
    if !field.takes_value()
        || field.keywords
        || field.from_str
        || field.parse_with.is_some()
        || matches!(field.role, Role::Subcommand)
    {
        return None;
    }
    match &field.kind {
        Kind::Optional(ty) | Kind::Required(ty) | Kind::Many(ty) => Some(ty.clone()),
        Kind::Switch | Kind::Count(_) => None,
    }
}

impl Field {
    fn short(&self) -> Option<char> {
        match self.role {
            Role::Flag { short, .. } => short,
            Role::Positional { .. } | Role::Subcommand => None,
        }
    }

    fn shorts(&self) -> Vec<char> {
        self.short()
            .into_iter()
            .chain(self.short_aliases.iter().copied())
            .collect()
    }

    fn short_pattern(&self) -> Option<TokenStream2> {
        let first = self.short()?;
        let letters = std::iter::once(first)
            .chain(self.short_aliases.iter().copied())
            .map(lit_char);
        Some(quote!(#(#letters)|*))
    }

    fn longs(&self) -> Vec<&str> {
        match &self.role {
            Role::Flag { long, aliases, .. } => {
                long.iter().chain(aliases).map(String::as_str).collect()
            }
            Role::Positional { .. } | Role::Subcommand => Vec::new(),
        }
    }

    fn every_long(&self) -> Vec<&str> {
        let mut names = self.longs();
        names.extend(self.visible_aliases.iter().map(String::as_str));
        names
    }

    fn long_pattern(&self) -> Option<TokenStream2> {
        let longs = self.every_long();
        (!longs.is_empty()).then(|| common::byte_patterns(longs.iter().copied()))
    }

    fn is_positional(&self) -> bool {
        matches!(self.role, Role::Positional { .. })
    }

    fn is_global(&self) -> bool {
        matches!(self.role, Role::Flag { global: true, .. })
    }

    fn double_dash(&self) -> DoubleDash {
        match self.role {
            Role::Positional { double_dash, .. } => double_dash,
            _ => DoubleDash::Optional,
        }
    }

    fn takes_value(&self) -> bool {
        !self.tristate && !matches!(self.kind, Kind::Switch | Kind::Count(_))
    }

    fn multiple(&self) -> bool {
        matches!(self.kind, Kind::Many(_) | Kind::Count(_))
    }

    fn optional_value(&self) -> bool {
        self.default_missing.is_some()
            || self.bool_value
            || matches!(self.shape, Shape::MaybeValue | Shape::Each)
            || self.require_equals && matches!(self.kind, Kind::Optional(_))
    }

    fn display(&self) -> String {
        match &self.role {
            Role::Flag { long: Some(l), .. } => format!("--{l}"),
            Role::Flag { short: Some(c), .. } => format!("-{c}"),
            Role::Flag { .. } => match self.plus {
                Some(c) => format!("+{c}"),
                None if self.arg_group.is_some() => {
                    common::Case::Kebab.apply(&self.ident.to_string())
                }
                None if self.no_flag => format!("${}", self.env.as_deref().unwrap_or_default()),
                None => unreachable!("every flag has a name"),
            },
            Role::Positional { name, .. } => name.clone(),
            Role::Subcommand => "<COMMAND>".to_owned(),
        }
    }

    fn value_options(&self) -> TokenStream2 {
        let (negative_numbers, hyphen_values, require_equals, keep_equals, detached_only) = (
            self.negative_numbers,
            self.hyphen_values,
            self.require_equals,
            self.keep_equals,
            self.detached_only,
        );
        quote! {
            __wa::ValueOptions {
                negative_numbers: #negative_numbers,
                hyphen_values: #hyphen_values,
                require_equals: #require_equals,
                keep_equals: #keep_equals,
                detached_only: #detached_only,
            }
        }
    }

    fn read(&self) -> TokenStream2 {
        let plain = !self.negative_numbers
            && !self.numeric_numbers
            && !self.hyphen_values
            && !self.require_equals
            && !self.keep_equals
            && !self.detached_only;
        let options = self.value_options();
        let read = if self.numeric_numbers {
            quote!(read_value_signed_with)
        } else {
            quote!(read_value_with)
        };
        let read_or = if self.numeric_numbers {
            quote!(read_value_signed_or_with)
        } else {
            quote!(read_value_or_with)
        };
        match &self.default_missing {
            None if plain => quote!(__arg.read_value(__input)?),
            None => quote!(__arg.#read(__input, #options)?),
            Some(missing) => {
                let bytes = lit_bytes(missing);
                quote!(__arg.#read_or(__input, #options, __wa::BStr::new(#bytes)))
            }
        }
    }

    fn check(
        &self,
        value: TokenStream2,
        error: impl FnOnce(TokenStream2) -> TokenStream2,
    ) -> TokenStream2 {
        let Some(choices) = self.choices.as_ref().filter(|_| !self.choices_open) else {
            return quote!();
        };
        let pattern = byte_patterns(choices);
        let listed = choices.iter().map(|c| lit_str(c));
        let cause = quote!(::winnow_args::ChoiceError { choices: &[#(#listed),*] });
        let error = error(cause);
        quote! {
            if !matches!(&**#value, #pattern) {
                return ::core::result::Result::Err(#error);
            }
        }
    }

    fn parsed(&self, ty: &Type) -> (TokenStream2, TokenStream2) {
        let ty = type_tokens(ty);
        if self.from_str {
            (quote!(::winnow_args::value::Parsed<#ty>), quote!(.0))
        } else {
            (quote!(#ty), quote!())
        }
    }

    fn parsed_with(
        &self,
        value: &TokenStream2,
        error: impl FnOnce(TokenStream2) -> TokenStream2,
    ) -> Option<TokenStream2> {
        let parse = self.parse_with.as_ref()?;
        let error = error(quote!(__cause));
        Some(quote!(__wa::parse_with(#value, #parse).map_err(|__cause| #error)?))
    }

    fn flag_value(&self, ty: &Type, value: TokenStream2) -> TokenStream2 {
        let error = |cause| quote!(__wa::Error::invalid_value(__arg.offset(), __arg.spelling(), #value, #cause));
        let check = self.check(value.clone(), error);
        if let Some(parsed) = self.parsed_with(&value, error) {
            return quote!({ #check #parsed });
        }
        if self.from_str {
            let ty = type_tokens(ty);
            return quote!({ #check __arg.convert::<::winnow_args::value::Parsed<#ty>>(#value)?.0 });
        }
        let ty = type_tokens(ty);
        quote!({ #check __arg.convert::<#ty>(#value)? })
    }

    fn source_value(&self, ty: &Type, value: TokenStream2, source: &str) -> TokenStream2 {
        let source = lit_str(source);
        let error =
            |cause| quote!(__wa::Error::invalid_value(__input.offset(), #source, #value, #cause));
        let check = self.check(value.clone(), error);
        if let Some(parsed) = self.parsed_with(&value, error) {
            return quote!({ #check #parsed });
        }
        let (ty, unwrap) = self.parsed(ty);
        quote!({
            #check
            <#ty as __wa::FromArg>::from_arg(#value).map_err(|cause| {
                __wa::Error::invalid_value(__input.offset(), #source, #value, cause)
            })? #unwrap
        })
    }

    fn has(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.keywords {
            return quote!((!#slot.is_empty()));
        }
        match &self.kind {
            Kind::Switch if self.negate.is_some() => {
                quote!((#slot == ::core::option::Option::Some(true)))
            }
            Kind::Switch => quote!(#slot),
            Kind::Count(_) => quote!((#slot != 0)),
            Kind::Optional(_) | Kind::Required(_) => quote!(#slot.is_some()),
            Kind::Many(_) if self.shape == Shape::OptionalVec => quote!(#slot.is_some()),
            Kind::Many(_) => quote!((!#slot.is_empty())),
        }
    }

    fn has_ref(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.keywords {
            return quote!((!#slot.is_empty()));
        }
        match &self.kind {
            Kind::Switch if self.negate.is_some() => {
                quote!((*#slot == ::core::option::Option::Some(true)))
            }
            Kind::Switch => quote!(*#slot),
            Kind::Count(_) => quote!((*#slot != 0)),
            Kind::Optional(_) | Kind::Required(_) => quote!(#slot.is_some()),
            Kind::Many(_) if self.shape == Shape::OptionalVec => quote!(#slot.is_some()),
            Kind::Many(_) => quote!((!#slot.is_empty())),
        }
    }

    fn assign(&self, value: TokenStream2, source: &str) -> TokenStream2 {
        let slot = slot(&self.ident);
        match &self.kind {
            Kind::Optional(ty) | Kind::Required(ty) => {
                self.set(self.source_value(ty, value, source))
            }
            Kind::Many(ty) if self.shape == Shape::Each => {
                let value = self.source_value(ty, value, source);
                quote!(#slot.push(::core::option::Option::Some(#value));)
            }
            Kind::Many(_) if self.shape == Shape::Signed => {
                self.push_value(&quote!(#slot), value, source, Some(quote!(true)))
            }
            Kind::Many(_) => self.pushing(|into| self.push_value(&into, value, source, None)),
            Kind::Switch | Kind::Count(_) => unreachable!("a switch or a count takes no value"),
        }
    }

    fn push_value(
        &self,
        into: &TokenStream2,
        value: TokenStream2,
        source: &str,
        sign: Option<TokenStream2>,
    ) -> TokenStream2 {
        let Kind::Many(ty) = &self.kind else {
            unreachable!("only a `Many` field pushes");
        };
        let item = |value: TokenStream2| match &sign {
            Some(sign) => quote!((#sign, #value)),
            None => value,
        };
        match self.delimiter {
            None => {
                let value = item(self.source_value(ty, value, source));
                quote!(#into.push(#value);)
            }
            Some(d) => {
                let piece = item(self.source_value(ty, quote!(__piece), source));
                quote!(for __piece in __wa::split(#value, #d) { #into.push(#piece); })
            }
        }
    }

    fn set(&self, value: TokenStream2) -> TokenStream2 {
        let slot = slot(&self.ident);
        let some = |value| quote!(::core::option::Option::Some(#value));
        match (&self.kind, self.shape) {
            (Kind::Optional(_), Shape::MaybeValue) => {
                let value = some(some(value));
                quote!(#slot = #value;)
            }
            (Kind::Optional(_) | Kind::Required(_), _) | (Kind::Many(_), Shape::OptionalVec) => {
                let value = some(value);
                quote!(#slot = #value;)
            }
            (Kind::Switch, _) if self.negate.is_some() => {
                let value = some(value);
                quote!(#slot = #value;)
            }
            _ => quote!(#slot = #value;),
        }
    }

    fn optional_read(&self, ty: &Type) -> TokenStream2 {
        let value = self.flag_value(ty, quote!(__value));
        let options = self.value_options();
        let read_opt = if self.numeric_numbers {
            quote!(read_value_signed_opt_with)
        } else {
            quote!(read_value_opt_with)
        };
        quote! {
            match __arg.#read_opt(__input, #options) {
                ::core::option::Option::Some(__value) => ::core::option::Option::Some(#value),
                ::core::option::Option::None => ::core::option::Option::None,
            }
        }
    }

    fn shown_default(&self) -> Option<String> {
        if self.hide_default_value {
            return None;
        }
        let stated = (!self.defaults.is_empty())
            .then(|| self.defaults.join(", "))
            .or_else(|| {
                let note = self.default_note.as_ref()?;
                note.constant.is_none().then(|| note.text.clone())
            });
        stated.or_else(|| self.computed_default())
    }

    fn shown_env(&self) -> Option<&str> {
        self.env.as_deref().filter(|_| !self.hide_env)
    }

    fn given_type(&self) -> TokenStream2 {
        let (option, vec) = (quote!(::core::option::Option), quote!(::std::vec::Vec));
        match (&self.kind, self.shape) {
            (Kind::Switch, _) => quote!(bool),
            (Kind::Count(ty) | Kind::Required(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#ty)
            }
            (Kind::Optional(ty), Shape::MaybeValue) => {
                let ty = type_tokens(ty);
                quote!(#option<#option<#ty>>)
            }
            (Kind::Optional(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#option<#ty>)
            }
            (Kind::Many(ty), Shape::OptionalVec) => {
                let ty = type_tokens(ty);
                quote!(#option<#vec<#ty>>)
            }
            (Kind::Many(ty), Shape::Grouped) => {
                let ty = type_tokens(ty);
                quote!(#vec<#vec<#ty>>)
            }
            (Kind::Many(ty), Shape::Each) => {
                let ty = type_tokens(ty);
                quote!(#vec<#option<#ty>>)
            }
            (Kind::Many(ty), Shape::Signed) => {
                let ty = type_tokens(ty);
                quote!(#vec<(bool, #ty)>)
            }
            (Kind::Many(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#vec<#ty>)
            }
        }
    }

    fn made_type(&self) -> TokenStream2 {
        match (&self.kind, self.shape) {
            (Kind::Count(ty) | Kind::Required(ty) | Kind::Optional(ty), _) => {
                let ty = type_tokens(ty);
                quote!(#ty)
            }
            (Kind::Many(ty), Shape::OptionalVec) => {
                let ty = type_tokens(ty);
                quote!(::std::vec::Vec<#ty>)
            }
            _ => self.given_type(),
        }
    }

    fn computed_default(&self) -> Option<String> {
        let (names, _) = self.default_from.as_ref()?;
        let names: Vec<String> = names.iter().map(|n| format!("`{n}`")).collect();
        Some(format!("from {}", names.join(", ")))
    }

    fn pushing(&self, push: impl FnOnce(TokenStream2) -> TokenStream2) -> TokenStream2 {
        let slot = slot(&self.ident);
        match self.shape {
            Shape::Plain => push(quote!(#slot)),
            Shape::OptionalVec => {
                let body = push(quote!(__into));
                quote!({
                    let __into = #slot.get_or_insert_with(::std::vec::Vec::new);
                    #body
                })
            }
            Shape::Grouped => {
                let body = push(quote!(__into));
                quote!({
                    let mut __into = ::std::vec::Vec::new();
                    #body
                    #slot.push(__into);
                })
            }
            Shape::Each | Shape::MaybeValue | Shape::Signed => {
                unreachable!("not a `Vec` of values")
            }
        }
    }

    fn clear(&self) -> TokenStream2 {
        let slot = slot(&self.ident);
        match self.shape {
            Shape::OptionalVec => quote!(#slot = ::core::option::Option::None;),
            _ => quote!(#slot.clear();),
        }
    }

    fn unset(&self, displaced: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.negate.is_some() {
            return quote!(#slot.is_none());
        }
        let has = self.has();
        let not_displaced = displaced.then(|| {
            let state = state_flag(&self.ident);
            quote!(&& !#state.displaced())
        });
        quote!(!#has #not_displaced)
    }

    fn fallback(&self, env: bool, displaced: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        if self.negate.is_some() {
            return self.negatable_fallback(env);
        }
        let unset = self.unset(displaced);
        let assign = |value: TokenStream2, source: &str| self.assign(value, source);
        if !env {
            if let Some(function) = &self.default_fn {
                let set = self.set(quote!(#function()));
                return quote!(if #unset { #set });
            }
            if self.defaults.is_empty() {
                return quote!();
            }
            let bytes = |value: &String| {
                let literal = lit_bytes(value);
                quote!(__wa::BStr::new(#literal))
            };
            if matches!(self.kind, Kind::Many(_))
                && !matches!(self.shape, Shape::Each | Shape::Signed)
            {
                let display = self.display();
                let assigns = self.pushing(|into| {
                    let pushes = self
                        .defaults
                        .iter()
                        .map(|v| self.push_value(&into, bytes(v), &display, None));
                    quote!(#(#pushes)*)
                });
                return quote!(if #unset { #assigns });
            }
            let assigns = self
                .defaults
                .iter()
                .map(|value| assign(bytes(value), &self.display()));
            return quote!(if #unset { #(#assigns)* });
        }
        self.env
            .as_ref()
            .map(|var| {
                let apply_from = |var: &str| match &self.kind {
                    Kind::Switch => quote!(#slot = __wa::env::truthy(&__raw);),
                    Kind::Count(ty) => {
                        let ty = type_tokens(ty);
                        quote! {
                            if let ::core::option::Option::Some(::core::result::Result::Ok(__n)) =
                                __raw.to_str().map(str::parse::<#ty>)
                            {
                                #slot = __n;
                            }
                        }
                    }
                    _ => {
                        let assign = assign(quote!(__value), &format!("${var}"));
                        quote! {
                            let __value = __wa::BStr::new(__raw.as_encoded_bytes());
                            #assign
                        }
                    }
                };
                let chain = self.env_chain(var, &apply_from);
                quote!(if #unset { #chain })
            })
            .unwrap_or_default()
    }

    fn env_chain(&self, env: &str, apply: &dyn Fn(&str) -> TokenStream2) -> TokenStream2 {
        let current = lit_str(env);
        let names = std::iter::once((env, false))
            .chain(self.env_fallback.iter().map(|name| (name.as_str(), false)))
            .chain(self.deprecated_env.iter().map(|name| (name.as_str(), true)));
        let branches = names.map(|(name, deprecated)| {
            let name_lit = lit_str(name);
            let apply = apply(name);
            let record = deprecated.then(
                || quote!(__wa::deprecated_env(#name_lit, ::core::option::Option::Some(#current));),
            );
            quote! {
                if let ::core::option::Option::Some(__raw) = __wa::env::var(#name_lit) {
                    #record
                    #apply
                }
            }
        });
        let branches: Vec<_> = branches.collect();
        quote!(#(#branches)else*)
    }

    fn negatable_fallback(&self, env: bool) -> TokenStream2 {
        let slot = slot(&self.ident);
        let value = if env {
            let Some(var) = &self.env else {
                return quote!();
            };
            let apply =
                |_: &str| quote!(#slot = ::core::option::Option::Some(__wa::env::truthy(&__raw)););
            self.env_chain(var, &apply)
        } else {
            match (&self.default_fn, self.defaults.first()) {
                (Some(function), _) => quote!(#slot = ::core::option::Option::Some(#function());),
                (None, Some(default)) => {
                    let default = default == "true";
                    quote!(#slot = ::core::option::Option::Some(#default);)
                }
                (None, None) => return quote!(),
            }
        };
        quote!(if #slot.is_none() { #value })
    }

    fn word_value(&self, ty: &Type, word: TokenStream2, display: &TokenStream2) -> TokenStream2 {
        let error =
            |cause| quote!(__wa::Error::invalid_value(#word.offset, #display, #word.value, #cause));
        let check = self.check(quote!(#word.value), error);
        if let Some(parsed) = self.parsed_with(&quote!(#word.value), error) {
            return quote!({ #check #parsed });
        }
        let (ty, unwrap) = self.parsed(ty);
        quote!({ #check #word.convert::<#ty>(#display)? #unwrap })
    }

    fn help_item(&self) -> TokenStream2 {
        let short = opt_char(self.short());
        let long = opt_str(self.longs().first().copied());
        let aliases = self.longs().into_iter().skip(1).map(lit_str);
        let visible_aliases = self.visible_aliases.iter().map(|s| lit_str(s));
        let value_names = self.value_names.iter().map(|s| lit_str(s));
        let negate = opt_str(self.negate.as_deref());
        let require_equals = self.require_equals;
        let global = self.is_global();
        let positional = self.is_positional();
        let trailing = self.double_dash() == DoubleDash::Required;
        let stop_flags = self.is_positional()
            && (self.double_dash() == DoubleDash::Automatic || self.stop_flags);
        let display = self.display();
        let value_name = if positional {
            opt_str(Some(&display))
        } else {
            opt_str(self.value_name.as_deref())
        };
        let shown = |expr: &TokenStream2| quote!(::winnow_args::__text!(@expr #expr));
        let (help, long_help) = match (&self.help_expr, &self.long_help_expr) {
            (Some(expr), _) => (shown(expr), shown(expr)),
            (None, Some(expr)) => (text(&self.help), shown(expr)),
            (None, None) => (text(&self.help), text(&self.long_help)),
        };
        let heading = opt_str(self.heading.as_deref());
        let admonitions = self.admonitions.iter().map(|(kind, said)| {
            let kind = kind.tokens();
            let said = said.help();
            quote!(::winnow_args::help::Admonition { kind: #kind, text: #said })
        });
        let hide = self.hide;
        let more_shorts = self.short_aliases.iter().map(|c| lit_char(*c));
        let plus = opt_char(self.plus);
        let optional_value = self.optional_value();
        let values = self.values;
        let more_values = self.values_max.is_some();
        let hint_tokens = match (&self.hint, value_type(self)) {
            (Some(hint), _) => {
                let hint = Ident::new(hint, Span::call_site());
                quote!(::winnow_args::complete::Hint::#hint)
            }
            (None, Some(ty)) => {
                let ty = type_tokens(&ty);
                quote!(<#ty as ::winnow_args::FromArg>::HINT)
            }
            (None, None) => quote!(::winnow_args::complete::Hint::Nothing),
        };
        let complete = match &self.complete {
            Some(function) => quote!(::core::option::Option::Some(#function)),
            None => quote!(::core::option::Option::None),
        };
        let required = matches!(self.kind, Kind::Required(_))
            && self.defaults.is_empty()
            && self.default_fn.is_none()
            && self.env.is_none()
            && self.default_from.is_none()
            && !self.keywords
            || self.required;
        let multiple = self.multiple();
        let note = self
            .default_note
            .as_ref()
            .and_then(|note| note.constant.as_ref());
        let default = match note {
            Some(note) if !self.hide_default_value && self.defaults.is_empty() => {
                quote!(::core::option::Option::Some(#note))
            }
            _ => opt_str(self.shown_default().as_deref()),
        };
        let env = opt_str(self.shown_env());
        let value_ty = value_type(self);
        let choices = match (&self.choices, value_ty.as_ref()) {
            (Some(choices), _) => {
                let choices = choices.iter().map(|c| lit_str(c));
                quote!(&[#(#choices),*])
            }
            (None, Some(ty)) => {
                let ty = type_tokens(ty);
                quote!(<#ty as ::winnow_args::FromArg>::CHOICES)
            }
            (None, None) => quote!(&[]),
        };
        let choice_help = choice_help_fn(
            &self.choice_help,
            self.choices.as_deref(),
            value_ty.as_ref(),
        );
        let hide_choices = self.hide_choices;
        let choices_open = self.choices_open;
        let deprecated = DeprecationDoc::tokens(self.deprecation.as_ref());
        let no_flag = self.no_flag;
        let env_names = self
            .env
            .iter()
            .chain(&self.env_fallback)
            .chain(&self.deprecated_env)
            .map(|name| lit_str(name));
        quote! {
            ::winnow_args::help::Item {
                short: #short,
                long: #long,
                aliases: &[#(#aliases),*],
                visible_aliases: &[#(#visible_aliases),*],
                negate: #negate,
                value_name: #value_name,
                value_names: &[#(#value_names),*],
                help: #help,
                long_help: #long_help,
                heading: #heading,
                hide: #hide,
                positional: #positional,
                required: #required,
                multiple: #multiple,
                trailing: #trailing,
                stop_flags: #stop_flags,
                default: #default,
                env: #env,
                choices: #choices,
                choice_help: #choice_help,
                hide_choices: #hide_choices,
                choices_open: #choices_open,
                deprecated: #deprecated,
                require_equals: #require_equals,
                global: #global,
                more_shorts: &[#(#more_shorts),*],
                plus: #plus,
                optional_value: #optional_value,
                values: #values,
                more_values: #more_values,
                hint: #hint_tokens,
                complete: #complete,
                admonitions: &[#(#admonitions),*],
                warning: "",
                no_flag: #no_flag,
                env_names: &[#(#env_names),*],
            }
        }
    }
}

/// A flag's occurrence state: given, and displaced by an `overrides` winner.
fn state_flag(ident: &Ident) -> Ident {
    format_ident!("__state_{}", ident)
}

/// An `arg_group` field's seen-member bitmask slot, so a flattened struct's
/// `bind` can detect a conflicting second member too.
fn seen_flag(ident: &Ident) -> Ident {
    format_ident!(
        "__seen_{}",
        slot(ident).to_string().trim_start_matches("__slot_")
    )
}

fn slot(ident: &Ident) -> Ident {
    let name = ident.to_string();
    let name = name.trim_start_matches("r#");
    let bare = name.trim_start_matches('_');
    let underscores = name.len() - bare.len();
    if underscores == 0 {
        format_ident!("__slot_{}", bare)
    } else {
        format_ident!("__slot{}_{}", "u".repeat(underscores), bare)
    }
}

fn index_of(fields: &[Field], f: &Field) -> usize {
    fields
        .iter()
        .position(|g| g.ident == f.ident)
        .expect("a field of this struct")
}

// ---- struct-level options --------------------------------------------------

/// `spec = "Name"` on a type, field or variant.  The last one wins, its text
/// is a string literal or `env!("VAR")`, and it is a file name.
fn spec_name(attrs: &[Attribute]) -> Result<Option<String>> {
    let mut name: Option<(String, Span)> = None;
    for raw in grammar::raw_options(attrs)? {
        if raw.key.is("spec") {
            name = Some((raw.text_value()?, raw.value_span()));
        }
    }
    let Some((name, span)) = name else {
        return Ok(None);
    };
    if name.is_empty() || name.contains(['/', '\\', ':', '.']) {
        return Err(err(
            span,
            "`spec` is a name as a type's is: a file is named after it",
        ));
    }
    Ok(Some(name))
}

fn filed(input: &DeriveInput) -> Result<String> {
    common::filed(input)
}

/// The name a field's value type is filed under: its `spec`, or the type's own.
#[cfg(doc_fragments)]
fn choices_name(spec: &crate::spec::Spec, stated: Option<&String>, ty: &Type) -> Option<String> {
    stated.cloned().or_else(|| spec.type_path(ty))
}

/// The name the value type's choices are looked for under.
#[cfg(doc_fragments)]
fn choices_link(spec: &crate::spec::Spec, field: &Field) -> Option<String> {
    choices_name(spec, field.spec.as_ref(), &value_type(field)?)
}

/// A documentation build fails where the choices stated on a field are not
/// those of its type, so that a list written twice cannot drift.
#[cfg(doc_fragments)]
fn spec_check_stated(
    generics: &winnow_syn::generics::Generics,
    field: &Field,
) -> Option<TokenStream2> {
    let stated = field.choices.as_ref()?;
    let ty = value_type(field).filter(|_| generics.params.is_empty())?;
    Some(quote::quote_spanned! {ty.span()=>
        const _: () = ::core::assert!(
            ::winnow_args::__private::stated_choices::<#ty>(&[#(#stated),*]),
            "the choices stated on this field are not those of its type, in number, spelling or order",
        );
    })
}

/// One item of a fragment, from the field's parsed options.
#[cfg(doc_fragments)]
fn spec_item(spec: &crate::spec::Spec, field: &Field) -> Result<crate::spec::ItemDoc> {
    let longs = field.longs();
    let keywords = if field.keywords {
        match &field.kind {
            Kind::Required(ty) => Some(spec.spec_type(field.spec.clone(), ty)?),
            _ => return Err(err(field.ident.span(), "`keywords` needs a named type")),
        }
    } else {
        None
    };
    let required = (matches!(field.kind, Kind::Required(_))
        && field.defaults.is_empty()
        && field.default_fn.is_none()
        && field.env.is_none()
        && field.default_from.is_none()
        && !field.keywords)
        || field.required;
    Ok(crate::spec::ItemDoc {
        short: field.short(),
        more_shorts: field.short_aliases.clone(),
        plus: field.plus,
        long: longs.first().map(|name| (*name).to_owned()),
        aliases: longs
            .iter()
            .skip(1)
            .map(|name| (*name).to_owned())
            .collect(),
        visible_aliases: field.visible_aliases.clone(),
        value_names: field.value_names.clone(),
        negate: field.negate.clone(),
        value_name: if field.is_positional() {
            Some(field.display())
        } else {
            field.value_name.clone()
        },
        help: field.help.clone(),
        long_help: field.long_help.clone(),
        heading: field.heading.clone(),
        surface: field.surface.clone(),
        available_if: field.available_if.clone(),
        hide: field.hide,
        positional: field.is_positional(),
        required,
        multiple: field.multiple(),
        trailing: field.double_dash() == DoubleDash::Required,
        default: field.shown_default(),
        env: field.shown_env().map(str::to_owned),
        choices: field.choices.clone().unwrap_or_default(),
        choice_help: field.choice_help.clone(),
        hide_choices: field.hide_choices,
        choices_open: field.choices_open,
        env_fallback: field.env_fallback.clone(),
        deprecated_env: field.deprecated_env.clone(),
        deprecated: field.deprecation.as_ref().map(|doc| {
            (
                doc.message.text.clone(),
                doc.warn_at.clone(),
                doc.remove_at.clone(),
            )
        }),
        no_flag: field.no_flag,
        choices_ty: if field.arg_group.is_some() {
            None
        } else {
            choices_link(spec, field)
        },
        require_equals: field.require_equals,
        global: field.is_global(),
        optional_value: field.optional_value(),
        values: field.values,
        more_values: field.values_max.is_some(),
        two_dashes: field.two_dashes,
        prefix: field.prefix,
        stop_flags: field.stop_flags,
        keywords,
        admonitions: field
            .admonitions
            .iter()
            .map(|(kind, said)| [kind.name().to_owned(), said.page("")])
            .filter(|[_, text]| !text.is_empty())
            .collect(),
        effect: field.effect.clone(),
    })
}

struct Group {
    name: String,
    required: bool,
    multiple: bool,
    message: Option<String>,
}

/// A documented environment variable: `env("NAME", …)` on a command.
#[derive(Default)]
struct EnvDoc {
    name: String,
    help: String,
    long_help: String,
    default_note: String,
    deprecated: Option<(String, Option<String>, Option<String>)>,
    hide: bool,
    in_short_help: bool,
    choices: Vec<String>,
    choice_help: Vec<String>,
    hide_choices: bool,
}

/// A form a command's output takes.
#[derive(Clone)]
pub(crate) struct OutputDoc {
    pub name: String,
    pub default: bool,
    pub framing: String,
    pub help: String,
}

#[derive(Default)]
struct StructOptions {
    override_self: Option<OverrideSelf>,
    subcommand_negates_reqs: bool,
    args_conflicts_with_subcommands: bool,
    subcommand_precedence_over_arg: bool,
    dont_delimit_trailing_values: bool,
    arg_required_else_help: bool,
    groups: Vec<Group>,
    restart_token: Option<String>,
    default_subcommand: Option<String>,
    default_subcommand_flags: bool,
    default_subcommand_help: bool,
    default_subcommand_on_empty: bool,
    flatten_help: bool,
    next_help_heading: Option<String>,
    headings: Vec<(String, String)>,
    surface: Option<String>,
    available_if: Vec<String>,
    examples: Vec<[String; 3]>,
    /// Each a form the command's output takes, for the pages.
    outputs: Vec<OutputDoc>,
    /// Each a status and what it means, for the pages.
    exit_codes: Vec<(u8, String)>,
    /// Each an environment variable the command documents but no flag reads.
    env_vars: Vec<EnvDoc>,
    effect: Option<String>,
    validate: Option<TokenStream2>,
    name: String,
    version: Option<TokenStream2>,
    version_text: String,
    author: Option<String>,
    about: Option<Said>,
    long_about: Option<Said>,
    after_help: Said,
    after_long_help: Said,
    before_help: Said,
    before_long_help: Said,
    usage: Said,
    long_version: Option<TokenStream2>,
    disable_help_flag: bool,
    disable_help_short: bool,
    brief_help: bool,
    disable_version_flag: bool,
    disable_help_subcommand: bool,
    unknown_flags_value: bool,
    long_only: bool,
    plus_options: bool,
    multicall: bool,
    /// `unknown_env(prefix = "…", check = …)`: the prefix and the check.
    unknown_env: Option<(String, Option<TokenStream2>)>,
}

fn struct_options(input: &DeriveInput) -> Result<StructOptions> {
    let mut options = StructOptions::default();
    for attr in common::ours_attrs(&input.attrs) {
        grammar::options(attr, |input: &mut Tokens<'_>| {
            struct_option(input, &mut options)
        })?;
    }
    Ok(options)
}

fn is_bool_word(word: &str) -> bool {
    matches!(word, "true" | "false")
}

const UNKNOWN_OPTION: &str = "unknown `arg` option; expected one of `short`, `long`, `alias`, `visible_alias`, `global`, `count`, \
     `positional`, `value_name`, `double_dash`, `subcommand`, `flatten`, `sequence`, `unknown`, `skip`, \
     `delimiter`, `choices`, `choices_strict`, `hide_choices`, `env`, `env_fallback`, `deprecated_env`, `no_flag`, `default`, `default_missing`, `allow_negative_numbers`, `numeric`, \
     `allow_hyphen_values`, `require_equals`, `keep_equals`, `detached_only`, `negate`, `bool_value`, `two_dashes`, `prefix`, `values`, `value_names`, \
     `value_terminator`, `default_fn`, `default_from`, `default_note`, `default_if`, `from_str`, `parse_with`, \
     `stop_flags`, `plus`, `keywords`, `conflicts`, `overrides`, `override_self`, `requires`, `required`, `required_unless`, `required_unless_all`, `required_if`, `required_if_all`, `requires_if`, `exclusive`, \
     `group`, `arg_group`, `help`, `long_help`, `verbatim_doc_comment`, `help_heading`, `surface`, `available_if`, `note`, `warning`, `effect`, `hide`, `hide_default_value`, `hide_env`, `display_order`, `deprecated`, `deprecated_warn_at`, `deprecated_remove_at`, `hint`, `complete`";

// ---- field options ---------------------------------------------------------

/// Every option a field's `#[arg(...)]` attributes can give, as read so far.
#[derive(Default)]
struct FieldOpts {
    bare: String,
    short: Option<char>,
    long: Option<String>,
    positional: bool,
    count: bool,
    subcommand: bool,
    global: bool,
    alias: Vec<String>,
    delimiter: Option<u8>,
    choices: Option<Vec<String>>,
    choice_help: Vec<String>,
    hide_choices: bool,
    choices_open: bool,
    help_expr: Option<TokenStream2>,
    long_help_expr: Option<TokenStream2>,
    deprecation: Option<DeprecationDoc>,
    env_fallback: Vec<String>,
    deprecated_env: Vec<String>,
    env: Option<String>,
    defaults: Vec<String>,
    double_dash: Option<DoubleDash>,
    default_missing: Option<String>,
    negative_numbers: bool,
    numeric_numbers: bool,
    hyphen_values: bool,
    require_equals: bool,
    keep_equals: bool,
    detached_only: bool,
    two_dashes: bool,
    prefix: bool,
    values: usize,
    values_max: Option<usize>,
    value_terminator: Option<String>,
    default_fn: Option<TokenStream>,
    default_note: Option<Said>,
    default_ifs: Vec<(String, Option<String>, String)>,
    default_from: Option<(Vec<Ident>, TokenStream)>,
    stop_flags: bool,
    plus: Option<char>,
    keywords: bool,
    short_aliases: Vec<char>,
    visible: Vec<String>,
    negate: Option<Option<String>>,
    help: Option<String>,
    long_help: Option<String>,
    heading: Option<String>,
    hide: bool,
    surface: Option<String>,
    available_if: Vec<String>,
    admonitions: Vec<(Admonition, Said)>,
    hide_default_value: bool,
    hide_env: bool,
    display_order: Option<usize>,
    from_str: bool,
    parse_with: Option<TokenStream>,
    bool_value: bool,
    value_names: Vec<String>,
    effect: Option<String>,
    conflicts: Vec<(String, Option<String>)>,
    overrides: Vec<String>,
    requires: Vec<(String, Option<String>)>,
    override_self: Option<OverrideSelf>,
    required: bool,
    required_unless: Vec<String>,
    group: Option<String>,
    required_unless_all: Vec<String>,
    required_ifs: Vec<(String, Option<String>)>,
    required_if_all: Vec<(String, Option<String>)>,
    requires_ifs: Vec<(String, String)>,
    exclusive: bool,
    value_name: Option<String>,
    hint: Option<String>,
    complete: Option<TokenStream>,
    /// `arg_group`: the field holds an enum whose variants are the flags.
    arg_group: bool,
    /// `no_flag`: read from `env` only, no word sets it.
    no_flag: bool,
}

/// `= "text"`, `= env!(...)`, or any other expression only the running program can read: its
/// tokens, and its text when the derive can know it.
fn constant_text<'t>(
    key: Span,
) -> impl Parser<Tokens<'t>, (TokenStream2, Option<String>), SpanError> {
    let literal = terminated(
        grammar::string.with_taken(),
        peek(alt((P(',').void(), eof.void()))),
    );
    let literal = literal
        .map(|((text, _), raw): (_, &[TokenTree])| (raw.iter().cloned().collect(), Some(text)));
    let env = grammar::env_text.map(|(text, _)| (lit_str(&text), Some(text)));
    let constant =
        winnow_syn::attrs::expr.map(|raw: &[TokenTree]| (raw.iter().cloned().collect(), None));
    value_or(key, "expected a value", alt((literal, env, constant)))
}

/// Help prose, as [`constant_text`] reads it.
fn said<'t>(key: Span) -> impl Parser<Tokens<'t>, Said, SpanError> {
    constant_text(key).map(|(constant, text)| match text {
        Some(text) => Said {
            text,
            constant: None,
        },
        None => Said {
            text: String::new(),
            constant: Some(constant),
        },
    })
}

/// `("text", name = "…", …)`: the text, and what each of `names` is given.
fn titled<const N: usize>(
    input: &mut Tokens<'_>,
    key: Span,
    names: [&'static str; N],
) -> grammar::Parsed<(String, [String; N])> {
    needs_group(input, key, "expected a parenthesised value")?;
    let expected = format!("expected {}", names.map(|n| format!("`{n}`")).join(" or "));
    parens(move |input: &mut Tokens<'_>| {
        if input.is_empty() {
            return grammar::fail(key, TEXT_EXPECTED);
        }
        let text = item_or(TEXT_EXPECTED, text_only).parse_next(input)?;
        let mut given = [const { String::new() }; N];
        while P(',').parse_next(input).is_ok() && !input.is_empty() {
            let at = input[0].span();
            let name = grammar::ident
                .parse_next(input)
                .or_else(|_| grammar::fail(at, &*expected))?;
            let Some(slot) = names.iter().position(|n| name == n) else {
                return grammar::fail(name.span(), &*expected);
            };
            P('=')
                .parse_next(input)
                .or_else(|_| grammar::fail(at, &*expected))?;
            given[slot] = item_or(TEXT_EXPECTED, text_only).parse_next(input)?;
        }
        Ok((text, given))
    })
    .parse_next(input)
}

/// `group("name", required, multiple, message = "…")`.
fn group_option(input: &mut Tokens<'_>, key: Span) -> grammar::Parsed<Group> {
    needs_group(input, key, "expected `group(\"name\", ...)`")?;
    let expected = "expected `required`, `multiple` or `message`";
    parens(move |input: &mut Tokens<'_>| {
        if input.is_empty() {
            return grammar::fail(key, TEXT_EXPECTED);
        }
        let mut group = Group {
            name: item_or(TEXT_EXPECTED, text_only).parse_next(input)?,
            required: false,
            multiple: false,
            message: None,
        };
        while !input.is_empty() {
            if P(',').parse_next(input).is_err() {
                let span = input.first().map_or(key, TokenTree::span);
                return grammar::fail(span, "expected `,`");
            }
            let at = input.first().map_or(key, TokenTree::span);
            let name = grammar::ident
                .parse_next(input)
                .or_else(|_| grammar::fail(at, expected))?;
            match name.to_string().as_str() {
                "required" => group.required = true,
                "multiple" => group.multiple = true,
                "message" => {
                    P('=')
                        .parse_next(input)
                        .or_else(|_| grammar::fail(at, expected))?;
                    group.message = Some(item_or(TEXT_EXPECTED, text_only).parse_next(input)?);
                }
                _ => return grammar::fail(name.span(), expected),
            }
        }
        Ok(group)
    })
    .parse_next(input)
}

/// `output("name", default, framing = …, help = …)`: only documentation builds read it, but its
/// keys are checked.
fn output_option(
    input: &mut Tokens<'_>,
    key: Span,
    outputs: &mut Vec<OutputDoc>,
) -> grammar::Parsed<()> {
    needs_group(input, key, "expected `output(\"name\", ...)`")?;
    let expected = "expected `default`, `framing` or `help`";
    let mut output = OutputDoc {
        name: String::new(),
        default: false,
        framing: String::new(),
        help: String::new(),
    };
    parens(|input: &mut Tokens<'_>| {
        output.name =
            item_or(TEXT_EXPECTED, grammar::text.map(|(text, _)| text)).parse_next(input)?;
        while P(',').parse_next(input).is_ok() && !input.is_empty() {
            let at = input[0].span();
            let name = grammar::ident
                .parse_next(input)
                .or_else(|_| grammar::fail(at, expected))?;
            if name == "default" {
                output.default = true;
                continue;
            }
            if !["framing", "help"].iter().any(|k| name == k) {
                return grammar::fail(name.span(), expected);
            }
            P('=').parse_next(input)?;
            let value = item_or(TEXT_EXPECTED, text_only).parse_next(input)?;
            if name == "framing" {
                output.framing = value;
            } else {
                output.help = value;
            }
        }
        Ok(())
    })
    .parse_next(input)?;
    outputs.push(output);
    Ok(())
}

const ENV_OPTIONS: &str = "expected `help`, `long_help`, `default_note`, `deprecated`, \
     `choices(…)`, `hide`, `in_short_help` or `hide_choices`";

fn unknown_env_option(name: &str) -> String {
    format!("unknown `env` option `{name}`; {ENV_OPTIONS}")
}

/// `env("NAME", help = "…", …)`: a variable the command documents but no flag
/// reads. Nothing is read at run time; the entry is help and pages data only.
fn env_doc(input: &mut Tokens<'_>, key: Span) -> grammar::Parsed<EnvDoc> {
    needs_group(input, key, "expected `env(\"NAME\", ...)`")?;
    parens(move |input: &mut Tokens<'_>| {
        if input.is_empty() {
            return grammar::fail(key, TEXT_EXPECTED);
        }
        let mut doc = EnvDoc {
            name: grammar::string.map(|(name, _)| name).parse_next(input)?,
            ..EnvDoc::default()
        };
        while P(',').parse_next(input).is_ok() && !input.is_empty() {
            let at = input[0].span();
            let name = grammar::ident
                .parse_next(input)
                .or_else(|_| grammar::fail(at, ENV_OPTIONS))?;
            let which = name.to_string();
            if grammar::has_eq(input) {
                let _ = P('=').parse_next(input)?;
                let value = || item_or(TEXT_EXPECTED, text_only);
                match which.as_str() {
                    "help" => doc.help = value().parse_next(input)?,
                    "long_help" => doc.long_help = value().parse_next(input)?,
                    "default_note" => doc.default_note = value().parse_next(input)?,
                    "deprecated" => doc.deprecated = Some((value().parse_next(input)?, None, None)),
                    other => return grammar::fail(name.span(), unknown_env_option(other)),
                }
            } else if grammar::is_parens(input) {
                if which != "choices" {
                    if matches!(
                        which.as_str(),
                        "help" | "long_help" | "default_note" | "deprecated"
                    ) {
                        return grammar::fail(
                            name.span(),
                            format!("`{which}` takes text: `{which} = \"…\"`"),
                        );
                    }
                    return grammar::fail(name.span(), unknown_env_option(&which));
                }
                let choices = parens_list(TEXT_EXPECTED, choice).parse_next(input)?;
                let (names, helps): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
                doc.choices = names;
                if helps.iter().any(|help| !help.is_empty()) {
                    doc.choice_help = helps;
                }
            } else {
                match which.as_str() {
                    "hide" => doc.hide = true,
                    "in_short_help" => doc.in_short_help = true,
                    "hide_choices" => doc.hide_choices = true,
                    other => return grammar::fail(name.span(), unknown_env_option(other)),
                }
            }
        }
        Ok(doc)
    })
    .parse_next(input)
}

/// `exit_code(n, "meaning")`: checked, and read only by documentation builds.
fn exit_code_option(
    input: &mut Tokens<'_>,
    key: Span,
    exit_codes: &mut Vec<(u8, String)>,
) -> grammar::Parsed<()> {
    needs_group(input, key, "expected `exit_code(n, \"meaning\")`")?;
    parens(move |input: &mut Tokens<'_>| {
        if input.is_empty() {
            return grammar::fail(key, "expected a number");
        }
        let code = item_or("expected a number", grammar::uint_lit::<u8>).parse_next(input)?;
        if P(',').parse_next(input).is_err() {
            let span = input.first().map_or(key, TokenTree::span);
            return grammar::fail(span, "expected `,`");
        }
        let help = item_or(TEXT_EXPECTED, grammar::text.map(|(text, _)| text)).parse_next(input)?;
        grammar::skip_rest(input)?;
        exit_codes.push((code, help));
        Ok(())
    })
    .parse_next(input)
}

type UnknownEnvPolicy = (Option<(String, Span)>, Option<TokenStream2>);

/// `unknown_env(prefix = "MOQ_", check = judge)`: the prefix, and the check
/// when one is given. An empty prefix is refused at its literal.
fn unknown_env_policy(input: &mut Tokens<'_>, key: Span) -> grammar::Parsed<UnknownEnvPolicy> {
    needs_group(
        input,
        key,
        "expected `unknown_env(prefix = \"…\", check = …)`",
    )?;
    parens(move |input: &mut Tokens<'_>| {
        let mut prefix: Option<(String, Span)> = None;
        let mut check: Option<TokenStream2> = None;
        while !input.is_empty() {
            let at = input.first().map_or(key, TokenTree::span);
            let name = grammar::ident
                .parse_next(input)
                .or_else(|_| grammar::fail(at, "expected `prefix = \"…\"` or `check = …`"))?;
            match name.to_string().as_str() {
                "prefix" => {
                    if P('=').parse_next(input).is_err() {
                        return grammar::fail(at, "expected `prefix = \"…\"`");
                    }
                    prefix = Some(grammar::text.parse_next(input)?);
                }
                "check" => {
                    if !grammar::has_eq(input) {
                        return grammar::fail(at, "expected `check = …`");
                    }
                    check = Some(grammar::expression(key).parse_next(input)?)
                }
                _ => return grammar::fail(at, "expected `prefix = \"…\"` or `check = …`"),
            }
            if P(',').parse_next(input).is_err() || input.is_empty() {
                break;
            }
        }
        if let Some((prefix, span)) = &prefix
            && prefix.is_empty()
        {
            return grammar::fail(*span, "an empty prefix would refuse every variable");
        }
        Ok((prefix, check))
    })
    .parse_next(input)
}

const STRUCT_OPTIONS: &str = "expected `group(\"name\", ...)`, `restart_token`, `default_subcommand`, \
     `default_subcommand_flags`, `default_subcommand_help`, `default_subcommand_on_empty`, `arg_required_else_help`, `override_self`, `subcommand_negates_reqs`, `args_conflicts_with_subcommands`, `subcommand_precedence_over_arg`, `dont_delimit_trailing_values`, `unknown_flags`, `long_only`, \
     `plus_options`, `multicall`, `unknown_env`, `validate`, `name`, `version`, `author`, `about`, `long_about`, `verbatim_doc_comment`, `after_help`, `after_long_help`, `before_help`, `before_long_help`, `usage`, \
     `long_version`, `brief_help`, `example`, \
     `heading(\"title\", help = ...)`, `next_help_heading`, `flatten_help`, `surface`, `available_if`, \
     `effect`, `output(\"name\", ...)`, `exit_code(n, \"meaning\")` or a `disable_*` option";

fn struct_option(input: &mut Tokens<'_>, o: &mut StructOptions) -> grammar::Parsed<()> {
    let start = input.peek_finish();
    let key = winnow_syn::attrs::key(input)?;
    let k = key.span;
    let is = |name: &str| key.is(name);
    if is("verbatim_doc_comment") {
        // A flag, read from the raw options by `common::flag`.
    } else if is("spec") {
        // Read by `common::filed`; read here too, so a bad value errors here.
        grammar::takes_value(input, &key, "\"…\"")?;
        text_of(k).void().parse_next(input)?;
    } else if is("restart_token") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.restart_token = Some(text_of(k).parse_next(input)?);
    } else if is("default_subcommand") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.default_subcommand = Some(text_of(k).parse_next(input)?);
    } else if is("next_help_heading") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.next_help_heading = Some(text_of(k).parse_next(input)?);
    } else if is("heading") {
        let (title, [help]) = titled(input, k, ["help"])?;
        o.headings.push((title, help));
    } else if is("surface") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.surface = Some(text_of(k).parse_next(input)?);
    } else if is("available_if") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.available_if.extend(names(k).parse_next(input)?);
    } else if is("effect") {
        grammar::takes_value(input, &key, "\"read\"")?;
        let words = &["read", "write", "destructive"];
        o.effect = Some(
            one_of(k, words, "expected \"read\", \"write\" or \"destructive\"")
                .parse_next(input)?,
        );
    } else if is("example") {
        let example = if grammar::has_eq(input) {
            [text_of(k).parse_next(input)?, String::new(), String::new()]
        } else {
            let (code, [header, help]) = titled(input, k, ["header", "help"])?;
            [code, header, help]
        };
        o.examples.push(example);
    } else if is("validate") {
        grammar::takes_value(input, &key, "…")?;
        let validate = expression(k).parse_next(input)?;
        if o.validate.replace(validate).is_some() {
            return grammar::fail(entry_span(start, input), "`validate` is given twice");
        }
    } else if is("override_self") {
        grammar::takes_value(input, &key, "\"last\"")?;
        let mode = one_of(
            k,
            &["last", "first", "error"],
            "expected \"last\", \"first\" or \"error\"",
        )
        .parse_next(input)?;
        o.override_self = Some(match mode.as_str() {
            "last" => OverrideSelf::Last,
            "first" => OverrideSelf::First,
            _ => OverrideSelf::Error,
        });
    } else if is("unknown_flags") {
        grammar::takes_value(input, &key, "\"value\"")?;
        let mode =
            one_of(k, &["value", "error"], "expected \"value\" or \"error\"").parse_next(input)?;
        o.unknown_flags_value = mode == "value";
    } else if is("name") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.name = text_of(k).parse_next(input)?;
    } else if is("author") {
        o.author = if grammar::has_eq(input) {
            Some(text_of(k).parse_next(input)?)
        } else {
            std::env::var("CARGO_PKG_AUTHORS").ok()
        }
        .filter(|author| !author.is_empty());
    } else if is("version") {
        let (version, text) = if grammar::has_eq(input) {
            constant_text(k).parse_next(input)?
        } else {
            let text = std::env::var("CARGO_PKG_VERSION").ok();
            (quote!(::core::env!("CARGO_PKG_VERSION")), text)
        };
        o.version = Some(version);
        o.version_text = text.unwrap_or_default();
    } else if is("about") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.about = Some(said(k).parse_next(input)?);
    } else if is("long_about") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.long_about = Some(said(k).parse_next(input)?);
    } else if is("long_version") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.long_version = Some(constant_text(k).parse_next(input)?.0);
    } else if is("after_help") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.after_help = said(k).parse_next(input)?;
    } else if is("after_long_help") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.after_long_help = said(k).parse_next(input)?;
    } else if is("before_help") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.before_help = said(k).parse_next(input)?;
    } else if is("before_long_help") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.before_long_help = said(k).parse_next(input)?;
    } else if is("usage") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.usage = said(k).parse_next(input)?;
    } else if is("output") {
        output_option(input, k, &mut o.outputs)?;
    } else if is("exit_code") {
        exit_code_option(input, k, &mut o.exit_codes)?;
    } else if is("group") {
        o.groups.push(group_option(input, k)?);
    } else if is("env") {
        o.env_vars.push(env_doc(input, k)?);
    } else if is("unknown_env") {
        let (prefix, check) = unknown_env_policy(input, k)?;
        let Some(prefix) = prefix else {
            let used = &start[..start.len() - input.len()];
            let (first, last) = (used[0].span(), used[used.len() - 1].span());
            return Err(
                SpanError::ranged(first, last, "`unknown_env` needs a `prefix = \"…\"`").cut(),
            );
        };
        o.unknown_env = Some((prefix.0, check));
    } else {
        let flag = match () {
            _ if is("default_subcommand_flags") => &mut o.default_subcommand_flags,
            _ if is("default_subcommand_on_empty") => &mut o.default_subcommand_on_empty,
            _ if is("default_subcommand_help") => &mut o.default_subcommand_help,
            _ if is("flatten_help") => &mut o.flatten_help,
            _ if is("arg_required_else_help") => &mut o.arg_required_else_help,
            _ if is("subcommand_negates_reqs") => &mut o.subcommand_negates_reqs,
            _ if is("args_conflicts_with_subcommands") => &mut o.args_conflicts_with_subcommands,
            _ if is("subcommand_precedence_over_arg") => &mut o.subcommand_precedence_over_arg,
            _ if is("dont_delimit_trailing_values") => &mut o.dont_delimit_trailing_values,
            _ if is("long_only") => &mut o.long_only,
            _ if is("plus_options") => &mut o.plus_options,
            _ if is("multicall") => &mut o.multicall,
            _ if is("disable_help_flag") => &mut o.disable_help_flag,
            _ if is("disable_help_short") => &mut o.disable_help_short,
            _ if is("brief_help") => &mut o.brief_help,
            _ if is("disable_version_flag") => &mut o.disable_version_flag,
            _ if is("disable_help_subcommand") => &mut o.disable_help_subcommand,
            _ => {
                skip_value(input)?;
                return grammar::fail(entry_span(start, input), STRUCT_OPTIONS);
            }
        };
        *flag = true;
    }
    Ok(())
}

/// `"name"`, or `message = "text"` for every name of the entry.
enum Related {
    Name(String),
    Message(String),
}

fn related_part(input: &mut Tokens<'_>) -> grammar::Parsed<Related> {
    // `global("--flag")`: an ancestor's global flag, marked for the rules.
    if let [TokenTree::Ident(key), TokenTree::Group(group), ..] = &input[..]
        && winnow_syn::ident_is(key, "global")
        && group.delimiter() == Delimiter::Parenthesis
    {
        let inner: Vec<TokenTree> = group.stream().into_iter().collect();
        let spelling = terminated(text_only, eof).parse_next(&mut Tokens::new(&inner))?;
        let _ = any::<_, SpanError>.parse_next(input)?;
        let _ = any::<_, SpanError>.parse_next(input)?;
        return Ok(Related::Name(format!("{GLOBAL_MARK}{spelling}")));
    }
    if let [TokenTree::Ident(key), TokenTree::Punct(eq), ..] = &input[..]
        && eq.as_char() == '='
    {
        if !winnow_syn::ident_is(key, "message") {
            return grammar::fail(key.span(), "expected a selector or `message`");
        }
        let message = preceded((any, any), item_or(TEXT_EXPECTED, text_only));
        return message.map(Related::Message).parse_next(input);
    }
    text_only.map(Related::Name).parse_next(input)
}

fn choice(input: &mut Tokens<'_>) -> grammar::Parsed<(String, String)> {
    (
        text_only,
        opt(preceded(P('='), item_or(TEXT_EXPECTED, text_only))),
    )
        .map(|(name, help)| (name, help.unwrap_or_default()))
        .parse_next(input)
}

/// `values = 2`, `1..`, `..=3` or `1..4`.
fn value_range(input: &mut Tokens<'_>) -> grammar::Parsed<(usize, Option<usize>)> {
    let at = input.first().map_or_else(Span::call_site, TokenTree::span);
    let min = opt(grammar::usize_lit).parse_next(input)?;
    let range = opt(preceded(
        (P('.'), P('.')),
        (opt(P('=')), opt(grammar::usize_lit)),
    ))
    .parse_next(input)?;
    let (min, max) = match (min, range) {
        (None, None) => return grammar::fail(at, "expected a number"),
        (Some(min), None) => (min, None),
        (min, Some((closed, end))) => {
            let max = match end {
                None => usize::MAX,
                Some(end) if closed.is_some() => end,
                Some(end) => end.saturating_sub(1),
            };
            (min.unwrap_or(1), Some(max))
        }
    };
    if min == 0 || max.is_some_and(|max| max < min) {
        return grammar::fail(
            at,
            "`values` is at least 1, and a range does not end below its start",
        );
    }
    Ok((min, max))
}

fn field_option(input: &mut Tokens<'_>, o: &mut FieldOpts) -> grammar::Parsed<()> {
    let start = input.peek_finish();
    let key = winnow_syn::attrs::key(input)?;
    let k = key.span;
    let is = |name: &str| key.is(name);
    let char_value = |input: &mut Tokens<'_>| {
        value_or(k, "expected character literal", grammar::char_lit).parse_next(input)
    };
    let texts = |input: &mut Tokens<'_>| parens_list(TEXT_EXPECTED, text_only).parse_next(input);
    if is("hint") {
        grammar::takes_value(input, &key, "\"file\"")?;
        let words = &["file", "dir", "command", "none"];
        let name = one_of(
            k,
            words,
            "a hint is \"file\", \"dir\", \"command\" or \"none\"",
        )
        .parse_next(input)?;
        let hint = ["Files", "Dirs", "Commands", "Nothing"]
            [words.iter().position(|w| *w == name).expect("checked")];
        o.hint = Some(hint.to_owned());
    } else if is("complete") {
        grammar::takes_value(input, &key, "…")?;
        o.complete = Some(grammar::path_expression(k).parse_next(input)?);
    } else if is("short") {
        let c = match input.first() {
            Some(TokenTree::Punct(p)) if p.as_char() == '=' => char_value(input)?,
            _ => o
                .bare
                .chars()
                .next()
                .ok_or_else(|| SpanError::new_owned(k, "cannot infer a short name").cut())?,
        };
        match o.short {
            None => o.short = Some(c),
            Some(_) => o.short_aliases.push(c),
        }
    } else if is("long") {
        let name = match input.first() {
            Some(TokenTree::Punct(p)) if p.as_char() == '=' => text_of(k).parse_next(input)?,
            _ => o.bare.replace('_', "-"),
        };
        match o.long {
            None => o.long = Some(name),
            Some(_) => o.alias.push(name),
        }
    } else if is("alias") {
        grammar::takes_value(input, &key, "\"--x\"")?;
        o.alias.extend(names(k).parse_next(input)?);
    } else if is("visible_alias") {
        grammar::takes_value(input, &key, "\"--x\"")?;
        o.visible.extend(names(k).parse_next(input)?);
    } else if is("available_if") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.available_if.extend(names(k).parse_next(input)?);
    } else if is("env_fallback") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.env_fallback.extend(names(k).parse_next(input)?);
    } else if is("deprecated_env") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.deprecated_env.extend(names(k).parse_next(input)?);
    } else if is("overrides") {
        grammar::takes_value(input, &key, "\"--x\"")?;
        o.overrides.extend(names(k).parse_next(input)?);
    } else if is("value_names") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.value_names.extend(names(k).parse_next(input)?);
    } else if is("help") || is("long_help") {
        grammar::takes_value(input, &key, "\"…\"")?;
        let said = said(k).parse_next(input)?;
        let (text, expr) = if is("help") {
            (&mut o.help, &mut o.help_expr)
        } else {
            (&mut o.long_help, &mut o.long_help_expr)
        };
        match said.constant {
            None => *text = Some(said.text),
            constant => *expr = constant,
        }
    } else if is("help_heading") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.heading = Some(text_of(k).parse_next(input)?);
    } else if is("surface") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.surface = Some(text_of(k).parse_next(input)?);
    } else if is("value_terminator") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.value_terminator = Some(text_of(k).parse_next(input)?);
    } else if is("default_missing") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.default_missing = Some(text_of(k).parse_next(input)?);
    } else if is("group") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.group = Some(text_of(k).parse_next(input)?);
    } else if is("value_name") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.value_name = Some(text_of(k).parse_next(input)?);
    } else if is("default") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.defaults.push(text_of(k).parse_next(input)?);
    } else if is("env") {
        o.env = Some(match input.first() {
            Some(TokenTree::Punct(p)) if p.as_char() == '=' => text_of(k).parse_next(input)?,
            _ => o.bare.to_uppercase(),
        });
    } else if is("choices_strict") {
        grammar::takes_value(input, &key, "true")?;
        let open = alt((
            grammar::word("true").value(false),
            grammar::word("false").value(true),
        ));
        o.choices_open = value_or(k, "expected `true` or `false`", open).parse_next(input)?;
    } else if is("deprecated") || is("deprecated_warn_at") || is("deprecated_remove_at") {
        let doc = o.deprecation.get_or_insert_with(DeprecationDoc::default);
        if is("deprecated_warn_at") {
            grammar::takes_value(input, &key, "\"…\"")?;
            doc.warn_at = Some(text_of(k).parse_next(input)?);
        } else if is("deprecated_remove_at") {
            grammar::takes_value(input, &key, "\"…\"")?;
            doc.remove_at = Some(text_of(k).parse_next(input)?);
        } else if input
            .first()
            .is_some_and(|t| matches!(t, TokenTree::Punct(p) if p.as_char() == '='))
        {
            doc.message = said(k).parse_next(input)?;
        }
    } else if is("parse_with") {
        grammar::takes_value(input, &key, "…")?;
        o.parse_with = Some(expression(k).parse_next(input)?);
    } else if is("default_fn") {
        grammar::takes_value(input, &key, "…")?;
        o.default_fn = Some(grammar::path_expression(k).parse_next(input)?);
    } else if is("display_order") {
        grammar::takes_value(input, &key, "3")?;
        o.display_order =
            Some(value_or(k, "expected a number", grammar::usize_lit).parse_next(input)?);
    } else if is("note") || is("warning") {
        grammar::takes_value(input, &key, "\"…\"")?;
        let kind = if is("note") {
            Admonition::Note
        } else {
            Admonition::Warning
        };
        o.admonitions.push((kind, said(k).parse_next(input)?));
    } else if is("effect") {
        grammar::takes_value(input, &key, "\"read\"")?;
        let words = &["read", "write", "destructive"];
        o.effect = Some(
            one_of(k, words, "expected \"read\", \"write\" or \"destructive\"")
                .parse_next(input)?,
        );
    } else if is("negate") {
        o.negate = Some(match input.first() {
            Some(TokenTree::Punct(p)) if p.as_char() == '=' => {
                let name = text_of(k).parse_next(input)?;
                Some(name.strip_prefix("--").unwrap_or(&name).to_owned())
            }
            _ => None,
        });
    } else if is("short_alias") {
        if let Some(TokenTree::Group(group)) = input.first().filter(|_| grammar::is_parens(input)) {
            let close = group.span_close();
            let letters =
                parens_list("expected character literal", grammar::char_lit).parse_next(input)?;
            if letters.is_empty() {
                return grammar::fail(close, "`short_alias()` names no letter");
            }
            o.short_aliases.extend(letters);
        } else {
            grammar::takes_value(input, &key, "\'x\'")?;
            o.short_aliases.push(char_value(input)?);
        }
    } else if is("plus") {
        grammar::takes_value(input, &key, "\'+\'")?;
        o.plus = Some(char_value(input)?);
    } else if is("values") {
        grammar::takes_value(input, &key, "2")?;
        (o.values, o.values_max) =
            value_or(k, "expected a number", value_range).parse_next(input)?;
    } else if is("default_from") {
        needs_group(input, k, "expected `default_from(field, …, function)`")?;
        let mut parts =
            parens_list("expected the name of a field", grammar::expr_owned).parse_next(input)?;
        let function = parts.pop();
        let (Some(function), false) = (function, parts.is_empty()) else {
            return grammar::fail(
                entry_span(start, input),
                "expected `default_from(field, …, function)`: the fields it is made from, then a function or a closure",
            );
        };
        let names = parts
            .into_iter()
            .map(|part| match &winnow_syn::token_vec(part.clone())[..] {
                [TokenTree::Ident(name)] => Ok(name.clone()),
                _ => grammar::fail(first_span(&part, k), "expected the name of a field"),
            })
            .collect::<grammar::Parsed<Vec<_>>>()?;
        o.default_from = Some((names, function));
    } else if is("default_note") {
        grammar::takes_value(input, &key, "\"…\"")?;
        o.default_note = Some(said(k).parse_next(input)?);
    } else if is("default_if") {
        let usage = "expected `default_if(\"--flag\", \"value\")` or `default_if(\"--flag\", \"its value\", \"value\")`";
        let Some(TokenTree::Group(group)) = input.first().filter(|_| grammar::is_parens(input))
        else {
            let end = skip_value
                .take()
                .parse_next(input)?
                .last()
                .map_or(k, TokenTree::span);
            return Err(SpanError::ranged(k, end, usage).cut());
        };
        let end = group.span();
        match &texts(input)?[..] {
            [selector, value] => o.default_ifs.push((selector.clone(), None, value.clone())),
            [selector, equals, value] => {
                o.default_ifs
                    .push((selector.clone(), Some(equals.clone()), value.clone()))
            }
            _ => return Err(SpanError::ranged(k, end, usage).cut()),
        }
    } else if is("double_dash") {
        grammar::takes_value(input, &key, "\"required\"")?;
        let mode = one_of(
            k,
            &["required", "automatic", "optional", "preserve"],
            "expected \"required\", \"automatic\", \"optional\" or \"preserve\"",
        )
        .parse_next(input)?;
        o.double_dash = Some(match mode.as_str() {
            "required" => DoubleDash::Required,
            "automatic" => DoubleDash::Automatic,
            "optional" => DoubleDash::Optional,
            _ => DoubleDash::Preserve,
        });
    } else if is("conflicts") || is("requires") {
        grammar::takes_value(input, &key, "\"--x\"")?;
        let related = if grammar::is_parens(input) {
            let parts = parens_list(TEXT_EXPECTED, related_part).parse_next(input)?;
            let message = parts.iter().rev().find_map(|part| match part {
                Related::Message(message) => Some(message.clone()),
                Related::Name(_) => None,
            });
            parts
                .into_iter()
                .filter_map(|part| match part {
                    Related::Name(name) => Some((name, message.clone())),
                    Related::Message(_) => None,
                })
                .collect()
        } else {
            vec![(text_of(k).parse_next(input)?, None)]
        };
        if is("conflicts") {
            o.conflicts.extend(related)
        } else {
            o.requires.extend(related)
        }
    } else if is("override_self") {
        grammar::takes_value(input, &key, "\"last\"")?;
        let mode = one_of(
            k,
            &["last", "first", "error"],
            "expected \"last\", \"first\" or \"error\"",
        )
        .parse_next(input)?;
        o.override_self = Some(match mode.as_str() {
            "last" => OverrideSelf::Last,
            "first" => OverrideSelf::First,
            _ => OverrideSelf::Error,
        });
    } else if is("required_unless") || is("required_unless_all") {
        grammar::takes_value(input, &key, "\"…\"")?;
        let others = names(k).parse_next(input)?;
        if others.is_empty() {
            let end = entry_end(start, input, k);
            return Err(SpanError::ranged(k, end, "name the fields it depends on").cut());
        }
        if is("required_unless") {
            o.required_unless.extend(others)
        } else {
            o.required_unless_all.extend(others)
        }
    } else if is("required_if") || is("required_if_all") {
        needs_group(input, k, "expected a parenthesised value")?;
        let condition = match &texts(input)?[..] {
            [selector] => (selector.clone(), None),
            [selector, equals] => (selector.clone(), Some(equals.clone())),
            _ => {
                let name = if is("required_if_all") {
                    "required_if_all"
                } else {
                    "required_if"
                };
                return grammar::fail(
                    entry_span(start, input),
                    format!("expected `{name}(\"--flag\")` or `{name}(\"--flag\", \"its value\")`"),
                );
            }
        };
        if is("required_if_all") {
            o.required_if_all.push(condition)
        } else {
            o.required_ifs.push(condition)
        }
    } else if is("requires_if") {
        needs_group(input, k, "expected a parenthesised value")?;
        match &texts(input)?[..] {
            [equals, selector] => o.requires_ifs.push((equals.clone(), selector.clone())),
            _ => {
                return grammar::fail(
                    entry_span(start, input),
                    "expected `requires_if(\"this field's value\", \"--flag\")`",
                );
            }
        }
    } else if is("choices") {
        needs_group(input, k, "expected `choices(...)`")?;
        let (names, helps): (Vec<_>, Vec<_>) = parens_list(TEXT_EXPECTED, choice)
            .parse_next(input)?
            .into_iter()
            .unzip();
        o.choices = Some(names);
        if helps.iter().any(|h| !h.is_empty()) {
            o.choice_help = helps;
        }
    } else if is("delimiter") {
        let at = input.get(1).map_or(k, TokenTree::span);
        grammar::takes_value(input, &key, "\';\'")?;
        let c = char_value(input)?;
        if !c.is_ascii() {
            return grammar::fail(at, "a delimiter is one ASCII character");
        }
        o.delimiter = Some(c as u8);
    } else if is("verbatim_doc_comment") {
        // A flag, read from the raw options by `common::flag`.
    } else if is("spec") {
        // Read by `spec_name`; read here too, so a bad value errors here.
        grammar::takes_value(input, &key, "\"…\"")?;
        text_of(k).void().parse_next(input)?;
    } else {
        let flag = match () {
            _ if is("positional") => &mut o.positional,
            _ if is("count") => &mut o.count,
            _ if is("subcommand") => &mut o.subcommand,
            _ if is("global") => &mut o.global,
            _ if is("hide") => &mut o.hide,
            _ if is("hide_choices") => &mut o.hide_choices,
            _ if is("from_str") => &mut o.from_str,
            _ if is("hide_default_value") => &mut o.hide_default_value,
            _ if is("hide_env") => &mut o.hide_env,
            _ if is("keywords") => &mut o.keywords,
            _ if is("stop_flags") => &mut o.stop_flags,
            _ if is("two_dashes") => &mut o.two_dashes,
            _ if is("prefix") => &mut o.prefix,
            _ if is("require_equals") => &mut o.require_equals,
            _ if is("keep_equals") => &mut o.keep_equals,
            _ if is("detached_only") => &mut o.detached_only,
            _ if is("allow_hyphen_values") => &mut o.hyphen_values,
            _ if is("allow_negative_numbers") => &mut o.negative_numbers,
            _ if is("numeric") => &mut o.numeric_numbers,
            _ if is("arg_group") => &mut o.arg_group,
            _ if is("no_flag") => &mut o.no_flag,
            _ if is("bool_value") => &mut o.bool_value,
            _ if is("exclusive") => &mut o.exclusive,
            _ if is("required") => &mut o.required,
            _ => {
                skip_value(input)?;
                return grammar::fail(entry_span(start, input), UNKNOWN_OPTION);
            }
        };
        *flag = true;
    }
    Ok(())
}

/// What a field is for, read once: `skip`, `flatten`, `sequence`, `unknown`
/// and `unknown_env` come alone.
#[derive(Clone, Copy, PartialEq, Eq)]
enum FieldRole {
    Option,
    Skip,
    Flatten,
    Sequence { unknown: bool },
    Unknown,
    UnknownEnv,
}

/// A field's role, and whether its doc comment is kept `verbatim_doc_comment`.
fn role(f: &SynField) -> Result<(FieldRole, bool)> {
    let given: Vec<_> = common::ours_attrs(&f.attrs)
        .flat_map(|attr| grammar::options(attr, grammar::raw).unwrap_or_default())
        .collect();
    let has = |name| given.iter().any(|raw| raw.key.is(name));
    let verbatim = has("verbatim_doc_comment");
    let Some(role) = ["skip", "flatten", "sequence", "unknown", "unknown_env"]
        .into_iter()
        .find(|role| has(role))
    else {
        return Ok((FieldRole::Option, verbatim));
    };
    for raw in grammar::raw_options(&f.attrs)? {
        let alone = raw.key.is(role) || (role == "sequence" && raw.key.is("unknown"));
        let named = matches!(role, "flatten" | "sequence") && raw.key.is("spec");
        if !alone && !named {
            return Err(err(
                raw.span(),
                format!("a `{role}` field takes no other `arg` options"),
            ));
        }
    }
    let role = match role {
        "skip" => FieldRole::Skip,
        "flatten" => FieldRole::Flatten,
        "sequence" => FieldRole::Sequence {
            unknown: has("unknown"),
        },
        "unknown_env" => FieldRole::UnknownEnv,
        _ => FieldRole::Unknown,
    };
    Ok((role, verbatim))
}

fn field(f: &SynField, verbatim: bool) -> Result<Field> {
    let ident = f.ident.clone().expect("named field");
    let bare = ident.to_string().trim_start_matches("r#").to_owned();

    let (doc_help, doc_long_help) = docs(&f.attrs, verbatim)?;

    let mut o = FieldOpts {
        bare: bare.clone(),
        values: 1,
        ..FieldOpts::default()
    };
    for attr in common::ours_attrs(&f.attrs) {
        let _ = grammar::options(attr, |input: &mut Tokens<'_>| field_option(input, &mut o))?;
    }
    let FieldOpts {
        short,
        mut long,
        positional,
        count,
        subcommand,
        global,
        alias,
        delimiter,
        choices,
        choice_help,
        hide_choices,
        choices_open,
        help_expr,
        long_help_expr,
        deprecation,
        mut env_fallback,
        deprecated_env,
        mut env,
        defaults,
        double_dash,
        default_missing,
        negative_numbers,
        numeric_numbers,
        hyphen_values,
        require_equals,
        keep_equals,
        detached_only,
        two_dashes,
        prefix,
        mut values,
        values_max,
        value_terminator,
        default_fn,
        default_note,
        default_ifs,
        default_from,
        stop_flags,
        plus,
        keywords,
        short_aliases,
        visible,
        negate,
        help,
        long_help,
        heading,
        hide,
        surface,
        available_if,
        effect,
        admonitions,
        hide_default_value,
        hide_env,
        display_order,
        from_str,
        parse_with,
        bool_value,
        value_names,
        conflicts,
        overrides,
        requires,
        override_self,
        required,
        required_unless,
        group,
        required_unless_all,
        required_ifs,
        required_if_all,
        requires_ifs,
        exclusive,
        value_name,
        hint,
        complete,
        arg_group,
        no_flag,
        ..
    } = o;

    let at = field_span(f);
    let error = |msg: String| -> Result<Field> { Err(err(at, msg)) };
    let kind = if count {
        Kind::Count(f.ty.clone())
    } else {
        kind(&f.ty)
    };
    let wrapped = |ty: &Type, outer: &str| {
        last_segment(ty)
            .filter(|last| last.ident == outer)
            .and_then(|segment| inner(&segment))
            .filter(|value| outer != "Vec" || !is_bytes(value))
    };
    let (kind, shape) = match kind {
        Kind::Optional(ty) => match (wrapped(&ty, "Option"), wrapped(&ty, "Vec")) {
            (Some(value), _) => (Kind::Optional(value), Shape::MaybeValue),
            (None, Some(value)) => (Kind::Many(value), Shape::OptionalVec),
            (None, None) => (Kind::Optional(ty), Shape::Plain),
        },
        Kind::Many(ty) => match (wrapped(&ty, "Vec"), wrapped(&ty, "Option"), signed(&ty)) {
            (Some(value), _, _) => (Kind::Many(value), Shape::Grouped),
            (None, Some(value), _) => (Kind::Many(value), Shape::Each),
            (None, None, Some(value)) => (Kind::Many(value), Shape::Signed),
            (None, None, None) => (Kind::Many(ty), Shape::Plain),
        },
        kind => (kind, Shape::Plain),
    };
    if shape == Shape::Signed
        && (plus.is_none()
            || plus != short
            || positional
            || subcommand
            || values != 1
            || values_max.is_some()
            || keywords)
    {
        return error(
            "a `Vec<(bool, T)>` is a flag with `plus` equal to `short`, one value each time: \
                      not a positional, and not with `values` or `keywords`"
                .into(),
        );
    }
    if delimiter.is_some() && (count || !matches!(kind, Kind::Many(_)) || shape == Shape::Each) {
        return error("`delimiter` needs a `Vec<T>`, `Option<Vec<T>>`, `Vec<Vec<T>>` or `Vec<(bool, T)>` field to put the pieces in".into());
    }
    if matches!(shape, Shape::Grouped | Shape::Each) && (positional || subcommand) {
        return error("`Vec<Vec<T>>` and `Vec<Option<T>>` hold each occurrence of a flag: not a positional or a subcommand".into());
    }
    if shape == Shape::Each
        && (default_missing.is_some() || values != 1 || values_max.is_some() || plus.is_some())
    {
        return error(
            "`Vec<Option<T>>` takes one value or none each time: not with `default_missing`, \
                      `values` or `plus`"
                .into(),
        );
    }
    if shape == Shape::MaybeValue
        && (positional || subcommand || plus.is_some() || default_missing.is_some())
    {
        return error(
            "`Option<Option<T>>` is a flag whose value may be left out: \
                      not a positional or a subcommand, and not with `plus` or `default_missing`"
                .into(),
        );
    }
    if default_missing.is_some()
        && (positional || subcommand || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`default_missing` is for flags that take a value".into());
    }
    if (hyphen_values || require_equals)
        && (positional || subcommand || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error(
            "`allow_hyphen_values` and `require_equals` are for flags that take a value".into(),
        );
    }
    if detached_only
        && (require_equals
            || (short.is_none() && plus.is_none())
            || positional
            || subcommand
            || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`detached_only` is for a `-x` or `+x` flag that takes a value, not with `require_equals`".into());
    }
    if negative_numbers && (subcommand || matches!(kind, Kind::Switch | Kind::Count(_))) {
        return error("`allow_negative_numbers` is for fields that take a value".into());
    }
    if numeric_numbers && (subcommand || matches!(kind, Kind::Switch | Kind::Count(_))) {
        return error("`numeric` is for fields that take a value".into());
    }
    if numeric_numbers && negative_numbers {
        return error(
            "`numeric` takes negative numbers too: not with `allow_negative_numbers`".into(),
        );
    }
    if numeric_numbers && double_dash == Some(DoubleDash::Required) {
        return error(
            "`numeric` is for words before `--`: not on a `double_dash = \"required\"` positional"
                .into(),
        );
    }
    let tristate = plus.is_some()
        && plus == short
        && shape == Shape::Plain
        && matches!(&kind, Kind::Optional(ty) | Kind::Many(ty) if is_bool(ty));
    if plus.is_some()
        && (positional || subcommand || !tristate && matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`plus` is for a flag taking a value, or an `Option<bool>` or `Vec<bool>` with the same `short` letter".into());
    }
    if tristate
        && (delimiter.is_some() || values != 1 || values_max.is_some() || parse_with.is_some())
    {
        return error(
            "a `+x` tri-state takes no value: not with `delimiter`, `values` or `parse_with`"
                .into(),
        );
    }
    if parse_with.is_some()
        && (subcommand || from_str || keywords || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`parse_with` is for a field that takes a value: not a switch, a count or a subcommand, \
                      and not with `from_str` or `keywords`"
            .into());
    }
    if keywords
        && (positional
            || subcommand
            || !matches!(kind, Kind::Required(_))
            || env.is_some()
            || !defaults.is_empty()
            || default_missing.is_some()
            || choices.is_some()
            || delimiter.is_some())
    {
        return error(
            "`keywords` is for a flag whose type derives `Args`, without `env`, `default`, \
                      `default_missing`, `choices` or `delimiter`"
                .into(),
        );
    }
    if stop_flags && !positional {
        return error("`stop_flags` is for positional fields".into());
    }
    if double_dash.is_some() && !positional {
        return error("`double_dash` is for positional fields".into());
    }
    if !value_names.is_empty() {
        if value_names.len() < 2 || value_name.is_some() {
            return error(
                "`value_names` names two values or more, in place of `value_name`".into(),
            );
        }
        if values_max.is_some() || values != 1 && values != value_names.len() {
            return error("`value_names` names each of the `values = N` a flag takes".into());
        }
        values = value_names.len();
    }
    if (values > 1 || values_max.is_some())
        && (positional
            || subcommand
            || !matches!(kind, Kind::Many(_))
            || delimiter.is_some()
            || default_missing.is_some())
    {
        return error(
            "`values` is for a `Vec<T>` flag, without `delimiter` or `default_missing`".into(),
        );
    }
    if values_max.is_some() && require_equals {
        return error("a range of `values` takes detached words: not with `require_equals`".into());
    }
    if value_terminator.is_some() && values_max.is_none() {
        return error("`value_terminator` ends a range of `values` (`values = 1..`)".into());
    }
    let valueless = matches!(kind, Kind::Switch | Kind::Count(_)) && negate.is_none();
    if default_fn.is_some() && (!defaults.is_empty() || subcommand || keywords || valueless) {
        return error(
            "`default_fn` is for a field that takes a value, or `negate`, without `default`".into(),
        );
    }
    if default_from.is_some()
        && (!defaults.is_empty() || default_fn.is_some() || subcommand || keywords || tristate)
    {
        return error("`default_from` is for a field that takes a value, a switch or a count, without `default` or `default_fn`".into());
    }
    if display_order.is_some() && positional {
        return error(
            "`display_order` is for a flag: positionals are listed in the order they are taken"
                .into(),
        );
    }
    if default_note.is_some() && default_fn.is_none() && default_from.is_none() {
        return error("`default_note` describes a `default_fn` or a `default_from`".into());
    }
    if !default_ifs.is_empty() && (subcommand || keywords || matches!(kind, Kind::Count(_))) {
        return error("`default_if` is for a switch or a field that takes a value".into());
    }
    if let (Kind::Switch, Some((.., value))) =
        (&kind, default_ifs.iter().find(|d| !is_bool_word(&d.2)))
    {
        return error(format!(
            "a switch's `default_if` value is `true` or `false`, not `{value}`"
        ));
    }
    if two_dashes
        && (long.is_none() && alias.is_empty() && visible.is_empty() || positional || subcommand)
    {
        return error("`two_dashes` is for flags with a long name".into());
    }
    if prefix
        && (short.is_none_or(|c| !c.is_ascii())
            || positional
            || subcommand
            || matches!(kind, Kind::Switch | Kind::Count(_)))
    {
        return error("`prefix` is for a value-taking flag with an ASCII `short` letter".into());
    }
    let flag_value_name =
        (!positional && !subcommand && !matches!(kind, Kind::Switch | Kind::Count(_)))
            .then(|| value_name.clone().unwrap_or_else(|| bare.to_uppercase()));
    // `#[arg(arg_group)]`: the field holds an enum whose variants are the
    // group's member flags; the field itself names no flag.
    let arg_group_ty = if arg_group {
        if positional
            || subcommand
            || count
            || global
            || negate.is_some()
            || short.is_some()
            || long.is_some()
            || !alias.is_empty()
            || !visible.is_empty()
            || exclusive
            || override_self.is_some()
            || !overrides.is_empty()
            || group.is_some()
            || env.is_some()
            || !env_fallback.is_empty()
            || !deprecated_env.is_empty()
            || !defaults.is_empty()
            || default_missing.is_some()
            || default_fn.is_some()
            || default_from.is_some()
            || !default_ifs.is_empty()
            || choices.is_some()
            || delimiter.is_some()
            || keywords
            || parse_with.is_some()
            || from_str
            || value_name.is_some()
            || !value_names.is_empty()
            || plus.is_some()
            || two_dashes
            || prefix
            || stop_flags
            || bool_value
            || help.is_some()
            || long_help.is_some()
            || heading.is_some()
            || hide
            || !admonitions.is_empty()
            || deprecation.is_some()
            || surface.is_some()
            || !available_if.is_empty()
            || effect.is_some()
            || hint.is_some()
            || complete.is_some()
            || !required_unless.is_empty()
            || !required_unless_all.is_empty()
            || !required_ifs.is_empty()
            || !required_if_all.is_empty()
            || !requires_ifs.is_empty()
        {
            return error(
                "`arg_group` is alone on its field: the enum's variants are the flags, \
                 and what they say goes on them"
                    .into(),
            );
        }
        match (&kind, shape) {
            (Kind::Optional(ty) | Kind::Required(ty) | Kind::Many(ty), Shape::Plain)
            | (Kind::Many(ty), Shape::OptionalVec) => Some(ty.clone()),
            _ => {
                return error(
                    "an `arg_group` field holds the enum, `Option<enum>` or `Vec<enum>`".into(),
                );
            }
        }
    } else {
        None
    };
    if no_flag
        && (positional
            || subcommand
            || arg_group
            || global
            || short.is_some()
            || long.is_some()
            || !alias.is_empty()
            || !visible.is_empty()
            || !short_aliases.is_empty()
            || negate.is_some()
            || plus.is_some()
            || default_missing.is_some()
            || negative_numbers
            || numeric_numbers
            || hyphen_values
            || require_equals
            || keep_equals
            || detached_only
            || two_dashes
            || prefix
            || values != 1
            || values_max.is_some()
            || value_terminator.is_some()
            || stop_flags
            || keywords
            || count
            || hide_env)
    {
        return error(
            "a `no_flag` field is read from `env` only: not a positional or a subcommand, \
             no name, no `count`, no `global`, `negate`, `plus` or `hide_env`, and nothing \
             about how a word is read"
                .into(),
        );
    }
    let role = if arg_group {
        Role::Flag {
            short: None,
            long: None,
            aliases: Vec::new(),
            global: false,
        }
    } else if subcommand {
        if positional
            || count
            || global
            || short.is_some()
            || long.is_some()
            || !alias.is_empty()
            || !visible.is_empty()
        {
            return error("a subcommand field takes no other `arg` options".into());
        }
        if !matches!(kind, Kind::Optional(_) | Kind::Required(_)) {
            return error("a subcommand field is `E` or `Option<E>`".into());
        }
        Role::Subcommand
    } else if positional {
        if short.is_some() || long.is_some() || global || !alias.is_empty() || !visible.is_empty() {
            return error(
                "a positional field has no `short`, `long`, `alias`, `visible_alias` or `global`"
                    .into(),
            );
        }
        if matches!(kind, Kind::Switch | Kind::Count(_)) {
            return error("a positional field cannot be `bool` or `count`".into());
        }
        Role::Positional {
            double_dash: double_dash.unwrap_or(DoubleDash::Optional),
            name: value_name.clone().unwrap_or_else(|| bare.to_uppercase()),
        }
    } else {
        if short.is_none() && long.is_none() && plus.is_none() && !no_flag {
            long = Some(bare.replace('_', "-"));
        }
        let mut seen_longs = Vec::new();
        for l in long.iter().chain(&alias).chain(&visible) {
            if l.is_empty() || l.starts_with('-') || l.contains('=') {
                return error(format!("`{l}` is not a usable long name"));
            }
            if seen_longs.contains(&l.as_str()) {
                return error(format!("`{l}` is already a name of this field"));
            }
            seen_longs.push(l);
        }
        if let Some(c) = short
            && (c == '-' || c == '=')
        {
            return error(format!("`{c}` is not a usable short name"));
        }
        Role::Flag {
            short,
            long,
            aliases: alias,
            global,
        }
    };

    if choices.is_some()
        && (matches!(kind, Kind::Switch | Kind::Count(_)) || matches!(role, Role::Subcommand))
    {
        return error("`choices` needs a field that takes a value".into());
    }
    if (env.is_some() || !defaults.is_empty()) && matches!(role, Role::Subcommand) {
        return error("a subcommand field takes no `env` or `default`".into());
    }
    let negate = match negate {
        None => None,
        Some(_) if !matches!(kind, Kind::Switch) || !matches!(role, Role::Flag { .. }) => {
            return error("`negate` is for `bool` flags".into());
        }
        Some(Some(name)) => Some(name),
        Some(None) => match &role {
            Role::Flag { long: Some(l), .. } => Some(format!("no-{l}")),
            _ => return error("`negate` without a name needs a `long` to prefix".into()),
        },
    };
    if let Some(no) = &negate
        && (no.is_empty() || no.starts_with('-') || no.contains('='))
    {
        return error(format!("`{no}` is not a usable long name"));
    }
    if defaults.len() > 1 && !matches!(kind, Kind::Many(_)) {
        return error("`default` is given once, except on a `Vec`".into());
    }
    match (defaults.first(), &negate) {
        (Some(d), Some(_)) if d != "true" && d != "false" => {
            return error("a negatable flag's `default` is \"true\" or \"false\"".into());
        }
        (Some(_), None) if matches!(kind, Kind::Switch | Kind::Count(_)) => {
            return error("`default` needs a field that takes a value, or `negate`".into());
        }
        _ => {}
    }
    if (hint.is_some() || complete.is_some())
        && (matches!(kind, Kind::Switch | Kind::Count(_))
            || !matches!(role, Role::Flag { .. } | Role::Positional { .. }))
    {
        return error("`hint` and `complete` are for a field that takes a value".into());
    }
    if hint.is_some() && complete.is_some() {
        return error("`complete` answers alone: `hint` beside it would never be asked".into());
    }
    if bool_value
        && (!matches!(kind, Kind::Switch)
            || tristate
            || !matches!(&role, Role::Flag { long: Some(_), .. }))
    {
        return error("`bool_value` is for a `bool` flag with a long name".into());
    }
    let (flag_value_name, require_equals, choices) = if bool_value {
        let name = value_name.clone().unwrap_or_else(|| "BOOL".to_owned());
        (
            Some(name),
            true,
            Some(vec!["true".to_owned(), "false".to_owned()]),
        )
    } else {
        (flag_value_name, require_equals, choices)
    };
    if override_self.is_some()
        && (!matches!(role, Role::Flag { .. })
            || keywords
            || tristate
            || !matches!(kind, Kind::Switch | Kind::Optional(_) | Kind::Required(_)))
    {
        return error("`override_self` is for a flag that holds one value, or a switch".into());
    }
    if short.is_none() && !short_aliases.is_empty() {
        return error("`short_alias` is another letter beside a `short`, which this lacks".into());
    }
    let spec = spec_name(&f.attrs)?;
    if spec.is_some() && matches!(kind, Kind::Switch | Kind::Count(_)) {
        return error("`spec` names the type of a field's value, and this field has none".into());
    }
    if help_expr.is_some() && (long_help.is_some() || long_help_expr.is_some()) {
        return error(
            "`help = …` with a constant is the long help too: `long_help` beside it is unused"
                .into(),
        );
    }
    if choices_open && bool_value {
        return error(
            "`choices_strict = false` is not for `bool_value`, whose values are `true` and `false`"
                .into(),
        );
    }
    if choices_open && choices.is_none() {
        return error("`choices_strict = false` is for a value with `choices`".into());
    }
    if hide_choices && choices.is_none() && matches!(kind, Kind::Switch | Kind::Count(_)) {
        return error("`hide_choices` is for a value with choices".into());
    }
    if env.is_none() && !env_fallback.is_empty() {
        env = Some(env_fallback.remove(0));
    }
    if env.is_none() && !deprecated_env.is_empty() {
        return error(
            "`deprecated_env` names the old names of `env`, which this field has none of".into(),
        );
    }
    if no_flag && env.is_none() {
        return error("a `no_flag` field is read from `env`: name the variable".into());
    }
    if deprecation.is_some() && matches!(role, Role::Subcommand) {
        return error("`deprecated` is for a flag, a positional or a subcommand variant".into());
    }
    Ok(Field {
        ident,
        no_flag,
        kind,
        role,
        delimiter,
        choices,
        choice_help,
        hide_choices,
        choices_open,
        help_expr,
        long_help_expr,
        deprecation,
        env_fallback,
        deprecated_env,
        env,
        defaults,
        conflicts,
        overrides,
        override_self,
        requires,
        required,
        required_unless,
        required_unless_all,
        required_ifs,
        required_if_all,
        requires_ifs,
        exclusive,
        group,
        arg_group: arg_group_ty,
        default_missing,
        long_help: long_help.or_else(|| help.clone()).unwrap_or(doc_long_help),
        help: help.unwrap_or(doc_help),
        heading,
        surface,
        available_if,
        effect,
        spec,
        hide,
        value_name: if tristate { None } else { flag_value_name },
        hint,
        complete,
        admonitions,
        hide_default_value,
        hide_env,
        display_order,
        from_str,
        parse_with,
        negative_numbers,
        numeric_numbers,
        hyphen_values,
        require_equals,
        keep_equals,
        detached_only,
        negate,
        two_dashes,
        values,
        values_max,
        value_terminator,
        default_fn,
        default_from,
        default_note,
        default_ifs,
        stop_flags,
        plus,
        tristate,
        shape,
        bool_value,
        keywords,
        short_aliases,
        visible_aliases: visible,
        value_names,
        prefix,
    })
}

// ---- relationships between fields -----------------------------------------

#[derive(Clone)]
enum Cross {
    Long(String),
    Short(char),
}

/// Marks a selector written `global("--flag")`: it names an ancestor's global
/// flag, resolved at runtime, not a field of this struct.
const GLOBAL_MARK: char = '\u{0}';

/// The selector as written, for an error message.
fn cross_spelling(cross: &Cross) -> String {
    match cross {
        Cross::Long(long) => format!("--{long}"),
        Cross::Short(short) => format!("-{short}"),
    }
}

fn cross(selector: &str) -> Option<Cross> {
    if let Some(long) = selector.strip_prefix("--") {
        (!long.is_empty()).then(|| Cross::Long(long.to_owned()))
    } else {
        let mut short = selector.strip_prefix('-')?.chars();
        match (short.next(), short.next()) {
            (Some(c), None) => Some(Cross::Short(c)),
            _ => None,
        }
    }
}

fn cross_tokens(selector: &Cross) -> (TokenStream2, TokenStream2) {
    match selector {
        Cross::Long(long) => {
            let long = lit_str(long);
            (quote!(::core::option::Option::Some(#long)), quote!(None))
        }
        Cross::Short(short) => {
            let short = lit_char(*short);
            (quote!(None), quote!(::core::option::Option::Some(#short)))
        }
    }
}

fn cross_query(flattens: &[(Ident, Type)]) -> TokenStream2 {
    let children = flattens.iter().map(|(ident, ty)| {
        let slot = format_ident!("__flat_{}", ident);
        quote! {
            let __child = <#ty as __wa::Flatten>::supplied(&#slot, __long, __short);
            if __cross.name.is_empty() {
                __cross.name = __child.name;
            }
            __cross.given |= __child.given;
            __cross.satisfied |= __child.satisfied;
        }
    });
    quote! {
        let mut __cross: __wa::Supplied = ::core::default::Default::default();
        #(#children)*
    }
}

/// The `Flatten::supplied` method of a derived struct, or with `global_only`
/// its `Flatten::global_supplied`: find a flag by its spelling and report what
/// its slot holds, then ask each flatten in turn.
fn flatten_supplied(
    fields: &[Field],
    flattens: &[(Ident, Type)],
    slots_name: &Ident,
    rules: &Rules,
    global_only: bool,
) -> TokenStream2 {
    let names = fields.iter().map(|f| slot(&f.ident));
    let flat_names = flattens
        .iter()
        .map(|(ident, _)| format_ident!("__flat_{}", ident));
    let displaced_names: Vec<_> = fields
        .iter()
        .filter(|f| rules.is_displaced(fields, f))
        .map(|f| state_flag(&f.ident))
        .collect();
    let checks = fields
        .iter()
        .filter(|f| matches!(f.role, Role::Flag { .. }))
        .filter(|f| !global_only || f.is_global())
        .filter_map(|f| {
            let longs: Vec<_> = f.every_long().into_iter().map(lit_str).collect();
            let shorts: Vec<_> = f.shorts().into_iter().map(lit_char).collect();
            let by_long = (!longs.is_empty())
                .then(|| quote!(__long.is_some_and(|l: &str| matches!(l, #(#longs)|*))));
            let by_short = (!shorts.is_empty())
                .then(|| quote!(__short.is_some_and(|c: char| matches!(c, #(#shorts)|*))));
            let matches = match (by_long, by_short) {
                (Some(a), Some(b)) => quote!(#a || #b),
                (Some(a), None) => a,
                (None, Some(b)) => b,
                (None, None) => return None,
            };
            let has = f.has_ref();
            let envs: Vec<_> = f
                .env
                .iter()
                .chain(&f.env_fallback)
                .chain(&f.deprecated_env)
                .map(|name| lit_str(name))
                .collect();
            let from_env = (!envs.is_empty()).then(|| {
                let switch = matches!(f.kind, Kind::Switch);
                let steps = envs.iter().map(|name| {
                    let closure = if switch {
                        quote!(|__value| __wa::env::truthy(&__value))
                    } else {
                        quote!(|_| true)
                    };
                    quote!(.or_else(|| __wa::env::var(#name).map(#closure)))
                });
                let env = quote!(::core::option::Option::<bool>::None #(#steps)* .unwrap_or(false));
                if rules.is_displaced(fields, f) {
                    let state = state_flag(&f.ident);
                    quote!((#env && !#state.displaced()))
                } else {
                    env
                }
            });
            let given = match from_env {
                Some(env) => quote!((#has) || #env),
                None => quote!(#has),
            };
            let default =
                !f.defaults.is_empty() || f.default_fn.is_some() || f.default_from.is_some();
            let name = lit_str(&f.display());
            Some(quote! {
                if #matches {
                    let __given = #given;
                    return __wa::Supplied {
                        given: __given,
                        satisfied: __given || #default,
                        name: #name,
                    };
                }
            })
        });
    let method = if global_only {
        quote!(global_supplied)
    } else {
        quote!(supplied)
    };
    let nested = flattens.iter().map(|(ident, ty)| {
        let slot = format_ident!("__flat_{}", ident);
        quote! {
            let child = <#ty as __wa::Flatten>::#method(&#slot, __long, __short);
            if child.given || child.satisfied {
                return child;
            }
        }
    });
    quote! {
        fn #method(
            __slots: &Self::Slots,
            __long: Option<&str>,
            __short: Option<char>,
        ) -> ::winnow_args::__private::Supplied {
            use ::winnow_args::__private as __wa;
            let #slots_name {
                #(#names,)*
                #(#flat_names,)*
                #(#displaced_names,)*
                ..
            } = __slots;
            #(#checks)*
            #(#nested)*
            __wa::Supplied::default()
        }
    }
}

#[derive(Clone)]
enum Need {
    Field(usize),
    Group(usize),
    Flattened(Cross),
    /// A flag of an ancestor, declared `global` there: resolved at runtime
    /// through the `Globals` the parent hands down.
    Global(Cross),
}

type Condition = (usize, Option<String>);

struct Rules {
    conflicts: Vec<(usize, usize, Option<String>)>,
    beats: Vec<Vec<usize>>,
    requires: Vec<(usize, Need, Option<String>)>,
    cross_conflicts: Vec<(usize, Cross, Option<String>)>,
    /// `(field, an ancestor's global flag, message)`: `field` conflicts with
    /// that flag, asked of the globals at runtime.
    global_conflicts: Vec<(usize, Cross, Option<String>)>,
    required_unless: Vec<(usize, Vec<usize>)>,
    required_unless_all: Vec<(usize, Vec<usize>)>,
    required_ifs: Vec<(usize, usize, Option<String>)>,
    required_if_all: Vec<(usize, Vec<Condition>)>,
    requires_ifs: Vec<(usize, String, usize)>,
    exclusives: Vec<usize>,
    members: Vec<Vec<usize>>,
    default_ifs: Vec<(usize, usize, Option<String>, String)>,
}

impl Rules {
    fn new(fields: &[Field], groups: &[Group], flattens: &[(Ident, Type)]) -> Result<Self> {
        let resolve = |from: &Field, selector: &str| -> Result<usize> {
            fields
                .iter()
                .position(
                    |f| match (selector.strip_prefix("--"), selector.strip_prefix('-')) {
                        (Some(long), _) => f.every_long().contains(&long),
                        (None, Some(short)) => {
                            let mut chars = short.chars();
                            chars
                                .next()
                                .is_some_and(|c| chars.next().is_none() && f.shorts().contains(&c))
                        }
                        (None, None) => {
                            matches!(&f.role, Role::Positional { name, .. } if name == selector)
                                || f.ident == selector
                        }
                    },
                )
                .ok_or_else(|| {
                    let negated = selector
                        .strip_prefix("--")
                        .and_then(|long| fields.iter().find(|f| f.negate.as_deref() == Some(long)));
                    let message = match negated {
                        Some(f) => format!(
                            "`{selector}` is the negation of `{}`: name that flag instead",
                            f.display()
                        ),
                        None => format!("`{selector}` names no flag or positional of this struct"),
                    };
                    err(from.ident.span(), message)
                })
        };
        let flattened = |selector: &str| -> Option<Cross> {
            if flattens.is_empty() {
                return None;
            }
            if selector
                .strip_prefix("--")
                .is_some_and(|long| fields.iter().any(|f| f.negate.as_deref() == Some(long)))
            {
                return None;
            }
            cross(selector)
        };
        let mut rules = Rules {
            conflicts: Vec::new(),
            beats: vec![Vec::new(); fields.len()],
            requires: Vec::new(),
            cross_conflicts: Vec::new(),
            global_conflicts: Vec::new(),
            required_unless: Vec::new(),
            required_unless_all: Vec::new(),
            required_ifs: Vec::new(),
            required_if_all: Vec::new(),
            requires_ifs: Vec::new(),
            exclusives: Vec::new(),
            members: vec![Vec::new(); groups.len()],
            default_ifs: Vec::new(),
        };
        for (i, f) in fields.iter().enumerate() {
            for (selector, message) in &f.conflicts {
                if let Some(spelling) = selector.strip_prefix(GLOBAL_MARK) {
                    let Some(c) = cross(spelling) else {
                        return Err(err(
                            f.ident.span(),
                            format!(
                                "`global({spelling})` names a `--long` or `-s` spelling \
                                 of an ancestor's global flag"
                            ),
                        ));
                    };
                    rules.global_conflicts.push((i, c, message.clone()));
                    continue;
                }
                match resolve(f, selector) {
                    Ok(j) => {
                        let same =
                            |&(a, b, _): &(usize, usize, _)| (a, b) == (i, j) || (a, b) == (j, i);
                        match rules.conflicts.iter_mut().find(|pair| same(pair)) {
                            Some(pair) if message.is_some() && pair.2.is_none() => {
                                *pair = (i, j, message.clone());
                            }
                            Some(_) => {}
                            None if message.is_some() => {
                                rules.conflicts.push((i, j, message.clone()))
                            }
                            None => rules.conflicts.push((i.min(j), i.max(j), None)),
                        }
                    }
                    Err(error) => match flattened(selector) {
                        Some(cross) => rules.cross_conflicts.push((i, cross, message.clone())),
                        None => return Err(error),
                    },
                }
            }
            for selector in &f.overrides {
                let j = resolve(f, selector)?;
                if !rules.beats[i].contains(&j) {
                    rules.beats[i].push(j);
                }
                if !rules.beats[j].contains(&i) {
                    rules.beats[j].push(i);
                }
            }
            for (selector, message) in &f.requires {
                if let Some(spelling) = selector.strip_prefix(GLOBAL_MARK) {
                    let Some(c) = cross(spelling) else {
                        return Err(err(
                            f.ident.span(),
                            format!(
                                "`global({spelling})` names a `--long` or `-s` spelling \
                                 of an ancestor's global flag"
                            ),
                        ));
                    };
                    rules.requires.push((i, Need::Global(c), message.clone()));
                    continue;
                }
                let need = match resolve(f, selector) {
                    Ok(j) => Need::Field(j),
                    Err(error) => match groups.iter().position(|g| &g.name == selector) {
                        Some(g) => Need::Group(g),
                        None if !selector.starts_with('-') => {
                            return Err(err(
                                f.ident.span(),
                                format!(
                                    "`{selector}` names no field, positional or group of this struct"
                                ),
                            ));
                        }
                        None => match flattened(selector) {
                            Some(cross) => Need::Flattened(cross),
                            None => return Err(error),
                        },
                    },
                };
                rules.requires.push((i, need, message.clone()));
            }
            let other_than_self = |selector: &str| {
                let other = resolve(f, selector)?;
                if other == i {
                    return Err(err(
                        f.ident.span(),
                        format!("`{selector}` is this field: name another one"),
                    ));
                }
                Ok(other)
            };
            let condition = |selector: &str, equals: &Option<String>, instead: &str| {
                let other = other_than_self(selector)?;
                let comparable = match &fields[other].kind {
                    Kind::Count(_) => false,
                    Kind::Switch => equals.as_deref().is_none_or(is_bool_word),
                    _ => !fields[other].keywords,
                };
                if equals.is_some() && !comparable {
                    return Err(err(
                        f.ident.span(),
                        format!("`{selector}` has no value to compare: use `{instead}`"),
                    ));
                }
                Ok(other)
            };
            for (selector, equals, value) in &f.default_ifs {
                let instead = format!("default_if(\"{selector}\", \"…\")");
                let other = condition(selector, equals, &instead)?;
                rules
                    .default_ifs
                    .push((i, other, equals.clone(), value.clone()));
            }
            for (selector, equals) in &f.required_ifs {
                let instead = format!("required_if(\"{selector}\")");
                let other = condition(selector, equals, &instead)?;
                rules.required_ifs.push((i, other, equals.clone()));
            }
            if !f.required_if_all.is_empty() {
                let mut all = Vec::new();
                for (selector, equals) in &f.required_if_all {
                    let instead = format!("required_if_all(\"{selector}\")");
                    all.push((condition(selector, equals, &instead)?, equals.clone()));
                }
                rules.required_if_all.push((i, all));
            }
            for (equals, selector) in &f.requires_ifs {
                let target = other_than_self(selector)?;
                let comparable = match &f.kind {
                    Kind::Count(_) => false,
                    Kind::Switch => is_bool_word(equals),
                    _ => !f.keywords,
                };
                if !comparable {
                    let message = match &f.kind {
                        Kind::Switch => {
                            format!("a switch's value is `true` or `false`, not `{equals}`")
                        }
                        _ => format!(
                            "this field has no value to compare: use `requires = \"{selector}\"`"
                        ),
                    };
                    return Err(err(f.ident.span(), message));
                }
                rules.requires_ifs.push((i, equals.clone(), target));
            }
            if f.exclusive {
                rules.exclusives.push(i);
            }
            if !f.required_unless_all.is_empty() {
                let others = f
                    .required_unless_all
                    .iter()
                    .map(|s| other_than_self(s))
                    .collect::<Result<_>>()?;
                rules.required_unless_all.push((i, others));
            }
            if !f.required_unless.is_empty() {
                let others = f
                    .required_unless
                    .iter()
                    .map(|s| other_than_self(s))
                    .collect::<Result<_>>()?;
                rules.required_unless.push((i, others));
            }
            if let Some(group) = &f.group {
                let g = groups
                    .iter()
                    .position(|g| &g.name == group)
                    .ok_or_else(|| {
                        err(
                            f.ident.span(),
                            format!("no `#[arg(group(\"{group}\"))]` on the struct"),
                        )
                    })?;
                rules.members[g].push(i);
            }
        }
        for (i, need, _) in &rules.requires {
            if let Need::Group(g) = need
                && rules.members[*g].is_empty()
            {
                return Err(err(
                    fields[*i].ident.span(),
                    format!("group `{}` has no member", groups[*g].name),
                ));
            }
        }
        if let Some((g, _)) = groups
            .iter()
            .zip(&rules.members)
            .find(|(g, members)| g.required && members.is_empty())
        {
            return Err(err(
                Span::call_site(),
                format!("group `{}` is required, but no field is in it", g.name),
            ));
        }
        Ok(rules)
    }

    fn is_displaced(&self, fields: &[Field], f: &Field) -> bool {
        !self.beats[index_of(fields, f)].is_empty()
    }

    fn displace(&self, fields: &[Field], f: &Field) -> TokenStream2 {
        let i = index_of(fields, f);
        if self.beats[i].is_empty() {
            return quote!();
        }
        let standing = state_flag(&f.ident);
        let clears = self.beats[i].iter().map(|&j| {
            let other = &fields[j];
            let slot = slot(&other.ident);
            let state = state_flag(&other.ident);
            let clear = match &other.kind {
                _ if other.keywords => quote!(#slot.clear();),
                Kind::Switch if other.negate.is_some() => {
                    quote!(#slot = ::core::option::Option::None;)
                }
                Kind::Switch => quote!(#slot = false;),
                Kind::Count(_) => quote!(#slot = 0;),
                Kind::Optional(_) | Kind::Required(_) => {
                    quote!(#slot = ::core::option::Option::None;)
                }
                Kind::Many(_) => other.clear(),
            };
            quote!(#clear #state.displace();)
        });
        quote!(#standing.clear_displaced(); #(#clears)*)
    }

    fn exclusive(
        &self,
        fields: &[Field],
        groups: &[Group],
        flattens: &[(Ident, Type)],
    ) -> TokenStream2 {
        let pairs = self.conflicts.iter().map(|(a, b, message)| {
            let (fa, fb) = (&fields[*a], &fields[*b]);
            let (has_a, has_b) = (fa.has(), fb.has());
            let (name_a, name_b) = (lit_str(&fa.display()), lit_str(&fb.display()));
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name_a, #name_b)),
                message.as_deref(),
            );
            quote! {
                if #has_a && #has_b {
                    return ::core::result::Result::Err(#error);
                }
            }
        });
        let at_most_one = groups.iter().zip(&self.members).filter(|(g, _)| !g.multiple).map(|(g, members)| {
            let checks = members.iter().map(|&m| {
                let has = fields[m].has();
                let name = lit_str(&fields[m].display());
                let error = worded(
                    quote!(__wa::Error::conflict(__input.offset(), __first, #name)),
                    g.message.as_deref(),
                );
                quote! {
                    if #has {
                        if let ::core::option::Option::Some(__first) = __first {
                            return ::core::result::Result::Err(#error);
                        }
                        __first = ::core::option::Option::Some(#name);
                    }
                }
            });
            quote! {{
                let mut __first: ::core::option::Option<&'static str> = ::core::option::Option::None;
                #(#checks)*
            }}
        });
        let cross = self.cross_conflicts.iter().map(|(i, selector, message)| {
            let f = &fields[*i];
            let has = f.has();
            let name = lit_str(&f.display());
            let (long, short) = cross_tokens(selector);
            let query = cross_query(flattens);
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name, __cross.name)),
                message.as_deref(),
            );
            quote! {{
                let (__long, __short) = (#long, #short);
                #query
                if #has && __cross.given {
                    return ::core::result::Result::Err(#error);
                }
            }}
        });
        let global = self.global_conflicts.iter().map(|(i, selector, message)| {
            let f = &fields[*i];
            let has = f.has();
            let name = lit_str(&f.display());
            let (long, short) = cross_tokens(selector);
            let unknown = format!(
                "`{}` names no flag or positional of this struct, nor a global flag of an ancestor",
                cross_spelling(selector)
            );
            let error = worded(
                quote!(__wa::Error::conflict(__input.offset(), #name, __g.name)),
                message.as_deref(),
            );
            quote! {{
                let (__long, __short) = (#long, #short);
                let __g = __globals.supplied(__long, __short);
                if __g.name.is_empty() {
                    return ::core::result::Result::Err(__wa::Error::invalid(#unknown));
                }
                if #has && __g.given {
                    return ::core::result::Result::Err(#error);
                }
            }}
        });
        quote!(#(#pairs)* #(#cross)* #(#global)* #(#at_most_one)*)
    }

    fn default_ifs(&self, fields: &[Field]) -> TokenStream2 {
        let (mut conditions, mut fills) = (Vec::new(), Vec::new());
        for (n, (_, other, equals)) in self.required_ifs.iter().enumerate() {
            let holds = format_ident!("__required_if_{n}");
            let condition_tokens = condition(&fields[*other], equals.as_deref());
            conditions.push(quote!(let #holds = #condition_tokens;));
        }
        for (n, (_, all)) in self.required_if_all.iter().enumerate() {
            let holds = format_ident!("__required_if_all_{n}");
            let each = all
                .iter()
                .map(|(other, equals)| condition(&fields[*other], equals.as_deref()));
            conditions.push(quote!(let #holds = #(#each)&&*;));
        }
        for (n, (field, equals, _)) in self.requires_ifs.iter().enumerate() {
            let holds = format_ident!("__requires_if_{n}");
            let condition_tokens = condition(&fields[*field], Some(equals));
            conditions.push(quote!(let #holds = #condition_tokens;));
        }
        for &i in &self.exclusives {
            let (has, name) = (fields[i].has(), lit_str(&fields[i].display()));
            let others = fields
                .iter()
                .enumerate()
                .filter(|&(j, _)| j != i)
                .map(|(_, other)| {
                    let (other_has, other_name) = (other.has(), lit_str(&other.display()));
                    quote! {
                        if #other_has {
                            return ::core::result::Result::Err(
                                __wa::Error::conflict(__input.offset(), #name, #other_name),
                            );
                        }
                    }
                });
            conditions.push(quote!(if #has { #(#others)* }));
        }
        for (n, (field, other, equals, value)) in self.default_ifs.iter().enumerate() {
            let f = &fields[*field];
            let holds = format_ident!("__default_if_{n}");
            let condition_tokens = condition(&fields[*other], equals.as_deref());
            conditions.push(quote!(let #holds = #condition_tokens;));
            let unset = f.unset(self.is_displaced(fields, f));
            let slot = slot(&f.ident);
            let fill = match &f.kind {
                Kind::Switch => {
                    let value = value == "true";
                    match f.negate {
                        Some(_) => quote!(#slot = ::core::option::Option::Some(#value);),
                        None => quote!(#slot = #value;),
                    }
                }
                _ => {
                    let bytes = lit_bytes(value);
                    f.assign(quote!(__wa::BStr::new(#bytes)), &f.display())
                }
            };
            fills.push(quote!(if #holds && #unset { #fill }));
        }
        quote!(#(#conditions)* #(#fills)*)
    }

    fn supplied(&self, fields: &[Field]) -> TokenStream2 {
        let mut seen = Vec::new();
        let snapshots = self.requires.iter().filter_map(|&(i, _, _)| {
            if seen.contains(&i) {
                return None;
            }
            seen.push(i);
            let supplied = format_ident!("__supplied_{}", fields[i].ident);
            let has = fields[i].has();
            Some(quote!(let #supplied = #has;))
        });
        quote!(#(#snapshots)*)
    }

    fn required(
        &self,
        fields: &[Field],
        groups: &[Group],
        flattens: &[(Ident, Type)],
        negated: Option<&TokenStream2>,
    ) -> TokenStream2 {
        let unless_negated = |checks: TokenStream2| match negated {
            Some(negated) => quote!(if #negated { #checks }),
            None => checks,
        };
        let missing = |f: &Field| {
            let name = lit_str(&f.display());
            if let Some(ety) = &f.arg_group {
                let ety = type_tokens(ety);
                return quote!(
                    __wa::Error::missing_one_of(
                        __input.offset(),
                        <#ety as ::winnow_args::ArgGroup>::NAME,
                        <#ety as ::winnow_args::ArgGroup>::DISPLAYS,
                    )
                );
            }
            match f.role {
                Role::Positional { .. } => {
                    quote!(__wa::Error::missing_argument(__input.offset(), #name))
                }
                _ => quote!(__wa::Error::missing_required(__input.offset(), #name)),
            }
        };
        let displaced = |f: &Field| {
            self.is_displaced(fields, f).then(|| {
                let state = state_flag(&f.ident);
                quote!(&& !#state.displaced())
            })
        };
        let conditional = |i: usize| {
            let mut unless = self.required_unless.iter().chain(&self.required_unless_all);
            unless.any(|(j, _)| *j == i)
        };
        let built = |i: usize, f: &Field| {
            matches!(f.kind, Kind::Required(_))
                && !f.keywords
                && !matches!(f.role, Role::Subcommand)
                && !conditional(i)
        };
        let plain = fields
            .iter()
            .enumerate()
            .filter(|&(i, f)| f.required || built(i, f))
            .map(|(_, f)| {
                let (has, displaced) = (f.has(), displaced(f));
                let error = missing(f);
                quote!(if !#has #displaced { __wa::missing(&mut __missing, #error); })
            });
        let unless = self.required_unless.iter().map(|(i, others)| {
            let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
            let others = others.iter().map(|&j| fields[j].has());
            let error = missing(&fields[*i]);
            quote! {
                if !#has #displaced #(&& !#others)* {
                    __wa::missing(&mut __missing, #error);
                }
            }
        });
        let one_of = groups
            .iter()
            .zip(&self.members)
            .filter(|(g, _)| g.required)
            .map(|(g, members)| {
                let group = lit_str(&g.name);
                let has = members.iter().map(|&m| fields[m].has());
                let names = members.iter().map(|&m| lit_str(&fields[m].display()));
                let error = worded(
                    quote!(__wa::Error::missing_one_of(__input.offset(), #group, &[#(#names),*])),
                    g.message.as_deref(),
                );
                quote! {
                    if #(!#has)&&* {
                        return ::core::result::Result::Err(#error);
                    }
                }
            });
        let requires = self.requires.iter().map(|(i, need, message)| {
            let supplied = format_ident!("__supplied_{}", fields[*i].ident);
            let by = lit_str(&fields[*i].display());
            match need {
                Need::Field(j) => {
                    let target = lit_str(&fields[*j].display());
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), #target, #by)),
                        message.as_deref(),
                    );
                    let satisfied = fields[*j].has();
                    quote! {
                        if #supplied && !(#satisfied) {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
                Need::Group(g) => {
                    let members = &self.members[*g];
                    let has = members.iter().map(|&m| fields[m].has());
                    let names = members.iter().map(|&m| lit_str(&fields[m].display()));
                    let group = lit_str(&groups[*g].name);
                    let error = worded(
                        quote!(__wa::Error::one_of_required_by(
                            __input.offset(),
                            #group,
                            &[#(#names),*],
                            #by,
                        )),
                        message.as_deref(),
                    );
                    quote! {
                        if #supplied && !(#(#has)||*) {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
                Need::Flattened(selector) => {
                    let (long, short) = cross_tokens(selector);
                    let query = cross_query(flattens);
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), __cross.name, #by)),
                        message.as_deref(),
                    );
                    quote! {{
                        let (__long, __short) = (#long, #short);
                        #query
                        if #supplied && !__cross.satisfied {
                            return ::core::result::Result::Err(#error);
                        }
                    }}
                }
                Need::Global(selector) => {
                    let (long, short) = cross_tokens(selector);
                    let unknown = format!(
                        "`{}` names no flag or positional of this struct, nor a global flag of an ancestor",
                        cross_spelling(selector)
                    );
                    let error = worded(
                        quote!(__wa::Error::required_by(__input.offset(), __g.name, #by)),
                        message.as_deref(),
                    );
                    quote! {{
                        let (__long, __short) = (#long, #short);
                        let __g = __globals.supplied(__long, __short);
                        if __g.name.is_empty() {
                            return ::core::result::Result::Err(__wa::Error::invalid(#unknown));
                        }
                        if #supplied && !__g.satisfied {
                            return ::core::result::Result::Err(#error);
                        }
                    }}
                }
            }
        });
        let unless_all = self.required_unless_all.iter().map(|(i, others)| {
            let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
            let others = others.iter().map(|&j| fields[j].has());
            let error = missing(&fields[*i]);
            quote! {
                if !#has #displaced && !(#(#others)&&*) {
                    __wa::missing(&mut __missing, #error);
                }
            }
        });
        let missing: Vec<TokenStream2> = plain.chain(unless).chain(unless_all).collect();
        let missing = (!missing.is_empty()).then(|| {
            unless_negated(quote! {
                let mut __missing = ::core::option::Option::None;
                #(#missing)*
                if let ::core::option::Option::Some(__error) = __missing {
                    return ::core::result::Result::Err(__error);
                }
            })
        });
        let required_ifs = self
            .required_ifs
            .iter()
            .enumerate()
            .map(|(n, (i, j, equals))| {
                let holds = format_ident!("__required_if_{n}");
                let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
                let target = lit_str(&fields[*i].display());
                let by = match equals {
                    Some(equals) => format!("{}={equals}", fields[*j].display()),
                    None => fields[*j].display(),
                };
                let by = lit_str(&by);
                quote! {
                    if #holds && !#has #displaced {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let required_if_all = self
            .required_if_all
            .iter()
            .enumerate()
            .map(|(n, (i, all))| {
                let holds = format_ident!("__required_if_all_{n}");
                let (has, displaced) = (fields[*i].has(), displaced(&fields[*i]));
                let target = lit_str(&fields[*i].display());
                let by: Vec<String> = all
                    .iter()
                    .map(|(j, equals)| match equals {
                        Some(equals) => format!("{}={equals}", fields[*j].display()),
                        None => fields[*j].display(),
                    })
                    .collect();
                let by = lit_str(&by.join(", "));
                quote! {
                    if #holds && !#has #displaced {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let requires_ifs = self
            .requires_ifs
            .iter()
            .enumerate()
            .map(|(n, (i, equals, j))| {
                let holds = format_ident!("__requires_if_{n}");
                let has = fields[*j].has();
                let target = lit_str(&fields[*j].display());
                let by = lit_str(&format!("{}={equals}", fields[*i].display()));
                quote! {
                    if #holds && !#has {
                        return ::core::result::Result::Err(
                            __wa::Error::required_by(__input.offset(), #target, #by),
                        );
                    }
                }
            });
        let required_ifs = unless_negated(quote!(#(#required_ifs)*));
        let required_if_all = unless_negated(quote!(#(#required_if_all)*));
        let one_of = unless_negated(quote!(#(#one_of)*));
        quote!(#missing #required_ifs #required_if_all #(#requires_ifs)* #one_of #(#requires)*)
    }
}

/// Conditions and computed defaults.
fn condition(other: &Field, equals: Option<&str>) -> TokenStream2 {
    let other_slot = slot(&other.ident);
    let is = |ty: &Type, equals: &str| {
        let literal = lit_bytes(equals);
        if let Some(parse) = &other.parse_with {
            return quote! {
                |__v| __wa::parse_with(__wa::BStr::new(#literal), #parse)
                    .is_ok_and(|__literal| __literal == *__v)
            };
        }
        let (ty, unwrap) = other.parsed(ty);
        quote! {
            |__v| <#ty as ::winnow_args::FromArg>::from_arg(__wa::BStr::new(#literal))
                .is_ok_and(|__literal| __literal #unwrap == *__v)
        }
    };
    match (equals, &other.kind) {
        (None, _) => other.has(),
        (Some(equals), Kind::Switch) => {
            let equals = equals == "true";
            match other.negate {
                Some(_) => quote!((#other_slot == ::core::option::Option::Some(#equals))),
                None => quote!((#other_slot == #equals)),
            }
        }
        (Some(equals), Kind::Optional(ty)) if other.shape == Shape::MaybeValue => {
            let is = is(ty, equals);
            quote!(#other_slot.as_ref().and_then(::core::option::Option::as_ref).is_some_and(#is))
        }
        (Some(equals), Kind::Optional(ty) | Kind::Required(ty)) => {
            let is = is(ty, equals);
            quote!(#other_slot.as_ref().is_some_and(#is))
        }
        (Some(equals), Kind::Many(ty)) if other.shape == Shape::Plain => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().any(#is))
        }
        (Some(equals), Kind::Many(ty)) if other.shape == Shape::Signed => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().map(|(_, __v)| __v).any(#is))
        }
        (Some(equals), Kind::Many(ty)) => {
            let is = is(ty, equals);
            quote!(#other_slot.iter().flatten().any(#is))
        }
        (Some(_), Kind::Count(_)) => unreachable!("refused when the rules were read"),
    }
}

fn default_froms(fields: &[Field], rules: &Rules, generic: bool) -> Result<TokenStream2> {
    let index = |f: &Field, name: &Ident| -> Result<usize> {
        let i = fields
            .iter()
            .position(|other| other.ident == *name)
            .ok_or_else(|| {
                err(
                    name.span(),
                    format!("`{name}` is not a field of this struct"),
                )
            })?;
        let other = &fields[i];
        if other.ident == f.ident {
            return Err(err(
                name.span(),
                "a default cannot be made from its own field",
            ));
        }
        if other.keywords || matches!(other.role, Role::Subcommand) {
            return Err(err(
                name.span(),
                format!("`{name}` is a subcommand or `keywords`: a default is made from values"),
            ));
        }
        Ok(i)
    };
    let mut order: Vec<usize> = Vec::new();
    let mut visiting: Vec<usize> = Vec::new();
    fn visit(
        i: usize,
        fields: &[Field],
        index: &dyn Fn(&Field, &Ident) -> Result<usize>,
        order: &mut Vec<usize>,
        visiting: &mut Vec<usize>,
    ) -> Result<()> {
        let Some((names, _)) = &fields[i].default_from else {
            return Ok(());
        };
        if order.contains(&i) {
            return Ok(());
        }
        if visiting.contains(&i) {
            return Err(err(
                fields[i].ident.span(),
                "these `default_from` fields are made from each other",
            ));
        }
        visiting.push(i);
        for name in names {
            visit(index(&fields[i], name)?, fields, index, order, visiting)?;
        }
        visiting.pop();
        order.push(i);
        Ok(())
    }
    for i in 0..fields.len() {
        visit(i, fields, &index, &mut order, &mut visiting)?;
    }
    let mut out = Vec::new();
    for i in order {
        let f = &fields[i];
        let (names, function) = f.default_from.as_ref().expect("in the order only with one");
        let args: Vec<Ident> = (0..names.len())
            .map(|n| format_ident!("__from_{n}"))
            .collect();
        let value = if generic {
            quote!((#function)(#(#args),*))
        } else {
            let mut taken = Vec::new();
            for name in names {
                taken.push(fields[index(f, name)?].given_type());
            }
            let made = f.made_type();
            quote!({
                fn __typed<__F: ::core::ops::FnOnce(#(&#taken),*) -> #made>(f: __F) -> __F {
                    f
                }
                __typed(#function)(#(#args),*)
            })
        };
        let mut body = f.set(value);
        for (name, arg) in names.iter().zip(&args).rev() {
            let other = &fields[index(f, name)?];
            let source = slot(&other.ident);
            body = match &other.kind {
                Kind::Required(_) => {
                    quote!(if let ::core::option::Option::Some(#arg) = #source.as_ref() { #body })
                }
                Kind::Switch if other.negate.is_some() => {
                    quote!({ let #arg = &#source.unwrap_or(false); #body })
                }
                _ => quote!({ let #arg = &#source; #body }),
            };
        }
        let unset = f.unset(rules.is_displaced(fields, f));
        out.push(quote!(if #unset { #body }));
    }
    Ok(quote!(#(#out)*))
}

/// `own`, a `&'static [elem]` of the help data, then `field` of each
/// flattened struct's help, joined at compile time by the `concat` helper.
fn with_flattened(
    own: TokenStream2,
    flattens: &[(Ident, Type)],
    field: TokenStream2,
    elem: TokenStream2,
    concat: TokenStream2,
) -> TokenStream2 {
    if flattens.is_empty() {
        return own;
    }
    let more = flattens
        .iter()
        .map(|(_, ty)| quote!(<#ty as ::winnow_args::Args>::HELP.#field));
    let more: Vec<TokenStream2> = more.collect();
    quote!({
        const __OWN: &[#elem] = #own;
        const __N: usize = __OWN.len() #(+ #more.len())*;
        const __ALL: [#elem; __N] = ::winnow_args::__private::#concat::<__N>(&[__OWN, #(#more),*]);
        &__ALL
    })
}

fn in_help_order(fields: &[Field]) -> Vec<&Field> {
    let mut ordered: Vec<((usize, bool), &Field)> = fields
        .iter()
        .enumerate()
        .map(|(i, f)| ((f.display_order.unwrap_or(i), f.display_order.is_none()), f))
        .collect();
    ordered.sort_by_key(|&(key, _)| key);
    ordered.into_iter().map(|(_, f)| f).collect()
}

fn vec_field(f: Option<&SynField>, shape: &str) -> Result<Option<(Ident, Type)>> {
    let Some(f) = f else {
        return Ok(None);
    };
    let ty = last_segment(&f.ty)
        .filter(|s| s.ident == "Vec")
        .and_then(|s| inner(&s))
        .ok_or_else(|| err(f.ty.span(), shape.to_owned()))?;
    Ok(Some((f.ident.clone().expect("named field"), ty)))
}

fn subcommand_type(f: &Field) -> Type {
    match &f.kind {
        Kind::Optional(ty) | Kind::Required(ty) => ty.clone(),
        _ => unreachable!("rejected for subcommands in `field`"),
    }
}

fn spellings(f: &Field) -> Vec<&str> {
    let mut longs = f.every_long();
    longs.extend(f.negate.as_deref());
    longs
}

fn check_duplicates(fields: &[Field]) -> Result<()> {
    for (i, a) in fields.iter().enumerate() {
        for b in &fields[..i] {
            let theirs = b.shorts();
            let clash = a
                .shorts()
                .into_iter()
                .find(|c| theirs.contains(c))
                .map(|c| format!("-{c}"))
                .or_else(|| {
                    let longs = spellings(b);
                    spellings(a)
                        .into_iter()
                        .find(|l| longs.contains(l))
                        .map(|l| format!("--{l}"))
                });
            if let Some(name) = clash {
                return Err(err(
                    a.ident.span(),
                    format!("`{name}` is already used by `{}`", b.ident),
                ));
            }
        }
    }
    Ok(())
}

fn check_positional_order(positionals: &[&Field]) -> Result<()> {
    let rank = |f: &Field| match f.kind {
        Kind::Required(_) => 0,
        Kind::Optional(_) => 1,
        Kind::Many(_) | Kind::Switch | Kind::Count(_) => 2,
    };
    for pair in positionals.windows(2) {
        if rank(pair[1]) < rank(pair[0]) || rank(pair[0]) == 2 {
            return Err(err(
                pair[1].ident.span(),
                "positionals must be required, then optional, then one `Vec` last",
            ));
        }
    }
    Ok(())
}

// ---- expansion -------------------------------------------------------------

pub fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    let data = match &input.data {
        Data::Struct(data) => data,
        _ => return Err(err(input.span, "`Args` can only be derived for structs")),
    };
    let no_fields = Vec::new();
    let named: &[SynField] = match data {
        Fields::Named(named) => named,
        Fields::Unit => &no_fields,
        Fields::Unnamed(fields) => {
            let at = fields.first().map(|f| f.tuple_span()).unwrap_or(input.span);
            return Err(err(
                at,
                "`Args` needs a struct with named fields, or a unit struct",
            ));
        }
    };
    let roles = named.iter().map(role).collect::<Result<Vec<_>>>()?;
    let with_role = |wanted: fn(FieldRole) -> bool| {
        named
            .iter()
            .zip(&roles)
            .filter(move |(_, (role, _))| wanted(*role))
            .map(|(f, _)| f)
    };
    let options = struct_options(input)?;
    let mut fields = named
        .iter()
        .zip(&roles)
        .filter(|(_, (role, _))| *role == FieldRole::Option)
        .map(|(f, &(_, verbatim))| field(f, verbatim))
        .collect::<Result<Vec<_>>>()?;
    for field in fields.iter_mut().filter(|field| field.heading.is_none()) {
        field.heading.clone_from(&options.next_help_heading);
    }
    let fields = fields;
    let skipped: Vec<&Ident> =
        with_role(|role| matches!(role, FieldRole::Skip | FieldRole::UnknownEnv))
            .filter_map(|f| f.ident.as_ref())
            .collect();
    let sequences: Vec<&SynField> =
        with_role(|role| matches!(role, FieldRole::Sequence { .. })).collect();
    if let Some(extra) = sequences.get(1) {
        return Err(err(
            field_span(extra),
            "a struct has at most one `sequence` field",
        ));
    }
    let sequence_unknown = roles
        .iter()
        .any(|(role, _)| *role == FieldRole::Sequence { unknown: true });
    let sequence = vec_field(
        sequences.first().copied(),
        "a `sequence` field is a `Vec<T>` of an `Occurrence` enum",
    )?;
    let sequence_ty = sequence.as_ref().map(|(_, ty)| ty.clone());
    let sequence_tokens = sequence_ty.as_ref().map(type_tokens);
    let unknowns: Vec<&SynField> = with_role(|role| role == FieldRole::Unknown).collect();
    if let Some(extra) = unknowns.get(1) {
        return Err(err(
            field_span(extra),
            "a struct has at most one `unknown` field",
        ));
    }
    let unknown = vec_field(
        unknowns.first().copied(),
        "an `unknown` field is a `Vec<T>`",
    )?;
    let unknown_envs: Vec<&SynField> = with_role(|role| role == FieldRole::UnknownEnv).collect();
    if let Some(extra) = unknown_envs.get(1) {
        return Err(err(
            field_span(extra),
            "a struct has at most one `unknown_env` field",
        ));
    }
    let unknown_env_field: Option<(Ident, Type)> = unknown_envs
        .first()
        .and_then(|f| Some((f.ident.clone()?, f.ty.clone())));
    let flattens: Vec<(Ident, Type)> = with_role(|role| role == FieldRole::Flatten)
        .map(|f| (f.ident.clone().expect("named field"), f.ty.clone()))
        .collect();
    if !flattens.is_empty() && !input.generics.params.is_empty() {
        return Err(err(
            input.ident.span(),
            "`flatten` in a generic struct is not supported yet",
        ));
    }
    if let (Some((ident, _)), None, true) = (
        &unknown_env_field,
        &options.unknown_env,
        flattens.is_empty(),
    ) {
        return Err(err(
            ident.span(),
            "an `unknown_env` field needs `#[arg(unknown_env(prefix = \"…\"))]` on the struct",
        ));
    }
    check_duplicates(&fields)?;
    let positionals: Vec<&Field> = fields
        .iter()
        .filter(|f| f.is_positional() && f.double_dash() != DoubleDash::Required)
        .collect();
    check_positional_order(&positionals)?;
    let trailing: Vec<&Field> = fields
        .iter()
        .filter(|f| f.double_dash() == DoubleDash::Required)
        .collect();
    if let Some(extra) = trailing.get(1) {
        return Err(err(
            extra.ident.span(),
            "a struct has at most one `double_dash = \"required\"` positional",
        ));
    }
    let trailing = trailing.first().copied();
    let preserving: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.double_dash() == DoubleDash::Preserve)
        .map(|(i, _)| i)
        .collect();
    if let (Some(t), false) = (trailing, preserving.is_empty()) {
        return Err(err(
            t.ident.span(),
            "a `double_dash = \"preserve\"` positional keeps the `--` this one waits for",
        ));
    }
    let verbatim = common::flag(&input.attrs, "verbatim_doc_comment");
    let (doc_about, doc_long_about) = docs(&input.attrs, verbatim)?;
    // The pages keep the doc comment where help shows a constant.
    #[cfg(doc_fragments)]
    let about_text = options
        .about
        .as_ref()
        .map_or_else(|| doc_about.clone(), |s| s.page(&doc_about));
    #[cfg(doc_fragments)]
    let long_about_text = options
        .long_about
        .as_ref()
        .map_or_else(|| doc_long_about.clone(), |s| s.page(&doc_long_about));
    let about = options.about.map_or_else(|| text(&doc_about), |s| s.help());
    let long_about = options
        .long_about
        .map_or_else(|| text(&doc_long_about), |s| s.help());
    #[cfg(doc_fragments)]
    let (after_text, after_long_text) = (
        options.after_help.page(""),
        options.after_long_help.page(""),
    );
    let (after_help, after_long_help) = (options.after_help.help(), options.after_long_help.help());
    #[cfg(doc_fragments)]
    let (before_text, before_long_text) = (
        options.before_help.page(""),
        options.before_long_help.page(""),
    );
    let (before_help, before_long_help) =
        (options.before_help.help(), options.before_long_help.help());
    let usage_text = options.usage.page("");
    let usage = options
        .usage
        .constant
        .unwrap_or_else(|| lit_str(&usage_text));
    let rules = Rules::new(&fields, &options.groups, &flattens)?;
    let mut cross_checks = Vec::new();
    // This struct's own global flags, as a table a subcommand's rules can ask
    // about, and the record of which were given on this command line.
    let has_globals = fields.iter().any(Field::is_global);
    // The given bits are a u128: one per `global` field of this struct.
    let global_cap = has_globals.then(|| {
        let n = Literal::usize_unsuffixed(fields.iter().filter(|f| f.is_global()).count());
        quote!(
            const _: () = assert!(#n <= 128, "a struct cannot have more than 128 `global` flags");
        )
    });
    let specs_const = (has_globals || !flattens.is_empty()).then(|| {
        let specs = fields.iter().filter(|f| f.is_global()).map(|f| {
            let longs = f.every_long().into_iter().map(lit_str);
            let shorts = f.shorts().into_iter().map(lit_char);
            let name = lit_str(&f.display());
            let envs = f
                .env
                .iter()
                .chain(&f.env_fallback)
                .chain(&f.deprecated_env)
                .map(|n| lit_str(n));
            let env_truthy = matches!(f.kind, Kind::Switch);
            let has_default =
                !f.defaults.is_empty() || f.default_fn.is_some() || f.default_from.is_some();
            quote! {
                __wa::GlobalSpec {
                    longs: &[#(#longs),*],
                    shorts: &[#(#shorts),*],
                    name: #name,
                    env: &[#(#envs),*],
                    env_truthy: #env_truthy,
                    has_default: #has_default,
                }
            }
        });
        quote!(const __SPECS: &[__wa::GlobalSpec] = &[#(#specs),*];)
    });
    let given_decl = (has_globals || !flattens.is_empty())
        .then(|| quote!(let __given = ::core::cell::Cell::new(0u128);));
    // A global flag given sets the bit of its place in `__SPECS`: no heap.
    let record_given = |f: &Field| -> TokenStream2 {
        let Some(bit) = fields
            .iter()
            .filter(|f| f.is_global())
            .position(|g| g.ident == f.ident)
        else {
            return quote!();
        };
        let bit = Literal::usize_unsuffixed(bit);
        quote!(__given.set(__given.get() | (1u128 << #bit));)
    };
    let mut check_cross = |selector: &Cross| {
        let (long, short) = cross_tokens(selector);
        let targets = flattens.iter().map(|(_, ty)| {
            quote!(::winnow_args::__private::has_flag(
                <#ty as ::winnow_args::Args>::HELP.items, #long, #short
            ))
        });
        let selector = match selector {
            Cross::Long(long) => format!("`--{long}`"),
            Cross::Short(short) => format!("`-{short}`"),
        };
        let message = format!(
            "{selector} names no flag of this struct or one it flattens; a negation is named by its flag"
        );
        cross_checks.push(quote! {
            const _: () = assert!((#(#targets)||*), #message);
        });
    };
    for (_, selector, _) in &rules.cross_conflicts {
        check_cross(selector);
    }
    for (_, need, _) in &rules.requires {
        if let Need::Flattened(selector) = need {
            check_cross(selector);
        }
    }
    let validate = options.validate.map(|check| quote!((#check)(&__built)?;));

    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = common::split_for_impl(&input.generics);

    let given_once = |f: &Field| {
        !(f.keywords
            || f.tristate
            || !matches!(f.role, Role::Flag { .. })
            || !matches!(f.kind, Kind::Switch | Kind::Optional(_) | Kind::Required(_)))
    };
    let repeat_of = |f: &Field| match f
        .override_self
        .or(options.override_self)
        .unwrap_or_default()
    {
        _ if !given_once(f) => OverrideSelf::Last,
        mode => mode,
    };
    let remembers = |f: &Field| {
        repeat_of(f) != OverrideSelf::Last
            || options.args_conflicts_with_subcommands && given_once(f) && !f.is_global()
    };
    let sub_type = fields
        .iter()
        .find(|f| matches!(f.role, Role::Subcommand))
        .map(subcommand_type);
    let sub_type_tokens = sub_type.as_ref().map(type_tokens);

    let mut slot_parts: Vec<(Ident, TokenStream2, TokenStream2)> = fields
        .iter()
        .map(|f| {
            let none = quote!(::core::option::Option::None);
            let new = quote!(::std::vec::Vec::new());
            let (ty, init) = match &f.kind {
                // An `arg_group` field's slot: the member index and its value
                // word and its offset, owned; the last occurrence, or every one
                // for a `Vec`.
                _ if f.arg_group.is_some() => {
                    if matches!(f.kind, Kind::Many(_)) {
                        (
                            quote!(
                                ::std::vec::Vec<(
                                    usize,
                                    usize,
                                    ::core::option::Option<::std::boxed::Box<[u8]>>,
                                )>
                            ),
                            new,
                        )
                    } else {
                        (
                            quote!(
                                ::core::option::Option<(
                                    usize,
                                    usize,
                                    ::core::option::Option<::std::boxed::Box<[u8]>>,
                                )>
                            ),
                            none,
                        )
                    }
                }
                _ if f.keywords => (quote!(::std::vec::Vec<&__wa::BStr>), new),
                Kind::Switch if f.negate.is_some() => (quote!(::core::option::Option<bool>), none),
                Kind::Switch => (quote!(bool), quote!(false)),
                Kind::Count(ty) => {
                    let ty = type_tokens(ty);
                    (quote!(#ty), quote!(0))
                }
                Kind::Required(ty) => {
                    let ty = type_tokens(ty);
                    (quote!(::core::option::Option<#ty>), none)
                }
                Kind::Optional(_) => (f.given_type(), none),
                Kind::Many(_) if f.shape == Shape::OptionalVec => (f.given_type(), none),
                Kind::Many(_) => (f.given_type(), new),
            };
            (slot(&f.ident), ty, init)
        })
        .collect();
    slot_parts.extend(
        fields
            .iter()
            .filter(|f| remembers(f) || rules.is_displaced(&fields, f))
            .map(|f| {
                (
                    state_flag(&f.ident),
                    quote!(::winnow_args::__private::FlagState),
                    quote!(::winnow_args::__private::FlagState::NOT_GIVEN),
                )
            }),
    );
    // An `arg_group` field's seen-member bitmask, a slot like the rest so a
    // flattened struct's `bind` can detect a conflicting second member.
    slot_parts.extend(
        fields
            .iter()
            .filter(|f| f.arg_group.is_some() && !matches!(f.kind, Kind::Many(_)))
            .map(|f| (seen_flag(&f.ident), quote!(u128), quote!(0))),
    );
    let slots = slot_parts
        .iter()
        .map(|(ident, ty, init)| quote!(let mut #ident: #ty = #init;));

    let guard = |f: &Field, stored: TokenStream2| {
        let ident = slot(&f.ident);
        let state = state_flag(&f.ident);
        match repeat_of(f) {
            OverrideSelf::Last if remembers(f) => quote!(#state.set_given(); #stored),
            OverrideSelf::Last => stored,
            OverrideSelf::Error => quote! {
                if #state.given() {
                    return ::core::result::Result::Err(
                        __wa::Error::repeated(__arg.offset(), __arg.spelling()),
                    );
                }
                #state.set_given();
                #stored
            },
            // Read and checked as any occurrence, then put back — unless an
            // `overrides` winner displaced it, which cleared the value: the
            // re-given occurrence then stands.
            OverrideSelf::First => quote! {
                let __given = #state.given();
                #state.set_given();
                let __first = ::core::mem::take(&mut #ident);
                #stored
                if __given && !#state.displaced() {
                    #ident = __first;
                }
            },
        }
    };

    let store = |f: &Field| {
        let ident = slot(&f.ident);
        let displace = rules.displace(&fields, f);
        let stored = match &f.kind {
            _ if f.keywords => {
                let read = f.read();
                quote! {
                    let __value = #read;
                    #ident.push(__value);
                }
            }
            _ if f.bool_value && f.negate.is_some() => quote! {
                #ident = ::core::option::Option::Some(__arg.switch_value()?);
            },
            Kind::Switch if f.bool_value => quote! {
                #ident = __arg.switch_value()?;
            },
            Kind::Many(_) if f.tristate => quote! {
                __arg.check_switch()?;
                #ident.push(true);
            },
            _ if f.tristate || f.negate.is_some() => quote! {
                __arg.check_switch()?;
                #ident = ::core::option::Option::Some(true);
            },
            Kind::Switch => quote! {
                __arg.check_switch()?;
                #ident = true;
            },
            Kind::Count(_) => quote! {
                __arg.check_switch()?;
                #ident = #ident.saturating_add(1);
            },
            Kind::Required(ty) => {
                let value = f.flag_value(ty, quote!(__value));
                let read = f.read();
                quote! {
                    let __value = #read;
                    #ident = ::core::option::Option::Some(#value);
                }
            }
            Kind::Optional(ty) if f.shape == Shape::MaybeValue => {
                let read = f.optional_read(ty);
                quote!(#ident = ::core::option::Option::Some(#read);)
            }
            Kind::Optional(ty) => {
                let value = f.flag_value(ty, quote!(__value));
                match &f.default_missing {
                    Some(_) => {
                        let read = f.read();
                        quote! {
                            let __value = #read;
                            #ident = ::core::option::Option::Some(#value);
                        }
                    }
                    None if f.require_equals => {
                        let value_options = f.value_options();
                        let read_opt = if f.numeric_numbers {
                            quote!(read_value_signed_opt_with)
                        } else {
                            quote!(read_value_opt_with)
                        };
                        quote! {
                            if let ::core::option::Option::Some(__value) =
                                __arg.#read_opt(__input, #value_options)
                            {
                                #ident = ::core::option::Option::Some(#value);
                            }
                        }
                    }
                    None => {
                        let read = f.read();
                        quote! {
                            let __value = #read;
                            #ident = ::core::option::Option::Some(#value);
                        }
                    }
                }
            }
            Kind::Many(ty) if f.shape == Shape::Each => {
                let read = f.optional_read(ty);
                quote!(#ident.push(#read);)
            }
            Kind::Many(ty) if f.shape == Shape::Signed => {
                let read = f.read();
                let push = match f.delimiter {
                    None => {
                        let value = f.flag_value(ty, quote!(__value));
                        quote! {
                            let __value = #read;
                            #ident.push((!__plus, #value));
                        }
                    }
                    Some(d) => {
                        let value = f.flag_value(ty, quote!(__piece));
                        quote! {
                            for __piece in __wa::split(#read, #d) {
                                #ident.push((!__plus, #value));
                            }
                        }
                    }
                };
                quote! {
                    let __plus = matches!(&__arg, __wa::Arg::Short(__flag) if __flag.plus);
                    #push
                }
            }
            Kind::Many(ty) => match f.delimiter {
                None => f.pushing(|ident| {
                    let value = f.flag_value(ty, quote!(__value));
                    let read = f.read();
                    let more = match f.values_max {
                        None => (f.values > 1).then(|| {
                            let more = f.values - 1;
                            quote! {
                                for _ in 0..#more {
                                    let __value = __arg.read_next(__input)?;
                                    #ident.push(#value);
                                }
                            }
                        }),
                        Some(max) => {
                            let (min, value_options) = (f.values, f.value_options());
                            let terminator = match &f.value_terminator {
                                Some(word) => {
                                    let word = lit_bytes(word);
                                    quote!(::core::option::Option::Some(__wa::BStr::new(#word)))
                                }
                                None => quote!(::core::option::Option::None),
                            };
                            let (more, more_unless) = if f.numeric_numbers {
                                (quote!(read_more_signed), quote!(read_more_signed_unless))
                            } else {
                                (quote!(read_more), quote!(read_more_unless))
                            };
                            let read_more = match sub_type_tokens.as_ref() {
                                Some(ty)
                                    if options.subcommand_precedence_over_arg && !f.is_global() =>
                                {
                                    quote! {
                                        __arg.#more_unless(
                                            __input,
                                            #value_options,
                                            #terminator,
                                            <#ty as __wa::Subcommand>::has,
                                        )
                                    }
                                }
                                _ => quote!(__arg.#more(__input, #value_options, #terminator)),
                            };
                            Some(quote! {
                                let mut __taken = 1usize;
                                while __taken < #max {
                                    let ::core::option::Option::Some(__value) = #read_more else {
                                        break;
                                    };
                                    #ident.push(#value);
                                    __taken += 1;
                                }
                                __arg.check_values(__taken, #min)?;
                            })
                        }
                    };
                    quote! {
                        let __value = #read;
                        #ident.push(#value);
                        #more
                    }
                }),
                Some(d) => f.pushing(|ident| {
                    let value = f.flag_value(ty, quote!(__piece));
                    let read = f.read();
                    quote! {
                        for __piece in __wa::split(#read, #d) {
                            #ident.push(#value);
                        }
                    }
                }),
            },
        };
        let stored = guard(f, stored);
        quote!(#stored #displace)
    };

    let negated = |f: &Field| {
        let no = lit_bytes(f.negate.as_ref()?);
        let ident = slot(&f.ident);
        let displace = rules.displace(&fields, f);
        let stored = guard(
            f,
            quote! {
                __arg.check_switch()?;
                #ident = ::core::option::Option::Some(false);
            },
        );
        Some((quote!(#no), quote!(#stored #displace)))
    };
    let plus = |f: &Field| {
        let letter = lit_char(f.plus?);
        let body = if f.tristate {
            let ident = slot(&f.ident);
            let displace = rules.displace(&fields, f);
            let set = if matches!(f.kind, Kind::Many(_)) {
                quote!(#ident.push(false);)
            } else {
                quote!(#ident = ::core::option::Option::Some(false);)
            };
            quote!(#set #displace)
        } else {
            store(f)
        };
        Some((quote!(#letter), body))
    };
    type Part<'a> = &'a dyn Fn(&Field) -> Option<(TokenStream2, TokenStream2)>;
    let arms = |keep: &dyn Fn(&Field) -> bool, tail: &dyn Fn(&Field) -> TokenStream2| {
        let of = |part: Part<'_>| -> Vec<TokenStream2> {
            fields
                .iter()
                .filter(|f| keep(f))
                .filter_map(|f| {
                    let (pattern, body) = part(f)?;
                    let record =
                        DeprecationDoc::record_argument(f.deprecation.as_ref(), &f.display());
                    let tail = tail(f);
                    Some(quote!(#pattern => { #record #body #tail }))
                })
                .collect()
        };
        let mut long = of(&|f| Some((f.long_pattern()?, store(f))));
        long.extend(of(&negated));
        let short = of(&|f| Some((f.short_pattern()?, store(f))));
        (long, short, of(&plus))
    };
    let (long_arms, short_arms, plus_arms) = arms(&|_| true, &record_given);

    // An `arg_group` field's members are this struct's flags too: tried in the
    // `_` arms before the sequence, the flattens and the ancestors' globals.
    let group_bind = |long: bool, ret: TokenStream2| -> Vec<TokenStream2> {
        fields
            .iter()
            .filter(|f| f.arg_group.is_some())
            .map(|f| {
                let ety = f.arg_group.as_ref().expect("checked in `field`");
                let slot = slot(&f.ident);
                let seen = seen_flag(&f.ident);
                let many = matches!(f.kind, Kind::Many(_));
                let lookup = if long {
                    quote!(<#ety as ::winnow_args::ArgGroup>::member_by_long(__flag.name))
                } else {
                    quote!(<#ety as ::winnow_args::ArgGroup>::member_by_short(__flag.letter))
                };
                let conflict = (!many).then(|| {
                    quote! {
                        let __bits = #seen & !(1u128 << __i);
                        if __bits != 0 {
                            return ::core::result::Result::Err(__wa::Error::conflict(
                                __input.offset(),
                                __m.display,
                                <#ety as ::winnow_args::ArgGroup>::MEMBERS[__bits.trailing_zeros() as usize].display,
                            ));
                        }
                    }
                });
                let store = |value: TokenStream2| {
                    if many {
                        quote!(#slot.push((__i, __arg.offset(), #value));)
                    } else {
                        quote!(#slot = ::core::option::Option::Some((__i, __arg.offset(), #value));)
                    }
                };
                let store_value = store(quote!(
                    ::core::option::Option::Some(::std::boxed::Box::<[u8]>::from(&**__v))
                ));
                let store_switch = store(quote!(::core::option::Option::None));
                let record_seen = (!many).then(|| quote!(#seen |= 1u128 << __i;));
                quote! {
                    if let ::core::option::Option::Some(__i) = #lookup {
                        let __m = &<#ety as ::winnow_args::ArgGroup>::MEMBERS[__i];
                        if __m.takes_value {
                            let __v = __arg.read_value(__input)?;
                            #conflict
                            #store_value
                        } else {
                            __arg.check_switch()?;
                            #conflict
                            #store_switch
                        }
                        #record_seen
                        #ret
                    } else
                }
            })
            .collect()
    };
    let group_long_binds = group_bind(true, quote!());
    let group_short_binds = group_bind(false, quote!());
    // In a flattened struct's `bind` the match yields `bool`, so a bound
    // member ends its arm with `true`.
    let flat_group_long_binds = group_bind(true, quote!(true));
    let flat_group_short_binds = group_bind(false, quote!(true));

    let unexpected = quote!(return ::core::result::Result::Err(__arg.unexpected()));
    let subcommands: Vec<&Field> = fields
        .iter()
        .filter(|f| matches!(f.role, Role::Subcommand))
        .collect();
    if let Some(extra) = subcommands.get(1) {
        return Err(err(
            extra.ident.span(),
            "a struct has at most one subcommand field",
        ));
    }
    let subcommand = subcommands.first();
    let track_filled = subcommand.is_some() && !positionals.is_empty();
    let filled = track_filled.then(|| quote!(__filled = true;));

    let overflow = match trailing.filter(|t| !t.hide) {
        Some(t) => {
            let display = lit_str(&t.display());
            quote! {
                return ::core::result::Result::Err(
                    __wa::Error::requires_double_dash(__word.offset, #display),
                )
            }
        }
        None => unexpected.clone(),
    };
    let overflow = match subcommand {
        Some(f) => {
            let ident = slot(&f.ident);
            let ty = subcommand_type(f);
            let ty = type_tokens(&ty);
            quote! {
                if <#ty as __wa::Subcommand>::EXTERNAL
                    && !__word.after_separator
                    && !__wa::flag_like(&__word.value)
                    && !<#ty as __wa::Subcommand>::has(&**__word.value)
                {
                    #ident = ::core::option::Option::Some(
                        <#ty as ::winnow_args::Subcommand>::parse_subcommand(
                            &**__word.value, __input, &mut (),
                        )?,
                    );
                    break;
                }
                #overflow
            }
        }
        None => overflow,
    };
    let positional_match = if positionals.is_empty() {
        quote!({ #overflow; })
    } else {
        let arms = positionals.iter().enumerate().map(|(i, f)| {
            let ident = slot(&f.ident);
            let display = lit_str(&f.display());
            let record = DeprecationDoc::record_argument(
                f.deprecation.as_ref(),
                &format!("<{}>", f.display()),
            );
            let stop = (f.double_dash() == DoubleDash::Automatic || f.stop_flags)
                .then(|| quote!(__input.stop_flags();));
            let empty = match &f.kind {
                Kind::Many(_) if f.shape == Shape::OptionalVec => quote!(#ident.is_none()),
                Kind::Many(_) => quote!(#ident.is_empty()),
                _ => quote!(true),
            };
            let separator = (f.double_dash() == DoubleDash::Automatic).then(|| {
                quote! {
                    #i if !__word.after_separator && &**__word.value == b"--" && #empty => {
                        __input.separate();
                    }
                }
            });
            // A numeric positional claims only signed words. A plain word is
            // left to the next positional, even when it looks like digits.
            let decline = f.numeric_numbers.then(|| {
                quote! {
                    if !__wa::flag_like(&__word.value)
                        && !__word.value.first().is_some_and(|__c| *__c == b'+')
                    {
                        __position += 1;
                        continue;
                    }
                }
            });
            let arm = match &f.kind {
                Kind::Optional(ty) | Kind::Required(ty) => {
                    let value = f.word_value(ty, quote!(__word), &display);
                    quote! {
                        #i => {
                            #decline
                            #record
                            #ident = ::core::option::Option::Some(#value);
                            __position += 1;
                            #filled
                            #stop
                        }
                    }
                }
                Kind::Many(ty) => {
                    let delimiter = f.delimiter.filter(|_| {
                        !(options.dont_delimit_trailing_values
                            && f.double_dash() == DoubleDash::Automatic)
                    });
                    let push = match delimiter {
                        None => f.pushing(|ident| {
                            let value = f.word_value(ty, quote!(__word), &display);
                            quote! {
                                if #ident.capacity() == 0 {
                                    #ident.reserve_exact(__input.words_left() + 1);
                                }
                                #ident.push(#value);
                            }
                        }),
                        Some(d) => f.pushing(|ident| {
                            let piece = f.word_value(ty, quote!(__piece), &display);
                            let whole = f.word_value(ty, quote!(__word), &display);
                            let whole = options.dont_delimit_trailing_values.then(|| {
                                quote! {
                                    if __word.after_separator {
                                        #ident.push(#whole);
                                    } else
                                }
                            });
                            quote! {
                                #whole {
                                    for __piece in __word.split(#d) {
                                        #ident.push(#piece);
                                    }
                                }
                            }
                        }),
                    };
                    quote! {
                        #i => {
                            #decline
                            #record
                            #push
                            #filled
                            #stop
                        }
                    }
                }
                Kind::Switch | Kind::Count(_) => {
                    unreachable!("rejected for positionals in `field`")
                }
            };
            quote!(#separator #arm)
        });
        quote! {
            loop {
                match __position {
                    #(#arms)*
                    _ => { #overflow; }
                }
                break;
            }
        }
    };
    let positional_match = match trailing {
        None => positional_match,
        Some(t) => {
            let ident = slot(&t.ident);
            let display = lit_str(&t.display());
            let store = match &t.kind {
                Kind::Many(ty) => match t.delimiter {
                    None => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__word), &display);
                        quote!(#ident.push(#value);)
                    }),
                    Some(_) if options.dont_delimit_trailing_values => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__word), &display);
                        quote!(#ident.push(#value);)
                    }),
                    Some(d) => t.pushing(|ident| {
                        let value = t.word_value(ty, quote!(__piece), &display);
                        quote!(for __piece in __word.split(#d) { #ident.push(#value); })
                    }),
                },
                Kind::Optional(ty) | Kind::Required(ty) => {
                    let value = t.word_value(ty, quote!(__word), &display);
                    quote! {
                        if #ident.is_some() { #unexpected; }
                        #ident = ::core::option::Option::Some(#value);
                    }
                }
                Kind::Switch | Kind::Count(_) => {
                    unreachable!("rejected for positionals in `field`")
                }
            };
            quote! {
                if __word.after_separator {
                    #store
                } else {
                    #positional_match
                }
            }
        }
    };
    let track_number = options.default_subcommand.is_some()
        && positionals
            .iter()
            .any(|f| f.negative_numbers || f.numeric_numbers);
    let negative_lookup =
        subcommand
            .zip(options.default_subcommand.as_ref())
            .map(|(f, default_name)| {
                let ty = subcommand_type(f);
                let ty = type_tokens(&ty);
                let default_name = lit_bytes(default_name);
                quote! {
                    ::winnow_args::__private::negative_first(
                        <#ty as ::winnow_args::Subcommand>::NEGATIVE_FIRST,
                        #default_name,
                    )
                }
            });
    let default_number = negative_lookup.as_ref().map(|lookup| {
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        quote!((#not_filled const { #lookup }))
    });
    // The same, for a default subcommand whose first positional takes a sign.
    let signed_lookup = subcommand
        .zip(options.default_subcommand.as_ref())
        .map(|(f, name)| {
            let ty = subcommand_type(f);
            let ty = type_tokens(&ty);
            let name = lit_bytes(name);
            quote! {
                ::winnow_args::__private::signed_first(
                    <#ty as ::winnow_args::Subcommand>::SIGNED_FIRST,
                    #name,
                )
            }
        });
    let default_signed = signed_lookup.as_ref().map(|lookup| {
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        quote!((#not_filled const { #lookup }))
    });
    let routes = subcommand.map(|f| {
        let ident = slot(&f.ident);
        let ty = subcommand_type(f);
        let ty = type_tokens(&ty);
        let not_filled = track_filled.then(|| quote!(!__filled &&));
        let (global_longs, global_shorts, global_plus) = arms(&Field::is_global, &|f| {
            let record = record_given(f);
            quote!(#record return ::core::result::Result::Ok(__wa::GlobalAns::Bound(true));)
        });
        let flat_globals = flattens.iter().map(|(ident, ty)| {
            let ty = type_tokens(ty);
            let slot = format_ident!("__flat_{}", ident);
            quote! {
                if <#ty as __wa::Flatten>::bind_global(&mut #slot, __arg, __input)? {
                    return ::core::result::Result::Ok(__wa::GlobalAns::Bound(true));
                }
            }
        });
        let flat_lookups = flattens.iter().map(|(ident, ty)| {
            let slot = format_ident!("__flat_{}", ident);
            quote! {
                let __found = <#ty as __wa::Flatten>::global_supplied(&#slot, __long, __short);
                if !__found.name.is_empty() {
                    return ::core::result::Result::Ok(__wa::GlobalAns::Found(__found));
                }
            }
        });
        let flat_shorts = flattens.iter().map(|(_, ty)| {
            let ty = type_tokens(ty);
            quote!(.or_else(|| <#ty as __wa::Flatten>::global_short(__c)))
        });
        let (inherit, handler) = if fields.iter().any(Field::is_global) || !flattens.is_empty() {
            let shorts = fields.iter().filter(|f| f.is_global()).flat_map(|f| {
                let takes_value = f.takes_value();
                f.shorts().into_iter().map(move |c| {
                    let c = lit_char(c);
                    quote!((#c, #takes_value))
                })
            });
            // One closure owns the `&mut` to the flattened slots: it binds
            // forwarded flags and answers rule lookups, so the two never
            // borrow a slot at once.
            let setup = quote! {
                let mut __inherit = __wa::inherit(
                    &[#(#shorts),*],
                    |__c| ::core::option::Option::<bool>::None #(#flat_shorts)*,
                    __globals,
                    |__req, __parent| {
                        match __req {
                            __wa::GlobalReq::Bind(__arg, __input) => {
                                match __arg {
                                    __wa::Arg::Long(__flag) => match __flag.name {
                                        #(#global_longs)*
                                        _ => {}
                                    },
                                    __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                                        #(#global_plus)*
                                        _ => {}
                                    },
                                    __wa::Arg::Short(__flag) => match __flag.letter {
                                        #(#global_shorts)*
                                        _ => {}
                                    },
                                    _ => {}
                                }
                                #(#flat_globals)*
                                ::core::result::Result::Ok(
                                    __wa::GlobalAns::Bound(__parent.bind(__arg, __input)?),
                                )
                            }
                            __wa::GlobalReq::Lookup(__long, __short) => {
                                #(#flat_lookups)*
                                ::core::result::Result::Ok(
                                    __wa::GlobalAns::Found(__wa::Supplied::default()),
                                )
                            }
                        }
                    },
                    __SPECS,
                    &__given,
                );
            };
            (setup, quote!(&mut __inherit))
        } else {
            (quote!(), quote!(&mut *__globals))
        };
        let help_word = (!options.disable_help_subcommand).then(|| {
            quote! {
                if &**__word.value == b"help" {
                    return ::core::result::Result::Err(
                        __wa::help_word(<Self as ::winnow_args::Args>::HELP, __input),
                    );
                }
            }
        });
        let conflicts_with = |token: TokenStream2, offset: TokenStream2| {
            let bound = fields
                .iter()
                .filter(|f| !f.is_global() && !f.keywords)
                .filter(|f| matches!(f.role, Role::Flag { .. } | Role::Positional { .. }))
                .map(|f| {
                    let given = if remembers(f) {
                        let state = state_flag(&f.ident);
                        quote!(#state.given())
                    } else {
                        f.has()
                    };
                    let flag_name = lit_str(&f.display());
                    quote! {
                        if #given {
                            return ::core::result::Result::Err(
                                __wa::Error::conflict(#offset, #token, #flag_name),
                            );
                        }
                    }
                });
            quote!(#(#bound)*)
        };
        let conflicts = options.args_conflicts_with_subcommands.then(|| {
            conflicts_with(
                quote!(::std::string::ToString::to_string(&__word.value)),
                quote!(__word.offset),
            )
        });
        let default_conflicts = |default_name: &str| {
            options.args_conflicts_with_subcommands
                .then(|| conflicts_with(lit_str(default_name), quote!(__input.offset())))
        };
        let fallback = options.default_subcommand.as_ref().map(|default_name| {
            let name = lit_bytes(default_name);
            let refused = (!input.generics.params.is_empty()).then(|| {
                quote!(const { assert!(!<#ty as __wa::Subcommand>::EXTERNAL, #DEFAULT_AND_EXTERNAL) };)
            });
            quote! {
                #refused
                let __sub = {
                    #inherit
                    *__input = __start;
                    <#ty as __wa::Subcommand>::parse_subcommand(#name, __input, #handler)?
                };
                #ident = ::core::option::Option::Some(__sub);
                break;
            }
        });
        let flag_fallback = fallback
            .as_ref()
            .filter(|_| options.default_subcommand_flags)
            .map(|fallback| {
                let conflicts = options.default_subcommand.as_deref().and_then(default_conflicts);
                match track_filled {
                    true => quote!(if __filled { #unexpected; } #conflicts #fallback),
                    false => quote!(#conflicts #fallback),
                }
            });
        // A negative or signed number read for this struct's own positional
        // stays here.
        let number_lookup = match (&negative_lookup, &signed_lookup) {
            (Some(negative), Some(signed)) => quote!(const { #negative || #signed }),
            (Some(negative), None) => quote!(const { #negative }),
            (None, Some(signed)) => quote!(const { #signed }),
            (None, None) => quote!(false),
        };
        let route_fallback =
            if track_number && (negative_lookup.is_some() || signed_lookup.is_some()) {
                quote! {
                    if !__number || #number_lookup {
                        #fallback
                    }
                }
            } else {
                quote!(#fallback)
            };
        let named = quote! {
            if <#ty as __wa::Subcommand>::has(&**__word.value) {
                #conflicts
                let __sub = {
                    #inherit
                    <#ty as __wa::Subcommand>::parse_subcommand(
                        &**__word.value, __input, #handler,
                    )?
                };
                #ident = ::core::option::Option::Some(__sub);
                break;
            }
        };
        let route = if options.subcommand_precedence_over_arg {
            quote! {
                if !__word.after_separator {
                    #named
                    if #not_filled true {
                        #help_word
                        #route_fallback
                    }
                }
            }
        } else {
            quote! {
                if #not_filled !__word.after_separator {
                    #named
                    #help_word
                    #route_fallback
                }
            }
        };
        let on_empty = options
            .default_subcommand
            .as_ref()
            .filter(|_| options.default_subcommand_on_empty)
            .map(|default_name| {
                let conflicts = default_conflicts(default_name);
                let name = lit_bytes(default_name);
                let no_positional = track_filled.then(|| quote!(&&!__filled));
                quote! {
                    if #ident.is_none()
                        #no_positional
                        && __input.mode() != ::winnow_args::stream::Mode::Stopped
                    {
                        #conflicts
                        let __sub = {
                            #inherit
                            <#ty as __wa::Subcommand>::parse_subcommand(#name, __input, #handler)?
                        };
                        #ident = ::core::option::Option::Some(__sub);
                    }
                }
            });
        (route, flag_fallback, on_empty)
    });
    let (route, flag_fallback, on_empty) = match routes {
        Some((route, flag_fallback, on_empty)) => (Some(route), flag_fallback, on_empty),
        None => (None, None, None),
    };

    let restart = options.restart_token.map(|token| {
        let token = lit_bytes(&token);
        let clears = fields.iter().filter(|f| f.is_positional()).map(|f| {
            let slot = slot(&f.ident);
            match f.kind {
                Kind::Many(_) => f.clear(),
                _ => quote!(#slot = ::core::option::Option::None;),
            }
        });
        let position = (!positionals.is_empty()).then(|| quote!(__position = 0;));
        let filled_flag = track_filled.then(|| quote!(__filled = false;));
        quote! {
            if &**__word.value == #token {
                #(#clears)*
                #position
                #filled_flag
                __input.resume_flags();
                continue;
            }
        }
    });
    let sequence_word = sequence_tokens.as_ref().map(|ty| {
        quote! {
            if let ::core::option::Option::Some(__item) =
                <#ty as ::winnow_args::Occurrence>::from_word(&__word)?
            {
                __sequence.push(__item);
                continue;
            }
        }
    });
    let word_arm = quote! {
        __wa::Arg::Word(__word) => {
            #restart
            #route
            #sequence_word
            #positional_match
        }
    };
    let separator_arm = if preserving.is_empty() {
        quote!(__wa::Arg::Separator { .. } => {})
    } else {
        quote! {
            __wa::Arg::Separator { offset: __offset } => {
                if matches!(__position, #(#preserving)|*) {
                    __input.resume_flags();
                    let __word = __wa::Word {
                        value: __wa::BStr::new(b"--"),
                        offset: __offset,
                        after_separator: false,
                    };
                    #positional_match
                }
            }
        }
    };
    let position = (!positionals.is_empty()).then(|| quote!(let mut __position: usize = 0;));
    let filled_slot = track_filled.then(|| quote!(let mut __filled = false;));

    let opted: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.negative_numbers)
        .map(|(i, _)| i)
        .collect();
    let signed_opted: Vec<usize> = positionals
        .iter()
        .enumerate()
        .filter(|(_, f)| f.numeric_numbers)
        .map(|(i, _)| i)
        .collect();
    let (unknown_slot, unknown_build) = match &unknown {
        Some((ident, ty)) => {
            let ty = type_tokens(ty);
            (
                quote!(let mut __unknown: ::std::vec::Vec<#ty> = ::std::vec::Vec::new();),
                quote!(#ident: __unknown,),
            )
        }
        None => (quote!(), quote!()),
    };
    let (sequence_slot, sequence_arg, sequence_build) =
        match sequence.as_ref().zip(sequence_tokens.as_ref()) {
            Some(((ident, _), ty)) => (
                quote! {
                    let mut __sequence: ::std::vec::Vec<#ty> =
                        ::std::vec::Vec::with_capacity(__input.words_left());
                },
                quote! {
                    if let ::core::option::Option::Some(__item) =
                        <#ty as ::winnow_args::Occurrence>::from_arg(&__arg, __input)?
                    {
                        __sequence.push(__item);
                    } else
                },
                quote!(#ident: __sequence,),
            ),
            None => (quote!(), quote!(), quote!()),
        };
    let bundle_start = sequence_tokens.as_ref().map(|_| {
        quote! {
            let __bundle_word = __input.front();
            let __bundle_start = __input.mode() == ::winnow_args::stream::Mode::Word;
            let __bundle_at = __sequence.len();
        }
    });
    let bundle_end = sequence_tokens.as_ref().map(|ty| {
        quote! {
            if <#ty as ::winnow_args::Occurrence>::BUNDLES
                && __bundle_start
                && matches!(__arg, __wa::Arg::Short(__flag) if !__flag.plus)
                && __input.mode() == ::winnow_args::stream::Mode::Bundle
            {
                let __word = __wa::Word {
                    value: __wa::BStr::new(__bundle_word),
                    offset: __arg.offset(),
                    after_separator: false,
                };
                if let ::core::option::Option::Some(__bundle) =
                    <#ty as ::winnow_args::Occurrence>::from_bundle(&__word)?
                {
                    __sequence.insert(__bundle_at, __bundle);
                }
            }
        }
    });
    let flat_slot = |ident: &Ident| format_ident!("__flat_{}", ident);
    let flatten_slots = flattens.iter().map(|(ident, ty)| {
        let slot = flat_slot(ident);
        let guard = quote::quote_spanned! {ty.span()=>
            const _: fn() = ::winnow_args::__private::no_unknown_env::<#ty>;
        };
        quote! {
            #guard
            let mut #slot = <<#ty as __wa::Flatten>::Slots as ::core::default::Default>::default();
        }
    });
    let flatten_arg: TokenStream2 = flattens
        .iter()
        .map(|(ident, ty)| {
            let slot = flat_slot(ident);
            quote!(if <#ty as __wa::Flatten>::bind(&mut #slot, &__arg, __input)? {} else)
        })
        .collect();
    let flatten_build = flattens.iter().map(|(ident, ty)| {
        let slot = flat_slot(ident);
        quote!(#ident: <#ty as __wa::Flatten>::finish(#slot, __input, __globals)?,)
    });
    let flatten_shorts: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| {
            quote! {
                __c if <#ty as __wa::Flatten>::short(__c).is_some() => {
                    <#ty as __wa::Flatten>::short(__c)
                }
            }
        })
        .collect();
    let flatten_longs: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| quote!(|| <#ty as __wa::Flatten>::is_long(__name)))
        .collect();
    let own_shorts: Vec<TokenStream2> = fields
        .iter()
        .filter_map(|f| {
            let letters = f.short_pattern()?;
            let takes_value = f.takes_value();
            Some(quote!(#letters => ::core::option::Option::Some(#takes_value),))
        })
        .collect();
    let own_longs: Vec<String> = fields
        .iter()
        .filter(|f| !f.two_dashes)
        .flat_map(|f| spellings(f).into_iter().map(str::to_owned))
        .collect();
    let prefixes: Vec<u8> = fields
        .iter()
        .filter(|f| f.prefix)
        .filter_map(|f| f.short().map(|c| c as u8))
        .collect();
    let flatten_prefixes = flattens.iter().map(|(_, ty)| {
        quote!(&& !__name.first().is_some_and(|__c| <#ty as __wa::Flatten>::is_prefix(*__c)))
    });
    let lexer = if options.plus_options {
        quote!(__wa::arg_plus)
    } else {
        quote!(__wa::arg)
    };
    if !options.plus_options
        && let Some(f) = fields.iter().find(|f| f.plus.is_some())
    {
        return Err(err(
            f.ident.span(),
            "`plus` needs `#[arg(plus_options)]` on the struct",
        ));
    }
    let plus_unknown = match &flag_fallback {
        Some(fallback) => quote!(#fallback),
        None => quote!(#unexpected;),
    };
    let plus_match = options.plus_options.then(|| {
        quote! {
            __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                #(#plus_arms)*
                _ => #sequence_arg #flatten_arg if !__globals.bind(&__arg, __input)? { #plus_unknown }
            },
        }
    });
    let own = (!opted.is_empty()).then(|| quote!(matches!(__position, #(#opted)|*)));
    let own_signed =
        (!signed_opted.is_empty()).then(|| quote!(matches!(__position, #(#signed_opted)|*)));
    let use_signed = match (&own_signed, &default_signed) {
        (Some(own), Some(child)) => quote!(#own || #child),
        (Some(own), None) => quote!(#own),
        (None, Some(child)) => quote!(#child),
        (None, None) => quote!(false),
    };
    let opts: Vec<TokenStream2> = own
        .into_iter()
        .chain(default_number)
        .chain(default_signed)
        .chain(own_signed)
        .collect();
    let lex = if opts.is_empty() {
        quote!(#lexer(__input)?)
    } else {
        // Unless it spells a declared short exactly (`-0` for fd's
        // `--print0`): this struct's, a flattened one's or an ancestor's
        // global. A declared `+` digit short wins the same way.
        let digits: Vec<TokenStream2> = fields
            .iter()
            .filter_map(|f| f.short().filter(char::is_ascii_digit))
            .map(lit_char)
            .collect();
        let plus_digits: Vec<TokenStream2> = fields
            .iter()
            .filter_map(|f| f.plus.filter(char::is_ascii_digit))
            .map(lit_char)
            .collect();
        let own_digit = (!digits.is_empty()).then(|| quote!(matches!(__digit, #(#digits)|*) ||));
        let own_plus_digit =
            (!plus_digits.is_empty()).then(|| quote!(matches!(__digit, #(#plus_digits)|*) ||));
        let flattened = flattens
            .iter()
            .map(|(_, ty)| quote!(<#ty as __wa::Flatten>::short(__digit).is_some() ||));
        // `__number`: the word was read as a number here, not routed to a
        // default subcommand.
        let found = track_number.then(|| quote!(__number = true;));
        quote! {
            match (#(#opts)||*)
                && !__wa::digit_short(__input.front()).is_some_and(|__digit| {
                    #own_digit #(#flattened)* __globals.short(__digit).is_some()
                })
                && (!(#use_signed)
                    || !__wa::plus_short(__input.front()).is_some_and(|__digit| {
                        #own_plus_digit false
                    }))
            {
                true => match (if #use_signed {
                    __wa::signed_number(__input)
                } else {
                    __wa::number(__input)
                }) {
                    ::core::result::Result::Ok(__word) => {
                        #found
                        __wa::Arg::Word(__word)
                    }
                    ::core::result::Result::Err(_) => #lexer(__input)?,
                },
                false => #lexer(__input)?,
            }
        }
    };
    let start = options
        .default_subcommand
        .is_some()
        .then(|| quote!(let __start = *__input;));
    let number_slot = track_number.then(|| quote!(let mut __number = false;));
    let help_on_empty = options.arg_required_else_help.then(|| {
        quote! {
            if __input.is_empty() {
                return ::core::result::Result::Err(
                    __wa::Error::bare_help(<Self as ::winnow_args::Args>::HELP),
                );
            }
        }
    });
    if options.default_subcommand.is_some() && subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand` needs an `#[arg(subcommand)]` field",
        ));
    }
    if options.default_subcommand_flags && options.default_subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_flags` needs `default_subcommand`",
        ));
    }
    if options.default_subcommand_on_empty && options.default_subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_on_empty` needs `default_subcommand`",
        ));
    }
    if options.default_subcommand_on_empty && options.arg_required_else_help {
        return Err(err(
            input.ident.span(),
            "an empty command line either asks for help or runs the default subcommand, not both",
        ));
    }
    if options.default_subcommand_help && options.default_subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_help` needs `default_subcommand`",
        ));
    }
    if options.flatten_help && subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`flatten_help` needs an `#[arg(subcommand)]` field",
        ));
    }
    if options.dont_delimit_trailing_values
        && !fields
            .iter()
            .any(|f| f.is_positional() && f.delimiter.is_some())
    {
        return Err(err(
            input.ident.span(),
            "`dont_delimit_trailing_values` needs a positional with a `delimiter`",
        ));
    }
    for (set, option_name) in [
        (options.subcommand_negates_reqs, "subcommand_negates_reqs"),
        (
            options.args_conflicts_with_subcommands,
            "args_conflicts_with_subcommands",
        ),
        (
            options.subcommand_precedence_over_arg,
            "subcommand_precedence_over_arg",
        ),
    ] {
        if set && subcommand.is_none() {
            return Err(err(
                input.ident.span(),
                format!("`{option_name}` needs an `#[arg(subcommand)]` field"),
            ));
        }
    }
    if options.subcommand_negates_reqs
        && let Some(f) = fields.iter().find(|f| {
            matches!(f.kind, Kind::Required(_))
                && !matches!(f.role, Role::Subcommand)
                && !f.keywords
                && f.defaults.is_empty()
                && f.default_fn.is_none()
                && f.default_from.is_none()
        })
    {
        return Err(err(
            f.ident.span(),
            "with `subcommand_negates_reqs` a required field is an `Option` marked `required`, so a subcommand can leave it unset",
        ));
    }
    if options.multicall && subcommand.is_none() {
        return Err(err(
            input.ident.span(),
            "`multicall` needs an `#[arg(subcommand)]` field",
        ));
    }
    if options.default_subcommand_flags
        && (options.unknown_flags_value || unknown.is_some() || sequence_unknown)
    {
        return Err(err(
            input.ident.span(),
            "`default_subcommand_flags` hands an unknown flag to the default subcommand: \
             this struct cannot keep unknown flags too",
        ));
    }
    let declares_long =
        |long_name: &str| fields.iter().any(|f| f.every_long().contains(&long_name));
    let declares_short = |c: char| fields.iter().any(|f| f.shorts().contains(&c));
    let help = quote!(<Self as ::winnow_args::Args>::HELP);
    let long_page = !options.brief_help;
    let help_long = (!options.disable_help_flag && !declares_long("help")).then(
        || quote!(b"help" => return ::core::result::Result::Err(__wa::Error::help(#help, #long_page)),),
    );
    let help_short = (!options.disable_help_flag
        && !options.disable_help_short
        && !declares_short('h'))
    .then(|| quote!('h' => return ::core::result::Result::Err(__wa::Error::help(#help, false)),));
    if options.long_version.is_some() && options.version.is_none() {
        return Err(err(input.ident.span(), "`long_version` needs `version`"));
    }
    let with_version = options.version.is_some() && !options.disable_version_flag;
    let version_long = (with_version && !declares_long("version")).then(
        || quote!(b"version" => return ::core::result::Result::Err(__wa::Error::long_version(#help)),),
    );
    let version_short = (with_version && !declares_short('V'))
        .then(|| quote!('V' => return ::core::result::Result::Err(__wa::Error::version(#help)),));
    let help_flag = help_long.is_some();
    let help_short_flag = help_short.is_some();
    let version_short_flag = version_short.is_some();
    let late = !flattens.is_empty() || sequence.is_some();
    let late_if = |on: bool, test: TokenStream2, error_tokens: TokenStream2| {
        (late && on)
            .then(|| quote!(if #test { return ::core::result::Result::Err(#error_tokens); } else))
    };
    let late_long: TokenStream2 = [
        late_if(
            help_long.is_some(),
            quote!(__flag.name == b"help"),
            quote!(__wa::Error::help(#help, true)),
        ),
        late_if(
            version_long.is_some(),
            quote!(__flag.name == b"version"),
            quote!(__wa::Error::long_version(#help)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let late_short: TokenStream2 = [
        late_if(
            help_short.is_some(),
            quote!(__flag.letter == 'h'),
            quote!(__wa::Error::help(#help, false)),
        ),
        late_if(
            version_short.is_some(),
            quote!(__flag.letter == 'V'),
            quote!(__wa::Error::version(#help)),
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let keep = |arm: Option<TokenStream2>| arm.filter(|_| !late);
    let (help_long, help_short) = (keep(help_long), keep(help_short));
    let (version_long, version_short) = (keep(version_long), keep(version_short));

    let (lenient_bundle, save_token, unknown_flag_tokens) = if options.unknown_flags_value
        || unknown.is_some()
        || sequence_unknown
    {
        let next = (!positionals.is_empty() || trailing.is_some()).then(|| quote!(continue;));
        let (sink, sink_next) = match (
            &unknown,
            sequence_tokens.as_ref().filter(|_| sequence_unknown),
        ) {
            (_, Some(ty)) => (
                quote! {
                    match <#ty as ::winnow_args::Occurrence>::from_unknown(&__word)? {
                        ::core::option::Option::Some(__item) => __sequence.push(__item),
                        ::core::option::Option::None => {
                            return ::core::result::Result::Err(__wa::Error::unknown_flag(
                                __word.offset,
                                ::std::string::String::from_utf8_lossy(&__word.value),
                            ));
                        }
                    }
                },
                quote!(continue;),
            ),
            (Some((_, ty)), None) => {
                let ty = type_tokens(ty);
                (
                    quote!(__unknown.push(__word.convert::<#ty>("<UNKNOWN>")?);),
                    quote!(continue;),
                )
            }
            (None, None) => (
                quote! {
                    let __arg = __wa::Arg::Word(__word);
                    #positional_match
                },
                quote!(#next),
            ),
        };
        let theirs = match sequence_tokens.as_ref() {
            Some(ty) => quote! {
                __c => match <#ty as ::winnow_args::Occurrence>::short(__c) {
                    ::core::option::Option::None => __globals.short(__c),
                    __known => __known,
                },
            },
            None => quote!(_ => __globals.short(__c),),
        };
        let builtin = help_short_flag
            .then(|| quote!('h' => ::core::option::Option::Some(false),))
            .into_iter()
            .chain(version_short_flag.then(|| quote!('V' => ::core::option::Option::Some(false),)));
        (
            quote! {
                if let ::core::option::Option::Some(__word) = __wa::unknown_bundle(__input, |__c| match __c {
                    #(#own_shorts)*
                    #(#builtin)*
                    #(#flatten_shorts)*
                    #theirs
                }) {
                    #sink
                    #sink_next
                }
            },
            quote!(let __token = __input.front();),
            quote! {
                let __word = __wa::Word {
                    value: __wa::BStr::new(__token),
                    offset: __flag.offset,
                    after_separator: false,
                };
                #sink
            },
        )
    } else {
        let unknown_flag_tokens = match &flag_fallback {
            Some(fallback) => quote!(#fallback),
            None => quote!(#unexpected;),
        };
        (quote!(), quote!(), unknown_flag_tokens)
    };
    let mut names = Vec::new();
    if options.long_only {
        names.clone_from(&own_longs);
        names.extend(help_long.is_some().then(|| "help".to_owned()));
        names.extend(version_long.is_some().then(|| "version".to_owned()));
    }
    let long_only_lex =
        options.long_only && (!names.is_empty() || sequence_ty.is_some() || !flattens.is_empty());
    let lex = if long_only_lex {
        let own_names = matches_name(&names);
        let (their_names, their_prefixes) = match sequence_tokens.as_ref() {
            Some(ty) => (
                quote!(|| <#ty as ::winnow_args::Occurrence>::is_long(__name)),
                quote! {
                    && !__name.first().is_some_and(|__c| {
                        <#ty as ::winnow_args::Occurrence>::PREFIXES.contains(__c)
                    })
                },
            ),
            None => (quote!(), quote!()),
        };
        let not_prefixed = (!prefixes.is_empty()).then(|| {
            let prefixes = prefixes.iter().copied();
            quote!(!matches!(__name.first(), ::core::option::Option::Some(#(#prefixes)|*)) &&)
        });
        quote! {
            match __wa::long_only(__input, |__name| {
                #not_prefixed (#own_names #their_names #(#flatten_longs)*) #their_prefixes #(#flatten_prefixes)*
            }) {
                ::core::option::Option::Some(__arg) => __arg,
                ::core::option::Option::None => {
                    #lenient_bundle
                    #lex
                }
            }
        }
    } else {
        lex
    };
    let lenient_bundle = if long_only_lex {
        quote!()
    } else {
        lenient_bundle
    };

    let help_version = match &options.version {
        Some(v) if with_version => quote!(::core::option::Option::Some(#v)),
        _ => quote!(::core::option::Option::None),
    };
    let help_long_version = match &options.long_version {
        Some(v) if with_version => quote!(::core::option::Option::Some(#v)),
        _ => quote!(::core::option::Option::None),
    };
    let help_items = in_help_order(&fields)
        .into_iter()
        .filter(|f| !matches!(f.role, Role::Subcommand) && f.arg_group.is_none())
        .map(|f| f.help_item());
    let (help_subcommands, subcommand_required, help_external) = match subcommand {
        Some(f) => {
            let ty = subcommand_type(f);
            let ty = type_tokens(&ty);
            (
                quote!(<#ty as ::winnow_args::Args>::HELP.subcommands),
                matches!(f.kind, Kind::Required(_)),
                quote!(<#ty as ::winnow_args::Args>::HELP.external_subcommands),
            )
        }
        None => (quote!(&[]), false, quote!(false)),
    };
    let env_fallbacks: Vec<TokenStream2> = fields
        .iter()
        .map(|f| f.fallback(true, rules.is_displaced(&fields, f)))
        .collect();
    let default_fallbacks: Vec<TokenStream2> = fields
        .iter()
        .map(|f| f.fallback(false, rules.is_displaced(&fields, f)))
        .collect();
    let exclusive_tokens = rules.exclusive(&fields, &options.groups, &flattens);
    let supplied = rules.supplied(&fields);
    let default_ifs = rules.default_ifs(&fields);
    let default_froms = default_froms(&fields, &rules, !input.generics.params.is_empty())?;
    let negated_reqs = options
        .subcommand_negates_reqs
        .then(|| subcommand.map(|f| slot(&f.ident)))
        .flatten()
        .map(|ident| quote!(#ident.is_none()));
    let required = rules.required(&fields, &options.groups, &flattens, negated_reqs.as_ref());
    let build = fields.iter().map(|f| {
        let ident = &f.ident;
        let slot = slot(ident);
        if let Some(ety) = &f.arg_group {
            let ety = type_tokens(ety);
            let build_one = quote! {
                {
                    let __w: ::core::option::Option<&[u8]> = __v.as_deref();
                    <#ety as ::winnow_args::ArgGroup>::from_member(__i, __w).map_err(|__e| {
                        __wa::Error::invalid_value(
                            __o,
                            <#ety as ::winnow_args::ArgGroup>::MEMBERS[__i].display,
                            __w.unwrap_or(b""),
                            __e,
                        )
                    })?
                }
            };
            return match &f.kind {
                Kind::Many(_) => quote! {
                    #ident: #slot
                        .into_iter()
                        .map(|(__i, __o, __v)| -> ::core::result::Result<_, __wa::Error> {
                            ::core::result::Result::Ok(#build_one)
                        })
                        .collect::<::core::result::Result<::std::vec::Vec<_>, _>>()?
                },
                Kind::Required(_) => {
                    quote! {
                        #ident: match #slot {
                            ::core::option::Option::Some((__i, __o, __v)) => #build_one,
                            ::core::option::Option::None => {
                                return ::core::result::Result::Err(
                                    __wa::Error::missing_one_of(
                                        __input.offset(),
                                        <#ety as ::winnow_args::ArgGroup>::NAME,
                                        <#ety as ::winnow_args::ArgGroup>::DISPLAYS,
                                    ),
                                );
                            }
                        }
                    }
                }
                _ => quote! {
                    #ident: match #slot {
                        ::core::option::Option::Some((__i, __o, __v)) => {
                            ::core::option::Option::Some(#build_one)
                        }
                        ::core::option::Option::None => ::core::option::Option::None,
                    }
                },
            };
        }
        match &f.kind {
            Kind::Required(ty) if f.keywords => {
                let display = lit_str(&f.display());
                let ty = type_tokens(ty);
                quote!(#ident: __wa::keywords::<#ty>(&#slot, #display, __input.offset())?)
            }
            Kind::Switch if f.negate.is_some() => quote!(#ident: #slot.unwrap_or(false)),
            Kind::Switch | Kind::Count(_) | Kind::Optional(_) | Kind::Many(_) => {
                quote!(#ident: #slot)
            }
            Kind::Required(_) => {
                let display = lit_str(&f.display());
                let error = match f.role {
                    Role::Positional { .. } => {
                        quote!(__wa::Error::missing_argument(__input.offset(), #display))
                    }
                    Role::Flag { .. } => {
                        quote!(__wa::Error::missing_required(__input.offset(), #display))
                    }
                    Role::Subcommand => quote!(__wa::Error::missing_subcommand(__input.offset())),
                };
                quote! {
                    #ident: match #slot {
                        ::core::option::Option::Some(v) => v,
                        ::core::option::Option::None => {
                            return ::core::result::Result::Err(#error);
                        }
                    }
                }
            }
        }
    });
    let build: Vec<TokenStream2> = build.collect();
    let field_reads: Vec<TokenStream2> = fields
        .iter()
        .map(|f| &f.ident)
        .chain(skipped.iter().copied())
        .chain(sequence.iter().chain(&unknown).map(|(ident, _)| ident))
        .chain(flattens.iter().map(|(ident, _)| ident))
        .map(|ident| quote!(let _ = &__built.#ident;))
        .collect();
    let flatten_build: Vec<TokenStream2> = flatten_build.collect();

    let flattenable = positionals.is_empty()
        && trailing.is_none()
        && subcommand.is_none()
        && sequence.is_none()
        && unknown.is_none()
        && !options.unknown_flags_value
        && input.generics.params.is_empty()
        && !fields.iter().any(|f| f.keywords);
    let flatten_impl = flattenable.then(|| {
        let no_unknown_env_impl = unknown_env_field.is_none().then(|| {
            quote! {
                #[automatically_derived]
                impl ::winnow_args::__private::NoUnknownEnv for #name {}
            }
        });
        let vis = &input.vis;
        let slots_name = format_ident!("__{}WinnowArgsSlots", name);
        let nested: Vec<(Ident, TokenStream2)> = flattens
            .iter()
            .map(|(ident, ty)| (flat_slot(ident), type_tokens(ty)))
            .collect();
        let decls = slot_parts.iter().map(|(ident, ty, _)| quote!(#ident: #ty,));
        let inits = slot_parts.iter().map(|(ident, _, init)| quote!(#ident: #init,));
        let all: Vec<&Ident> = slot_parts
            .iter()
            .map(|(ident, _, _)| ident)
            .chain(nested.iter().map(|(n, _)| n))
            .collect();
        let names: Vec<TokenStream2> = all.iter().map(|ident| quote!(#ident,)).collect();
        let mutable: Vec<TokenStream2> = all.iter().map(|ident| quote!(mut #ident,)).collect();
        let nested_decls = nested
            .iter()
            .map(|(n, ty)| quote!(#n: <#ty as ::winnow_args::__private::Flatten>::Slots,));
        let nested_inits = nested
            .iter()
            .map(|(n, _)| quote!(#n: ::core::default::Default::default(),));
        let (bind_long, bind_short, bind_plus) = arms(&|_| true, &|_| quote!(true));
        let (global_long, global_short, global_plus) =
            arms(&Field::is_global, &|_| quote!(true));
        let global_nested: TokenStream2 = nested
            .iter()
            .map(|(n, ty)| {
                quote!(if <#ty as __wa::Flatten>::bind_global(&mut #n, &__arg, __input)? { true } else)
            })
            .collect();
        let global_letters = fields.iter().filter(|f| f.is_global()).filter_map(|f| {
            let letters = f.short_pattern()?;
            let takes_value = f.takes_value();
            Some(quote!(#letters => ::core::option::Option::Some(#takes_value),))
        });
        let nested_global_letters = nested
            .iter()
            .map(|(_, ty)| quote!(.or_else(|| <#ty as __wa::Flatten>::global_short(__c))));
        let bind_nested: TokenStream2 = nested
            .iter()
            .map(|(n, ty)| {
                quote!(if <#ty as __wa::Flatten>::bind(&mut #n, &__arg, __input)? { true } else)
            })
            .collect();
        let plus = if options.plus_options {
            quote! {
                __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                    #(#bind_plus)*
                    _ => #bind_nested { false }
                },
            }
        } else {
            quote!(__wa::Arg::Short(__flag) if __flag.plus => #bind_nested { false },)
        };
        let own_longs_match = matches_name(&own_longs);
        let own_prefixes = if prefixes.is_empty() {
            quote!(false)
        } else {
            let prefixes = prefixes.iter().copied();
            quote!(matches!(__c, #(#prefixes)|*))
        };
        let nested_prefixes = nested
            .iter()
            .map(|(_, ty)| quote!(|| <#ty as __wa::Flatten>::is_prefix(__c)));
        let supplied_method = flatten_supplied(&fields, &flattens, &slots_name, &rules, false);
        let global_supplied_method = (has_globals || !flattens.is_empty())
            .then(|| flatten_supplied(&fields, &flattens, &slots_name, &rules, true));
        quote! {
            #[doc(hidden)]
            #[allow(non_camel_case_types)]
            #[allow(clippy::all, clippy::pedantic, clippy::nursery, clippy::restriction)]
            #vis struct #slots_name {
                #(#decls)*
                #(#nested_decls)*
            }

            #[automatically_derived]
            impl ::core::default::Default for #slots_name {
                fn default() -> Self {
                    Self {
                        #(#inits)*
                        #(#nested_inits)*
                    }
                }
            }

            #[allow(
                unused_mut,
                unused_variables,
                unreachable_code,
                clippy::all,
                clippy::pedantic,
                clippy::nursery,
                clippy::restriction
            )]
            #no_unknown_env_impl

            #[automatically_derived]
            impl ::winnow_args::__private::Flatten for #name {
                type Slots = #slots_name;

                #supplied_method
                #global_supplied_method

                fn bind<'__i>(
                    __slots: &mut #slots_name,
                    __arg: &::winnow_args::Arg<'__i>,
                    __input: &mut ::winnow_args::Argv<'__i>,
                ) -> ::core::result::Result<bool, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let __arg = *__arg;
                    let #slots_name { #(#mutable)* } = ::core::mem::take(__slots);
                    let __bound = match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#bind_long)*
                            _ => #(#flat_group_long_binds)* #bind_nested { false }
                        },
                        #plus
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#bind_short)*
                            _ => #(#flat_group_short_binds)* #bind_nested { false }
                        },
                        _ => false,
                    };
                    *__slots = #slots_name { #(#names)* };
                    ::core::result::Result::Ok(__bound)
                }

                fn short(__c: char) -> ::core::option::Option<bool> {
                    use ::winnow_args::__private as __wa;
                    match __c {
                        #(#own_shorts)*
                        #(#flatten_shorts)*
                        _ => ::core::option::Option::None,
                    }
                }

                fn bind_global<'__i>(
                    __slots: &mut #slots_name,
                    __arg: &::winnow_args::Arg<'__i>,
                    __input: &mut ::winnow_args::Argv<'__i>,
                ) -> ::core::result::Result<bool, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let __arg = *__arg;
                    let #slots_name { #(#mutable)* } = ::core::mem::take(__slots);
                    let __bound = match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#global_long)*
                            _ => #global_nested { false }
                        },
                        __wa::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                            #(#global_plus)*
                            _ => #global_nested { false }
                        },
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#global_short)*
                            _ => #global_nested { false }
                        },
                        _ => false,
                    };
                    *__slots = #slots_name { #(#names)* };
                    ::core::result::Result::Ok(__bound)
                }

                fn global_short(__c: char) -> ::core::option::Option<bool> {
                    use ::winnow_args::__private as __wa;
                    let __own = match __c {
                        #(#global_letters)*
                        _ => ::core::option::Option::None,
                    };
                    __own #(#nested_global_letters)*
                }

                fn is_prefix(__c: u8) -> bool {
                    use ::winnow_args::__private as __wa;
                    #own_prefixes #(#nested_prefixes)*
                }

                fn is_long(__name: &[u8]) -> bool {
                    use ::winnow_args::__private as __wa;
                    #own_longs_match #(#flatten_longs)*
                }

                fn finish(
                    __slots: #slots_name,
                    __input: &::winnow_args::Argv<'_>,
                    __globals: &mut dyn ::winnow_args::Globals,
                ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                    use ::winnow_args::__private as __wa;
                    let #slots_name { #(#mutable)* } = __slots;
                    #(#env_fallbacks)*
                    #exclusive_tokens
                    #supplied
                    #default_ifs
                    #(#default_fallbacks)*
                    #default_froms
                    #required
                    let __built = Self {
                        #(#build,)*
                        #(#skipped: ::core::default::Default::default(),)*
                        #(#flatten_build)*
                    };
                    #(#field_reads)*
                    #validate
                    ::core::result::Result::Ok(__built)
                }
            }
        }
    });
    let own_items = quote!(&[#(#help_items),*]);
    let plus_needed = sequence_tokens.as_ref().filter(|_| !options.plus_options).map(|ty| {
        quote! {
            const _: () = assert!(
                !<#ty as ::winnow_args::Occurrence>::PLUS,
                "the sequence enum has a `plus` variant: `+x` is read only with `#[arg(plus_options)]` on this struct",
            );
        }
    });
    let positional_clash = sequence_tokens
        .as_ref()
        .filter(|_| !positionals.is_empty() || trailing.is_some())
        .map(|ty| {
            quote! {
                const _: () = assert!(
                    !<#ty as ::winnow_args::Occurrence>::POSITIONAL,
                    "the sequence enum has a positional variant, which takes every word: this struct's positionals would never be filled",
                );
            }
        });
    let more: Vec<TokenStream2> = flattens
        .iter()
        .map(|(_, ty)| quote!(<#ty as ::winnow_args::Args>::HELP.items))
        .chain(
            sequence_tokens
                .iter()
                .map(|ty| quote!(<#ty as ::winnow_args::Occurrence>::ITEMS)),
        )
        .chain(fields.iter().filter_map(|f| {
            f.arg_group.as_ref().map(|ety| {
                let ety = type_tokens(ety);
                quote!(<#ety as ::winnow_args::ArgGroup>::ITEMS)
            })
        }))
        .collect();
    let items = if more.is_empty() {
        own_items
    } else {
        quote!({
            const __OWN: &[::winnow_args::help::Item] = #own_items;
            const _: () = assert!(
                !::winnow_args::help::items_clash(&[__OWN, #(#more),*]),
                "a flattened struct, the sequence enum or an `arg_group` member declares a flag that this struct, or another of them, also declares",
            );
            #positional_clash
            #plus_needed
            const __N: usize = __OWN.len() #(+ #more.len())*;
            const __ALL: [::winnow_args::help::Item; __N] = ::winnow_args::__private::concat_items::<__N>(
                &[__OWN, #(#more),*],
            );
            &__ALL
        })
    };
    let help_default = opt_str(options.default_subcommand.as_deref());
    let help_examples = options.examples.iter().map(|[code, header, help]| {
        let (header, help) = (text(header), text(help));
        quote!(::winnow_args::help::Example { code: #code, header: #header, help: #help })
    });
    let help_examples: Vec<TokenStream2> = help_examples.collect();
    let own_headings = options.headings.iter().map(|(title, help)| {
        let help = text(help);
        quote!(::winnow_args::help::Heading { title: #title, help: #help })
    });
    let own_headings = quote!(&[#(#own_headings),*]);
    let help_env_vars: Vec<TokenStream2> = options
        .env_vars
        .iter()
        .map(|env| {
            // The name and the choices are not prose: `env_var!` finds and
            // checks a variable by them, with or without `help-text`.
            let name = &env.name;
            let help = text(&env.help);
            let long_help = text(&env.long_help);
            let default_note = text(&env.default_note);
            let deprecated = match &env.deprecated {
                None => quote!(::core::option::Option::None),
                Some((message, warn_at, remove_at)) => {
                    let message = text(message);
                    let warn_at = opt_str(warn_at.as_deref());
                    let remove_at = opt_str(remove_at.as_deref());
                    quote! {
                        ::core::option::Option::Some({
                            const __DEPRECATION: ::winnow_args::warn::Deprecation =
                                ::winnow_args::warn::Deprecation::new(#message, #warn_at, #remove_at);
                            &__DEPRECATION
                        })
                    }
                }
            };
            let hide = env.hide;
            let in_short_help = env.in_short_help;
            let choices = env.choices.iter().map(|c| lit_str(c));
            let choice_help: Vec<TokenStream2> = env.choice_help.iter().map(|h| text(h)).collect();
            let hide_choices = env.hide_choices;
            quote! {
                ::winnow_args::help::EnvVar {
                    name: #name,
                    help: #help,
                    long_help: #long_help,
                    default_note: #default_note,
                    deprecated: #deprecated,
                    hide: #hide,
                    in_short_help: #in_short_help,
                    choices: &[#(#choices),*],
                    choice_help: &[#(#choice_help),*],
                    hide_choices: #hide_choices,
                }
            }
        })
        .collect();
    let help_env_vars = with_flattened(
        quote!(&[#(#help_env_vars),*]),
        &flattens,
        quote!(env_vars),
        quote!(::winnow_args::help::EnvVar),
        quote!(concat_env_vars),
    );
    let help_unknown_env = match &options.unknown_env {
        Some((prefix, check)) => {
            let prefix = lit_str(prefix);
            // A closure becomes a `fn` only where the type is stated.
            let check = match check {
                Some(check) => quote!(::core::option::Option::Some({
                    const __CHECK: fn(&str, &::std::ffi::OsStr) -> ::winnow_args::env::Verdict = #check;
                    __CHECK
                })),
                None => quote!(::core::option::Option::None),
            };
            quote!(&[::winnow_args::help::UnknownEnv {
                prefix: #prefix,
                check: #check,
            }])
        }
        None => quote!(&[]),
    };
    // Ours first: of two policies with one prefix, the first judges.
    let help_unknown_env = with_flattened(
        help_unknown_env,
        &flattens,
        quote!(unknown_env),
        quote!(::winnow_args::help::UnknownEnv),
        quote!(concat_unknown_env),
    );
    let help_headings = if flattens.is_empty() {
        own_headings
    } else {
        let more: Vec<TokenStream2> = flattens
            .iter()
            .map(|(_, ty)| quote!(<#ty as ::winnow_args::Args>::HELP.headings))
            .collect();
        quote!({
            const __OWN: &[::winnow_args::help::Heading] = #own_headings;
            const __N: usize = __OWN.len() #(+ #more.len())*;
            const __ALL: [::winnow_args::help::Heading; __N] =
                ::winnow_args::__private::concat_headings::<__N>(&[__OWN, #(#more),*]);
            &__ALL
        })
    };
    let mut spec_checks = Vec::new();
    if let Some(f) = subcommand.filter(|_| options.default_subcommand.is_some())
        && input.generics.params.is_empty()
    {
        let ty = subcommand_type(f);
        let ty = type_tokens(&ty);
        spec_checks.push(quote! {
            const _: () = assert!(!<#ty as ::winnow_args::Subcommand>::EXTERNAL, #DEFAULT_AND_EXTERNAL);
        });
    }
    let generic_names: Vec<String> = input
        .generics
        .params
        .iter()
        .filter_map(|p| match p {
            winnow_syn::generics::GenericParam::Type { ident, .. } => Some(ident.to_string()),
            _ => None,
        })
        .collect();
    spec_checks.extend(
        fields
            .iter()
            .filter(|field| field.choices_open)
            .filter_map(|field| {
                let ty = value_type(field)?;
                let text = type_tokens(&ty).to_string();
                if generic_names.iter().any(|name| {
                    text.split(|c: char| !(c.is_alphanumeric() || c == '_')).any(|word| word == name)
                }) {
                    return None;
                }
                Some(quote::quote_spanned! {ty.span()=>
                    const _: () = ::core::assert!(
                        <#ty as ::winnow_args::FromArg>::CHOICES.is_empty(),
                        "`choices_strict = false` is for a type that takes any text: this one has choices of its own",
                    );
                })
            }),
    );
    // The default `parse_words` judges the variables, decided at compile
    // time. Only a struct with an `unknown_env` field writes its own, to fill
    // it; a policy, its own or a flattened struct's, must give it something.
    let judge_unknown = unknown_env_field.as_ref().map(|(ident, ty)| {
        let kept = quote::quote_spanned! {ty.span()=>
            ::core::iter::FromIterator::from_iter(
                ::winnow_args::__private::unknown_env(<Self as ::winnow_args::Args>::help_data())?,
            )
        };
        let assert_policy = options.unknown_env.is_none().then(|| {
            quote::quote_spanned! {ident.span()=>
                const {
                    ::core::assert!(
                        !<Self as ::winnow_args::Args>::HELP.unknown_env.is_empty(),
                        "an `unknown_env` field needs `#[arg(unknown_env(prefix = \"…\"))]` on the struct or a struct it flattens",
                    )
                };
            }
        });
        quote! {
            fn parse_words(
                words: &[&::winnow_args::BStr],
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                #assert_policy
                let mut parsed = <Self as ::winnow_args::Args>::parse_argv(
                    &mut ::winnow_args::Argv::new(words),
                )
                .map_err(|error| {
                    error.suggested(<Self as ::winnow_args::Args>::help_data())
                })?;
                parsed.#ident = #kept;
                ::core::result::Result::Ok(parsed)
            }
        }
    });
    let own_negative = positionals.first().is_some_and(|f| f.negative_numbers);
    let negative_first = match (own_negative, negative_lookup) {
        (true, _) => Some(quote!(
            const NEGATIVE_FIRST: bool = true;
        )),
        (false, Some(default)) => Some(quote!(const NEGATIVE_FIRST: bool = #default;)),
        (false, None) => None,
    };
    let own_signed = positionals.first().is_some_and(|f| f.numeric_numbers);
    let signed_first = match (own_signed, signed_lookup) {
        (true, _) => Some(quote!(
            const SIGNED_FIRST: bool = true;
        )),
        (false, Some(default)) => Some(quote!(const SIGNED_FIRST: bool = #default;)),
        (false, None) => None,
    };
    let filed = filed(input)?;
    #[cfg(doc_fragments)]
    let spec = crate::spec::Spec::current(input.ident.span())?;
    #[cfg(doc_fragments)]
    let identity = spec.identity(&filed);
    #[cfg(not(doc_fragments))]
    let identity = filed.clone();
    #[cfg(doc_fragments)]
    if spec.on() {
        spec_checks.extend(
            fields
                .iter()
                .filter(|field| field.arg_group.is_none())
                .filter_map(|field| {
                    spec.spec_check(
                        &input.generics,
                        value_type(field)
                            .filter(|_| field.choices.is_none())
                            .as_ref(),
                        field.spec.as_ref(),
                    )
                    .or_else(|| spec_check_stated(&input.generics, field))
                }),
        );
        // The name stated on a `flatten` or `sequence` field, which `field`
        // does not read.
        let stated = |ident: &Ident| -> Result<Option<String>> {
            let Some(field) = named.iter().find(|f| f.ident.as_ref() == Some(ident)) else {
                return Ok(None);
            };
            spec_name(&field.attrs)
        };
        let mut link = |kind: TokenStream2, stated: Option<String>, ty: &Type| -> Result<String> {
            let name = spec.spec_type(stated, ty)?;
            spec_checks.extend(crate::spec::spec_filed(&input.generics, kind, ty, &name));
            Ok(name)
        };
        for field in fields.iter().filter(|field| field.keywords) {
            if let Kind::Required(ty) = &field.kind {
                link(quote!(Args), field.spec.clone(), ty)?;
            }
        }
        let mut items = Vec::new();
        let mut groups = Vec::new();
        for field in in_help_order(&fields) {
            if matches!(field.role, Role::Subcommand) {
                continue;
            }
            if let Some(ty) = &field.arg_group {
                // Its members go after the own items, as in help.
                groups.push(link(quote!(ArgGroup), field.spec.clone(), ty)?);
                continue;
            }
            items.push(spec_item(&spec, field)?);
        }
        let flatten = flattens
            .iter()
            .map(|(ident, ty)| {
                let stated = stated(ident)?;
                link(quote!(Args), stated, ty)
            })
            .collect::<Result<Vec<_>>>()?;
        let sequence = sequence
            .as_ref()
            .map(|(ident, ty)| {
                let stated = stated(ident)?;
                link(quote!(Occurrence), stated, ty)
            })
            .transpose()?;
        let subcommand = subcommand
            .map(|field| {
                link(
                    quote!(Subcommand),
                    field.spec.clone(),
                    &subcommand_type(field),
                )
            })
            .transpose()?;
        crate::spec::write_args(
            &spec,
            &crate::spec::ArgsDoc {
                ident: filed.clone(),
                name: options.name.clone(),
                about: about_text,
                long_about: long_about_text,
                after_help: after_text,
                after_long_help: after_long_text,
                before_help: before_text,
                before_long_help: before_long_text,
                usage: usage_text,
                surface: options.surface.clone(),
                available_if: options.available_if.clone(),
                package_version: with_version.then(|| options.version_text.clone()),
                author: options.author.clone(),
                items,
                flatten,
                groups,
                sequence,
                subcommand,
                subcommand_required,
                help_flag,
                help_short: help_short_flag,
                brief_help: options.brief_help,
                long_only: options.long_only,
                unknown_flags_value: options.unknown_flags_value,
                multicall: options.multicall,
                default_subcommand: options.default_subcommand.clone(),
                examples: options.examples.clone(),
                headings: options.headings.clone(),
                effect: options.effect.clone(),
                outputs: options.outputs.clone(),
                exit_codes: options.exit_codes.clone(),
                env_vars: options
                    .env_vars
                    .iter()
                    .map(|env| crate::spec::EnvDoc {
                        name: env.name.clone(),
                        help: env.help.clone(),
                        long_help: env.long_help.clone(),
                        default_note: env.default_note.clone(),
                        deprecated: env.deprecated.clone(),
                        hide: env.hide,
                        in_short_help: env.in_short_help,
                        choices: env.choices.clone(),
                        choice_help: env.choice_help.clone(),
                        hide_choices: env.hide_choices,
                    })
                    .collect(),
            },
        )?;
    }
    let options_name = &options.name;
    let options_default_subcommand_flags = options.default_subcommand_flags;
    let options_default_subcommand_help = options.default_subcommand_help;
    let options_flatten_help = options.flatten_help;
    let options_multicall = options.multicall;
    let options_brief_help = options.brief_help;
    let expanded = quote! {
        #(#spec_checks)*
        #(#cross_checks)*
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Args for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;
            #negative_first
            #signed_first

            #[inline(never)]
            fn help_data() -> &'static ::winnow_args::help::Command {
                <Self as ::winnow_args::Args>::HELP
            }

            const HELP: &'static ::winnow_args::help::Command = &::winnow_args::help::Command {
                name: #options_name,
                about: #about,
                long_about: #long_about,
                after_help: #after_help,
                after_long_help: #after_long_help,
                before_help: #before_help,
                before_long_help: #before_long_help,
                usage: #usage,
                items: #items,
                subcommands: #help_subcommands,
                subcommand_required: #subcommand_required,
                help_flag: #help_flag,
                help_short: #help_short_flag,
                version: #help_version,
                long_version: #help_long_version,
                default_subcommand: #help_default,
                default_subcommand_flags: #options_default_subcommand_flags,
                default_subcommand_help: #options_default_subcommand_help,
                flatten_help: #options_flatten_help,
                examples: &[#(#help_examples),*],
                headings: #help_headings,
                env_vars: #help_env_vars,
                multicall: #options_multicall,
                external_subcommands: #help_external,
                brief_help: #options_brief_help,
                unknown_env: #help_unknown_env,
            };

            #judge_unknown

            fn parse_argv_with(
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                #specs_const
                #global_cap
                #given_decl
                #(#slots)*
                #sequence_slot
                #unknown_slot
                #(#flatten_slots)*
                #position
                #filled_slot
                #help_on_empty
                while !__input.is_empty() {
                    #start
                    #lenient_bundle
                    #save_token
                    #bundle_start
                    #number_slot
                    let __arg = #lex;
                    match __arg {
                        __wa::Arg::Long(__flag) => match __flag.name {
                            #(#long_arms)*
                            #help_long
                            #version_long
                            _ => #(#group_long_binds)* #sequence_arg #flatten_arg #late_long if !__globals.bind(&__arg, __input)? { #unknown_flag_tokens },
                        },
                        #plus_match
                        __wa::Arg::Short(__flag) => match __flag.letter {
                            #(#short_arms)*
                            #help_short
                            #version_short
                            _ => #(#group_short_binds)* #sequence_arg #flatten_arg #late_short if !__globals.bind(&__arg, __input)? { #unknown_flag_tokens },
                        },
                        #separator_arm
                        #word_arm
                    }
                    #bundle_end
                }
                #on_empty
                #(#env_fallbacks)*
                #exclusive_tokens
                #supplied
                #default_ifs
                #(#default_fallbacks)*
                #default_froms
                #required
                let __built = Self {
                    #(#build,)*
                    #(#skipped: ::core::default::Default::default(),)*
                    #sequence_build
                    #unknown_build
                    #(#flatten_build)*
                };
                #(#field_reads)*
                #validate
                ::core::result::Result::Ok(__built)
            }
        }

        #flatten_impl
    };
    Ok(expanded)
}
