//! Native winnow-syn helpers for the args derives.
//!
//! No syn-shaped AST, cursor or literal layer is defined here: everything is
//! read from `winnow_syn::{attrs, derive, ty, expr}` and emitted through
//! `winnow_syn::emit`.

use proc_macro2::{Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::{quote, quote_spanned};
use winnow_syn::SharedStr;
use winnow_syn::attrs::Attribute;
use winnow_syn::derive::DeriveInput;
use winnow_syn::emit::apply_variant_style;
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::ty::Type;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone)]
pub struct Error {
    pub span: Span,
    pub end: Option<Span>,
    pub message: SharedStr,
}

impl Error {
    pub fn new(span: Span, message: impl Into<SharedStr>) -> Self {
        Self {
            span,
            end: None,
            message: message.into(),
        }
    }

    pub fn new_ranged(start: Span, end: Span, message: impl Into<SharedStr>) -> Self {
        Self {
            span: start,
            end: Some(end),
            message: message.into(),
        }
    }
}

/// A grammar's error, with the range it underlines.
pub fn parse_error(error: winnow_syn::SpanError) -> Error {
    let message = winnow_syn::error::render(&error).message();
    match error.end() {
        Some(end) => Error::new_ranged(error.span, end, message),
        None => Error::new(error.span, message),
    }
}

pub fn fail<T>(span: Span, message: impl Into<SharedStr>) -> Result<T> {
    Err(Error::new(span, message))
}

