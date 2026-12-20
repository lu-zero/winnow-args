//! Native `ValueEnum` derive, built only on winnow-syn's AST and emit APIs.
//!
//! Its `#[arg(...)]` options are read in one pass by the grammars below.

use proc_macro2::{Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::quote;
use winnow::combinator::{alt, cut_err, eof, opt, terminated};
use winnow::prelude::*;
use winnow_syn::attrs::{AttrKind, AttrPath, Attribute, eq, key, list, lit_str, opaque, parens};
use winnow_syn::derive::{Data, DeriveInput, Fields, Variant};
use winnow_syn::{SpanError, Tokens};

use crate::common::{self, Case, Error, Result};
use crate::grammar::{self, skip_value};

/// The syn-like span of a variant: its first attribute's `#`, or its ident.
fn variant_span(variant: &Variant) -> Span {
    variant
        .attrs
        .first()
        .map(|a| a.span())
        .unwrap_or(variant.span)
}

/// The first paragraph of the doc comments, as one line of help.  An
/// indented line is kept as it was written unless `verbatim_doc_comment` is
/// set, in which case every line is.
fn about(attrs: &[Attribute], verbatim: bool) -> Result<String> {
    let mut lines = Vec::new();
    for attr in attrs.iter().filter(|a| a.is_doc()) {
        let value = match attr.kind() {
            AttrKind::Value(value) => value.clone(),
            AttrKind::Flag | AttrKind::List(_) => TokenStream2::new(),
        };
        if let Some(text) = crate::args::doc_text(&value, attr.span())? {
            let text = text.trim_end();
            lines.push(text.strip_prefix(' ').unwrap_or(text).to_string());
        }
    }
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
    Ok(long
        .split("\n\n")
        .next()
        .unwrap_or_default()
        .replace('\n', " "))
}

/// `__text!(prose)` for a literal, `__text!(@expr expr)` for a constant the
/// derive cannot read at expansion time.
fn text(prose: &str) -> TokenStream2 {
    common::text(prose)
}

fn constant(expr: &TokenStream2) -> TokenStream2 {
    quote!(::winnow_args::__text!(@expr #expr))
}

type Parsed<T> = winnow_syn::Result<T>;

/// `"..."`, or `env!("VAR")`, whose value is read at derive time.  Anything
/// else fails without committing, so `opt` can try an expression instead.
fn text_value(input: &mut Tokens<'_>) -> Parsed<String> {
    let span = input.first().map_or_else(Span::call_site, TokenTree::span);
    match opt(grammar::text).parse_next(input) {
        Ok(Some((text, _))) => Ok(text),
        Ok(None) => Err(SpanError::new_owned(span, grammar::TEXT_EXPECTED)),
        Err(error) => Err(error),
    }
}

fn string_list(input: &mut Tokens<'_>) -> Parsed<Vec<String>> {
    list(lit_str.map(|s| s.to_string())).parse_next(input)
}

/// `= "a"` or `("a", "b")`.
fn aliases(input: &mut Tokens<'_>) -> Parsed<Vec<String>> {
    let value = lit_str.map(|s| vec![s.to_string()]);
    alt((eq(value), parens(string_list))).parse_next(input)
}

/// The tokens after a key, and where they end, for an error over the whole entry.
fn rest_of_entry<'t>(key: &AttrPath, input: &mut Tokens<'t>) -> Parsed<(&'t [TokenTree], Span)> {
    let rest = skip_value.take().parse_next(input)?;
    Ok((rest, rest.last().map_or(key.span, TokenTree::span)))
}

enum EnumOpt {
    IgnoreCase,
    RenameAll(Span, String),
    Spec,
}

fn enum_option(input: &mut Tokens<'_>) -> Parsed<EnumOpt> {
    let key = key(input)?;
    if key.is("ignore_case") {
        Ok(EnumOpt::IgnoreCase)
    } else if key.is("rename_all") {
        grammar::takes_value(input, &key, "\"…\"")?;
        let span = input.get(1).map_or(key.span, TokenTree::span);
        cut_err(eq(lit_str))
            .map(|s| EnumOpt::RenameAll(span, s.to_string()))
            .parse_next(input)
    } else if key.is("spec") {
        grammar::takes_value(input, &key, "\"…\"")?;
        // The name itself is read by `common::filed`; read it here too, so a
        // bad value errors here.
        cut_err(eq(text_value))
            .map(|_| EnumOpt::Spec)
            .parse_next(input)
    } else {
        Err(SpanError::new_owned(key.span, "expected `rename_all`, `ignore_case` or `spec`").cut())
    }
}

/// An enum's `rename_all`, `ignore_case` and the name its `SPEC` is filed under.
fn enum_options(input: &DeriveInput) -> Result<(Case, bool, String)> {
    let mut case = Case::Kebab;
    let mut ignore_case = false;
    for attr in common::ours_attrs(&input.attrs) {
        for option in grammar::options(attr, enum_option)? {
            match option {
                EnumOpt::IgnoreCase => ignore_case = true,
                EnumOpt::RenameAll(span, rule) => case = common::parse_case(span, &rule)?,
                EnumOpt::Spec => {}
            }
        }
    }
    Ok((case, ignore_case, common::filed(input)?))
}

enum VariantOpt {
    Name(String),
    Aliases { hidden: bool, names: Vec<String> },
    Hide,
    Help(String),
    HelpConstant(TokenStream2),
    Verbatim,
    Ignored,
    Deprecated,
    Invalid(Error),
}

/// The first paragraph of a help text, as one line.
fn first_paragraph(text: &str) -> String {
    text.split("\n\n")
        .next()
        .unwrap_or_default()
        .replace('\n', " ")
}

fn variant_option(input: &mut Tokens<'_>) -> Parsed<VariantOpt> {
    let key = key(input)?;
    if key.is("name") {
        grammar::takes_value(input, &key, "\"…\"")?;
        cut_err(eq(text_value))
            .map(VariantOpt::Name)
            .parse_next(input)
    } else if key.is("alias") || key.is("alias_hidden") {
        let hidden = key.is("alias_hidden");
        grammar::takes_value(input, &key, "\"…\"")?;
        let (value, end) = rest_of_entry(&key, input)?;
        Ok(
            match terminated(aliases, eof).parse_next(&mut Tokens::new(value)) {
                Ok(names) => VariantOpt::Aliases { hidden, names },
                Err(_) => VariantOpt::Invalid(Error::new_ranged(
                    key.span,
                    end,
                    "expected one or more strings",
                )),
            },
        )
    } else if key.is("hide") {
        Ok(VariantOpt::Hide)
    } else if key.is("help") {
        grammar::takes_value(input, &key, "\"…\"")?;
        if let Some(text) = opt(eq(text_value)).parse_next(input)? {
            return Ok(VariantOpt::Help(first_paragraph(&text)));
        }
        match opt(eq(opaque)).parse_next(input)? {
            Some(tokens) if !tokens.is_empty() => {
                Ok(VariantOpt::HelpConstant(tokens.iter().cloned().collect()))
            }
            _ => Err(SpanError::new_owned(key.span, "expected a string or an expression").cut()),
        }
    } else if key.is("long_help") || key.is("surface") {
        grammar::takes_value(input, &key, "\"…\"")?;
        cut_err(eq(text_value))
            .map(|_| VariantOpt::Ignored)
            .parse_next(input)
    } else if key.is("verbatim_doc_comment") {
        Ok(VariantOpt::Verbatim)
    } else if key.is("available_if") {
        Ok(VariantOpt::Ignored)
    } else if key.is("deprecated") {
        Ok(VariantOpt::Deprecated)
    } else {
        Ok(VariantOpt::Invalid(Error::new_ranged(
            key.span,
            rest_of_entry(&key, input)?.1,
            "expected `name`, `alias`, `alias_hidden`, `hide`, `help`, `long_help`, \
             `surface`, `available_if` or `deprecated`; a command's options, such as \
             `validate`, go on a variant with fields or on the struct it holds",
        )))
    }
}

struct Info {
    ident: winnow_syn::Ident,
    span: Span,
    /// Primary name, then shown aliases, then hidden aliases; hidden aliases
    /// still match on the command line, but are not in `CHOICES`.
    names: Vec<String>,
    hide: bool,
    doc: String,
    about_constant: Option<TokenStream2>,
}

fn variant_info(variant: &Variant, case: Case) -> Result<Info> {
    if !matches!(variant.fields, Fields::Unit) {
        return Err(Error::new(
            variant.span,
            "a `ValueEnum` variant holds no data",
        ));
    }
    let mut name = None;
    let mut aliases = Vec::new();
    let mut hidden = Vec::new();
    let mut hide = false;
    let mut verbatim = false;
    let mut help = None;
    let mut about_constant = None;
    for attr in common::ours_attrs(&variant.attrs) {
        for option in grammar::options(attr, variant_option)? {
            match option {
                VariantOpt::Name(text) => name = Some(text),
                VariantOpt::Aliases {
                    hidden: true,
                    names,
                } => hidden.extend(names),
                VariantOpt::Aliases {
                    hidden: false,
                    names,
                } => aliases.extend(names),
                VariantOpt::Hide => hide = true,
                VariantOpt::Help(text) => help = Some(text),
                VariantOpt::HelpConstant(tokens) => about_constant = Some(tokens),
                VariantOpt::Verbatim => verbatim = true,
                VariantOpt::Ignored => {}
                VariantOpt::Deprecated => {
                    return Err(Error::new(
                        variant_span(variant),
                        "`deprecated` is for a flag, a positional or a subcommand, not a value",
                    ));
                }
                VariantOpt::Invalid(error) => return Err(error),
            }
        }
    }
    let mut names = vec![name.unwrap_or_else(|| case.apply(&variant.ident.to_string()))];
    names.extend(aliases);
    names.extend(hidden);
    Ok(Info {
        span: variant_span(variant),
        ident: variant.ident.clone(),
        names,
        hide,
        doc: match help {
            Some(help) => help,
            None => about(&variant.attrs, verbatim)?,
        },
        about_constant,
    })
}

pub fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return Err(Error::new(
            input.span,
            "`ValueEnum` can only be derived for enums",
        ));
    };
    let (case, ignore_case, filed) = enum_options(input)?;
    let enum_name = &input.ident;
    #[cfg(doc_fragments)]
    let spec_ctx = crate::spec::Spec::current(input.ident.span())?;
    #[cfg(doc_fragments)]
    let spec = spec_ctx.identity(&filed);
    #[cfg(not(doc_fragments))]
    let spec = filed.clone();

    let mut infos = Vec::new();
    for variant in data {
        infos.push(variant_info(variant, case)?);
    }

    let mut seen: Vec<(String, String)> = Vec::new();
    let mut folded: Vec<(String, String)> = Vec::new();
    let mut fold_arms = Vec::new();
    let mut longest = 0usize;
    let mut visible = Vec::new();
    let mut visible_help: Vec<Option<TokenStream2>> = Vec::new();
    #[cfg(doc_fragments)]
    let mut spec_choices = Vec::new();
    #[cfg(doc_fragments)]
    let mut spec_choice_help = Vec::new();
    let mut arms = Vec::new();
    let mut variants = Vec::new();
    let mut name_arms = Vec::new();
    let mut help_of = Vec::new();

    for info in &infos {
        let ident = &info.ident;
        let ident_name = ident.to_string();
        if !info.hide {
            visible.push(Literal::string(&info.names[0]));
            visible_help.push(match &info.about_constant {
                Some(c) => Some(constant(c)),
                None => (!info.doc.is_empty()).then(|| text(&info.doc)),
            });
            #[cfg(doc_fragments)]
            if spec_ctx.on() {
                spec_choices.push(info.names[0].clone());
                spec_choice_help.push(info.doc.clone());
            }
        }
        for spelling in &info.names {
            if let Some((_, other)) = seen.iter().find(|(n, _)| n == spelling) {
                return Err(Error::new(
                    ident.span(),
                    format!("`{spelling}` is already used by `{other}`"),
                ));
            }
            seen.push((spelling.clone(), ident_name.clone()));
        }
        let pattern = common::byte_patterns(info.names.iter().map(String::as_str));
        arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
        if ignore_case {
            let mut lower = Vec::new();
            for spelling in &info.names {
                let spelling = spelling.to_ascii_lowercase();
                longest = longest.max(spelling.len());
                if let Some((_, other)) = folded.iter().find(|(n, _)| n == &spelling) {
                    if other != &ident_name {
                        return Err(Error::new(
                            info.span,
                            format!("`{spelling}` is also `{other}`'s, ignoring case"),
                        ));
                    }
                } else {
                    folded.push((spelling.clone(), ident_name.clone()));
                    lower.push(spelling);
                }
            }
            if !lower.is_empty() {
                let pattern = common::byte_patterns(lower.iter().map(String::as_str));
                fold_arms.push(quote!(#pattern => ::core::result::Result::Ok(Self::#ident),));
            }
        }
        variants.push(quote!(#enum_name::#ident));
        let spellings = &info.names;
        name_arms.push(quote!(Self::#ident => &[#(#spellings),*],));
        let about = match &info.about_constant {
            Some(c) => constant(c),
            None => text(&info.doc),
        };
        help_of.push(quote!(Self::#ident => #about,));
    }

    #[cfg(doc_fragments)]
    if spec_choice_help.iter().all(String::is_empty) {
        spec_choice_help.clear();
    }
    #[cfg(doc_fragments)]
    if spec_ctx.on() {
        crate::spec::write_choices(&spec_ctx, &filed, &spec_choices, &spec_choice_help)?;
    }

    let describes = visible_help.iter().any(Option::is_some);
    let help_arms = visible_help
        .iter()
        .enumerate()
        .filter_map(|(index, help)| help.as_ref().map(|help| quote!(#index => #help,)));
    let choice_help = describes.then(|| {
        quote! {
            const DESCRIBES_CHOICES: bool = ::winnow_args::__private::HELP_TEXT;

            fn choice_help(__index: usize, __default: &'static str) -> &'static str {
                if !__default.is_empty() {
                    return __default;
                }
                match __index {
                    #(#help_arms)*
                    _ => __default,
                }
            }
        }
    });

    let miss = if ignore_case {
        quote! {{
            let mut __buffer = [0u8; #longest];
            match __buffer.get_mut(..__value.len()) {
                ::core::option::Option::Some(__lower) => {
                    __lower.copy_from_slice(&**__value);
                    __lower.make_ascii_lowercase();
                    match &*__lower {
                        #(#fold_arms)*
                        _ => ::core::result::Result::Err(::std::boxed::Box::new(
                            ::winnow_args::ChoiceError { choices: Self::CHOICES },
                        )),
                    }
                }
                ::core::option::Option::None => ::core::result::Result::Err(::std::boxed::Box::new(
                    ::winnow_args::ChoiceError { choices: Self::CHOICES },
                )),
            }
        }}
    } else {
        quote! {
            ::core::result::Result::Err(::std::boxed::Box::new(
                ::winnow_args::ChoiceError { choices: Self::CHOICES },
            ))
        }
    };

    let (impl_generics, ty_generics, where_clause) = common::split_for_impl(&input.generics);
    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::winnow_args::FromArg for #enum_name #ty_generics #where_clause {
            const CHOICES: &'static [&'static str] = &[#(#visible),*];
            #choice_help
            const SPEC: &'static str = #spec;

            fn from_arg(
                __value: &::winnow_args::__private::BStr,
            ) -> ::core::result::Result<Self, ::winnow_args::__private::BoxError> {
                match &**__value {
                    #(#arms)*
                    _ => #miss,
                }
            }
        }

        #[automatically_derived]
        #[allow(deprecated)]
        impl #impl_generics ::winnow_args::ValueEnum for #enum_name #ty_generics #where_clause {
            fn variants() -> &'static [Self] {
                // No type arguments here: an inner `const` cannot name the
                // enum's parameters, and elided arguments are inferred.
                const VARIANTS: &[#enum_name] = &[#(#variants),*];
                VARIANTS
            }

            fn names(&self) -> &'static [&'static str] {
                match *self {
                    #(#name_arms)*
                }
            }

            fn help(&self) -> &'static str {
                match *self {
                    #(#help_of)*
                }
            }
        }
    })
}