pub fn compile_error(err: Error) -> TokenStream2 {
    match err.end {
        Some(end) => winnow_syn::error::compile_error_ranged(err.span, end, err.message, None),
        None => {
            let message = err.message;
            quote_spanned! {err.span=> compile_error! { #message } }
        }
    }
}

thread_local! {
    /// Doc comments the derive cannot read, warned about with a deprecated item.
    pub static DOC_LEFT_OUT: std::cell::RefCell<Vec<Span>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The expansion, or its error, and what tells Cargo to compile again when an
/// `env!` read or `WINNOW_ARGS_SPEC` changes, or a doc comment was left out.
pub fn finish(result: Result<TokenStream2>) -> TokenStream2 {
    let expanded = result.unwrap_or_else(compile_error);
    let mut read = crate::grammar::ENV_READ.with_borrow_mut(std::mem::take);
    read.sort();
    read.dedup();
    let mut left_out = DOC_LEFT_OUT.with_borrow_mut(std::mem::take);
    let mut seen = std::collections::HashSet::new();
    left_out.retain(|span| seen.insert(format!("{span:?}")));
    let left_out = left_out.into_iter().map(|span| {
        quote_spanned! {span=>
            const _: () = {
                #[deprecated(note = "help and the pages leave this doc comment out: \
                    they read a string literal or `env!(\"VAR\")`")]
                const DOC_COMMENT_LEFT_OUT: () = ();
                DOC_COMMENT_LEFT_OUT
            };
        }
    });
    quote! {
        #expanded
        const _: ::core::option::Option<&str> = ::core::option_env!("WINNOW_ARGS_SPEC");
        #(const _: &str = ::core::env!(#read);)*
        #(#left_out)*
    }
}

/// `#[arg(...)]` and `#[winnow_args(...)]`, as the released derive reads them.
pub fn ours(attr: &Attribute) -> bool {
    attr.path() == "arg" || attr.path() == "winnow_args"
}

pub fn ours_attrs(attrs: &[Attribute]) -> impl Iterator<Item = &Attribute> {
    attrs.iter().filter(|a| ours(a))
}

pub fn flag(attrs: &[Attribute], name: &str) -> bool {
    crate::grammar::has_option(attrs, name)
}

pub fn text(prose: &str) -> TokenStream2 {
    if prose.is_empty() {
        quote!("")
    } else {
        quote!(::winnow_args::__text!(#prose))
    }
}

pub fn byte_patterns<'a>(names: impl IntoIterator<Item = &'a str>) -> TokenStream2 {
    let literals: Vec<_> = names
        .into_iter()
        .map(|n| Literal::byte_string(n.as_bytes()))
        .collect();
    quote!(#(#literals)|*)
}

pub fn char_literal(c: char) -> Literal {
    Literal::character(c)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Case {
    Kebab,
    Lower,
    Upper,
    Snake,
    Verbatim,
}

impl Case {
    pub fn apply(self, name: &str) -> String {
        let ident = name.strip_prefix("r#").unwrap_or(name);
        match self {
            Case::Kebab => apply_variant_style(Some("kebab-case"), ident),
            Case::Lower => ident.to_lowercase(),
            Case::Upper => ident.to_uppercase(),
            Case::Snake => apply_variant_style(Some("snake_case"), ident),
            Case::Verbatim => ident.to_string(),
        }
    }
}

/// A `rename_all` rule, written at `span`.
pub fn parse_case(span: Span, rule: &str) -> Result<Case> {
    match rule {
        "kebab-case" => Ok(Case::Kebab),
        "lowercase" => Ok(Case::Lower),
        "UPPERCASE" => Ok(Case::Upper),
        "snake_case" => Ok(Case::Snake),
        "verbatim" => Ok(Case::Verbatim),
        _ => Err(Error::new(
            span,
            "expected \"kebab-case\", \"lowercase\", \"UPPERCASE\", \"snake_case\" or \"verbatim\"",
        )),
    }
}

/// The name a derived type is filed under: its `spec`, or its own, as the
/// released derive's `filed` reads it.  The last `spec` wins; its text is a
/// string literal or `env!("VAR")`; the name is a file name, so it may not be
/// empty or contain `/ \ : .`.
pub fn filed(input: &DeriveInput) -> Result<String> {
    let mut name: Option<(String, Span)> = None;
    for attr in ours_attrs(&input.attrs) {
        // Each derive's own grammar has already rejected what it does not know.
        for raw in crate::grammar::options(attr, crate::grammar::raw).unwrap_or_default() {
            if raw.key.is("spec") {
                name = Some((raw.text_value()?, raw.value_span()));
            }
        }
    }
    match name {
        Some((text, span)) => {
            if text.is_empty() || text.contains(['/', '\\', ':', '.']) {
                return Err(Error::new(
                    span,
                    "`spec` is a name as a type's is: a file is named after it",
                ));
            }
            Ok(text)
        }
        None => Ok(winnow_syn::emit::unraw(&input.ident.to_string()).to_owned()),
    }
}

pub fn split_for_impl(
    g: &winnow_syn::generics::Generics,
) -> (TokenStream2, TokenStream2, TokenStream2) {
    winnow_syn::emit::generics_for_impl(g)
}

// ---- native type inspection ------------------------------------------------

pub fn last_ident(ty: &Type) -> Option<String> {
    let Type::Path(path) = ty else {
        return None;
    };
    // A qualified path's last segment is not the type's own name; the
    // released derive's last_segment requires no qself.
    if path.qself.is_some() {
        return None;
    }
    path.segments.last().map(|s| s.ident.to_string())
}

fn path_args(ty: &Type) -> Option<&winnow_syn::path::GenericArgs> {
    let Type::Path(path) = ty else {
        return None;
    };
    if path.qself.is_some() {
        return None;
    }
    path.segments.last().map(|s| &s.args)
}

pub fn generic_args(ty: &Type) -> impl Iterator<Item = &Type> {
    path_args(ty).into_iter().flat_map(|args| args.types())
}

pub fn inner_of<'a>(ty: &'a Type, name: &str) -> Option<&'a Type> {
    (last_ident(ty).as_deref() == Some(name))
        .then(|| generic_args(ty).next())
        .flatten()
}

pub fn is_type(ty: &Type, name: &str) -> bool {
    last_ident(ty).as_deref() == Some(name)
}

pub fn is_bool(ty: &Type) -> bool {
    is_type(ty, "bool")
}

// ---- unknown_env -----------------------------------------------------------

/// A compile error when `ty` sets `unknown_env`: only the parsed struct's
/// policies run, its own and its flattened structs', so a subcommand's would
/// be dropped.
/// A `const _` is checked by `cargo check` too, but cannot name `generics`:
/// a type that does is checked when the parse is built.
pub fn no_unknown_env(ty: &Type, role: &str, generics: &Generics) -> TokenStream2 {
    let message = format!(
        "{role} sets `unknown_env`, which only the struct that is parsed may: \
         move it to that struct"
    );
    let check = quote_spanned! {ty.span()=>
        ::core::assert!(
            <#ty as ::winnow_args::Args>::HELP.unknown_env.is_empty(),
            #message,
        )
    };
    if mentions_generics(winnow_syn::emit::type_tokens(ty), generics) {
        quote!(const { #check };)
    } else {
        quote!(const _: () = #check;)
    }
}

/// Whether `tokens` name one of `generics`' parameters.
fn mentions_generics(tokens: TokenStream2, generics: &Generics) -> bool {
    tokens.into_iter().any(|token| match token {
        TokenTree::Ident(ident) => generics.params.iter().any(|param| match param {
            GenericParam::Type { ident: name, .. } => *name == ident,
            GenericParam::Const { ident: name, .. } => *name == ident,
            GenericParam::Lifetime { .. } => false,
        }),
        TokenTree::Group(group) => mentions_generics(group.stream(), generics),
        _ => false,
    })
}
