//! The `Subcommand` derive, written against winnow-syn's native AST and emit
//! APIs. No syn-shaped shim: attributes are read from `winnow_syn::attrs`,
//! types and fields from `winnow_syn::{derive, ty}`, and tokens rendered with
//! `quote!` plus `winnow_syn::emit`.

use proc_macro2::{Delimiter, Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::{format_ident, quote, quote_spanned};
use winnow::Parser;
use winnow::combinator::{eof, opt, terminated};
use winnow_syn::attrs::{Attribute, MetaKind, attributes, item_or};

use crate::grammar::{Raw, TEXT_EXPECTED, options_list, raw_options, strings, text, text_only};
use winnow_syn::derive::{Data, DeriveInput, Field, Fields, Variant};
use winnow_syn::emit::{
    bound_tokens, lifetime_names, lifetime_tokens, type_tokens, where_predicate_tokens_with,
};
use winnow_syn::generics::{GenericParam, Generics};
use winnow_syn::path::Path;
use winnow_syn::ty::Type;
use winnow_syn::{Ident, Tokens, parse_stream};

use crate::common;

#[derive(Clone, Copy)]
enum Runs {
    Sync,
    Async,
}

#[derive(Default)]
struct EnumOptions {
    runs: Option<Runs>,
    multicall: bool,
}

/// A variant's spellings, help and documentation-only attributes.
struct Info {
    names: Vec<String>,
    shown: usize,
    hide: bool,
    about: String,
    about_constant: Option<TokenStream2>,
    deprecation: Option<Deprecation>,
    stated_spec: Option<String>,
    #[cfg_attr(not(doc_fragments), allow(dead_code))]
    surface: Option<String>,
    #[cfg_attr(not(doc_fragments), allow(dead_code))]
    available_if: Vec<String>,
}

/// A deprecated subcommand, as its command and warning are built.
#[derive(Default)]
struct Deprecation {
    message: String,
    constant: Option<TokenStream2>,
    warn_at: Option<String>,
    remove_at: Option<String>,
}

fn error(span: Span, message: impl Into<winnow_syn::SharedStr>) -> common::Error {
    common::Error::new(span, message)
}

/// Point at a whole `flag` / `key = value` / `key(...)` option.
fn item_error(raw: &Raw<'_>, message: impl Into<winnow_syn::SharedStr>) -> common::Error {
    common::Error::new_ranged(raw.key.span, raw.end_span(), message)
}

/// Point at a value, e.g. a bad rename style string.
fn value_error(raw: &Raw<'_>, message: impl Into<winnow_syn::SharedStr>) -> common::Error {
    common::Error::new(raw.value_span(), message)
}

/// A flag given a value: the released derive's option loop reads the key,
/// leaves the value unconsumed and fails with syn's separator error at it.
fn separator_error(raw: &Raw<'_>) -> common::Error {
    let span = match raw.value.first() {
        Some(TokenTree::Group(group)) => group.span_open(),
        Some(token) => token.span(),
        None => raw.key.span,
    };
    error(span, "expected `,`")
}

/// A string the derive needs the text of: a literal, or `env!("VAR")` read at
/// derive time, as the released derive's `lit_text` reads it.
fn lit_text(raw: &Raw<'_>) -> common::Result<String> {
    let Some(value) = raw.eq_value() else {
        return Err(error(raw.value_span(), TEXT_EXPECTED));
    };
    match opt(terminated(text, eof)).parse_next(&mut Tokens::new(value)) {
        Ok(Some((text, _))) => Ok(text),
        Ok(None) => Err(error(raw.value_span(), TEXT_EXPECTED)),
        Err(error) => Err(common::parse_error(error)),
    }
}

/// Text only the running program shows: a literal or `env!("VAR")`, whose
/// text the pages say too, or any other constant expression, whose text they
/// cannot know.
fn const_text(raw: &Raw<'_>) -> common::Result<(TokenStream2, Option<String>)> {
    let value = raw
        .eq_value()
        .ok_or_else(|| error(raw.key.span, "expected `=`"))?;
    match opt(terminated(text, eof)).parse_next(&mut Tokens::new(value)) {
        Ok(Some((text, _))) => Ok((quote!(#text), Some(text))),
        Ok(None) => Ok((value.iter().cloned().collect(), None)),
        Err(error) => Err(common::parse_error(error)),
    }
}

/// `alias = "x"`, `alias = ["x", "y"]` or `alias("x", "y")`.
fn aliases(raw: &Raw<'_>) -> common::Result<Vec<String>> {
    match raw.value {
        [TokenTree::Group(group)] if group.delimiter() == Delimiter::Parenthesis => {
            let tokens = winnow_syn::token_vec(group.stream());
            let mut input = Tokens::new(&tokens);
            let parsed = options_list(item_or(TEXT_EXPECTED, text_only)).parse_next(&mut input);
            parsed.map_err(common::parse_error)
        }
        [TokenTree::Punct(eq), TokenTree::Group(group)]
            if eq.as_char() == '=' && group.delimiter() == Delimiter::Bracket =>
        {
            match strings(&winnow_syn::token_vec(group.stream())) {
                Some(list) if !list.is_empty() => Ok(list),
                _ => Err(error(raw.value_span(), TEXT_EXPECTED)),
            }
        }
        _ => Ok(vec![lit_text(raw)?]),
    }
}

/// `spec = "Name"`, whose text is a type's file name.
fn spec_item(raw: &Raw<'_>) -> common::Result<String> {
    let text = lit_text(raw)?;
    if text.is_empty() || text.contains(['/', '\\', ':', '.']) {
        return Err(value_error(
            raw,
            "`spec` is a name as a type's is: a file is named after it",
        ));
    }
    Ok(text)
}

/// Read one of `deprecated`, `deprecated_warn_at`, `deprecated_remove_at`.
fn deprecation_option(raw: &Raw<'_>, slot: &mut Option<Deprecation>) -> common::Result<bool> {
    if raw.key.is("deprecated") {
        let doc = slot.get_or_insert_with(Deprecation::default);
        if raw.eq_value().is_some() {
            let (tokens, text) = const_text(raw)?;
            doc.constant = text.is_none().then_some(tokens);
            doc.message = text.unwrap_or_default();
        } else if !raw.value.is_empty() {
            return Err(separator_error(raw));
        }
    } else if raw.key.is("deprecated_warn_at") {
        slot.get_or_insert_with(Deprecation::default).warn_at = Some(lit_text(raw)?);
    } else if raw.key.is("deprecated_remove_at") {
        slot.get_or_insert_with(Deprecation::default).remove_at = Some(lit_text(raw)?);
    } else {
        return Ok(false);
    }
    Ok(true)
}

/// The help data's `Option<&'static Deprecation>`.
fn deprecation_tokens(doc: Option<&Deprecation>) -> TokenStream2 {
    let Some(doc) = doc else {
        return quote!(::core::option::Option::None);
    };
    let message = match &doc.constant {
        Some(constant) => quote!(::winnow_args::__text!(@expr #constant)),
        None => {
            let text = &doc.message;
            quote!(#text)
        }
    };
    let warn_at = match &doc.warn_at {
        Some(text) => quote!(::core::option::Option::Some(#text)),
        None => quote!(::core::option::Option::None),
    };
    let remove_at = match &doc.remove_at {
        Some(text) => quote!(::core::option::Option::Some(#text)),
        None => quote!(::core::option::Option::None),
    };
    quote! {
        ::core::option::Option::Some({
            const __DEPRECATION: ::winnow_args::warn::Deprecation =
                ::winnow_args::warn::Deprecation::new(#message, #warn_at, #remove_at);
            &__DEPRECATION
        })
    }
}

/// The enum's `rename_all`, `run`, `run_async` and `multicall`.
fn enum_options(input: &DeriveInput, options: &mut EnumOptions) -> common::Result<common::Case> {
    let mut case = common::Case::Kebab;
    for raw in raw_options(&input.attrs)? {
        let key = &raw.key;
        if key.is("spec") {
            spec_item(&raw)?;
        } else if key.is("verbatim_doc_comment") {
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
        } else if key.is("multicall") {
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
            options.multicall = true;
        } else if key.is("run") || key.is("run_async") {
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
            let run = if key.is("run") {
                Runs::Sync
            } else {
                Runs::Async
            };
            if options.runs.replace(run).is_some() {
                return Err(item_error(&raw, "`run` or `run_async`, once"));
            }
        } else if key.is("rename_all") {
            case = common::parse_case(raw.value_span(), &lit_text(&raw)?)?;
        } else {
            return Err(item_error(
                &raw,
                "expected `rename_all`, `run`, `run_async`, `multicall` or `spec`",
            ));
        }
    }
    Ok(case)
}

/// A doc comment as help: its first paragraph, and the whole of it. Each
/// paragraph is one line; an indented line is kept as written, and every line
/// is kept with `verbatim_doc_comment`.
fn docs(attrs: &[Attribute]) -> common::Result<(String, String)> {
    let verbatim = common::flag(attrs, "verbatim_doc_comment");
    let mut text = Vec::new();
    for attr in attrs.iter().filter(|a| a.path == "doc") {
        if let Ok(MetaKind::Value(value)) = attr.kind() {
            text.extend(strings(&winnow_syn::token_vec(value)).and_then(|mut s| s.pop()));
        }
    }
    let lines = text.into_iter().map(|line| {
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

/// A variant's spellings, checked for duplicates, and its help.
fn variant_names(
    variant: &Variant,
    seen: &mut Vec<(String, Ident)>,
    case: common::Case,
) -> common::Result<Info> {
    let holds_type = !matches!(variant.fields, Fields::Unit);
    let named = matches!(variant.fields, Fields::Named(_));
    let mut name = None;
    let mut alias = Vec::new();
    let mut hidden = Vec::new();
    let mut hide = false;
    let mut help = None;
    let mut about_constant = None;
    let mut deprecation = None;
    let mut stated_spec = None;
    let mut surface = None;
    let mut available_if = Vec::new();
    for raw in raw_options(&variant.attrs)? {
        if deprecation_option(&raw, &mut deprecation)? {
            continue;
        }
        let key = &raw.key;
        if key.is("name") {
            name = Some(lit_text(&raw)?);
        } else if key.is("alias") {
            alias.extend(aliases(&raw)?);
        } else if key.is("alias_hidden") {
            hidden.extend(aliases(&raw)?);
        } else if key.is("hide") {
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
            hide = true;
        } else if key.is("help") {
            match const_text(&raw)? {
                (_, Some(text)) => help = Some(text),
                (tokens, None) => about_constant = Some(tokens),
            }
        } else if key.is("long_help") {
            lit_text(&raw)?;
        } else if key.is("surface") && !named {
            surface = Some(lit_text(&raw)?);
        } else if key.is("available_if") && !named {
            available_if.extend(aliases(&raw)?);
        } else if key.is("verbatim_doc_comment") && !holds_type {
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
        } else if key.is("spec") {
            stated_spec = Some(spec_item(&raw)?);
            if !holds_type {
                return Err(item_error(
                    &raw,
                    "`spec` names the type a variant holds, and this one holds none",
                ));
            }
        } else if !named {
            return Err(error(
                key.span,
                "expected `name`, `alias`, `alias_hidden`, `hide`, `help`, `long_help`, \
                 `surface`, `available_if` or `deprecated`; a command's options, such as \
                 `validate` or `env(…)`, go on a variant with fields or on the struct it holds",
            ));
        }
    }
    let ident = &variant.ident;
    let shown = alias.len();
    let names = std::iter::once(name.unwrap_or_else(|| case.apply(&ident.to_string())))
        .chain(alias)
        .chain(hidden)
        .collect::<Vec<_>>();
    for spelling in &names {
        if let Some((_, other)) = seen.iter().find(|(n, _)| n == spelling) {
            return Err(error(
                ident.span(),
                format!("`{spelling}` is already used by `{other}`"),
            ));
        }
        seen.push((spelling.clone(), ident.clone()));
    }
    let about = match help {
        Some(text) => text
            .split("\n\n")
            .next()
            .unwrap_or_default()
            .replace('\n', " "),
        None => docs(&variant.attrs)?.0,
    };
    Ok(Info {
        names,
        shown,
        hide,
        about,
        about_constant,
        deprecation,
        stated_spec,
        surface,
        available_if,
    })
}

/// `T` in `Box<T>`.
fn boxed(ty: &Type) -> Option<&Type> {
    common::inner_of(ty, "Box")
}

fn path_type(ident: &Ident) -> Type {
    Type::Path(Path::ident(ident.clone()))
}

/// The `T` of an `#[arg(external)]` variant, `Other(Vec<T>)`; `None` for any
/// other variant.
fn external_variant(variant: &Variant) -> common::Result<Option<Type>> {
    let options = raw_options(&variant.attrs)?;
    let mut found = None;
    let mut others = Vec::new();
    for raw in &options {
        if raw.key.is("external") && raw.value.is_empty() {
            // The last one wins, as in the released derive.
            found = Some(raw);
        } else {
            others.push(raw);
        }
    }
    let Some(path) = found else {
        return Ok(None);
    };
    if let Some(&other) = others.first() {
        return Err(item_error(other, "`external` takes no other option"));
    }
    let words = match &variant.fields {
        Fields::Unnamed(fields) if fields.len() == 1 => common::inner_of(&fields[0].ty, "Vec"),
        _ => None,
    };
    words.cloned().map(Some).ok_or_else(|| {
        item_error(
            path,
            "an `external` variant holds the words in a `Vec`, as `Other(Vec<String>)`",
        )
    })
}

/// The struct a variant with named fields is parsed as. Its doc comment and
/// options not about its name become the struct's.
fn variant_struct(
    input: &DeriveInput,
    variant: &Variant,
    info: &Info,
    filed: &str,
) -> common::Result<(Ident, TokenStream2, Option<String>, Option<TokenStream2>)> {
    let Fields::Named(fields) = &variant.fields else {
        unreachable!("called for a variant with named fields");
    };
    if !input.generics.params.is_empty() {
        return Err(error(
            variant.ident.span(),
            "a variant with fields in a generic enum is not supported: hold a struct that derives `Args`",
        ));
    }
    let name = format_ident!("__{}_{}", input.ident, variant.ident);
    let mut options: Vec<TokenStream2> = Vec::new();
    let mut validate = None;
    for raw in raw_options(&variant.attrs)? {
        let key = &raw.key;
        let value: TokenStream2 = raw.value.iter().cloned().collect();
        if [
            "name",
            "alias",
            "alias_hidden",
            "hide",
            "deprecated",
            "deprecated_warn_at",
            "deprecated_remove_at",
        ]
        .iter()
        .any(|name| key.is(name))
        {
        } else if key.is("unknown_env") {
            return Err(error(
                key.span,
                "a subcommand cannot set `unknown_env`: only the struct that is parsed runs it",
            ));
        } else if key.is("validate") && !raw.value.is_empty() {
            let [TokenTree::Punct(eq), given @ ..] = raw.value else {
                return Err(item_error(&raw, "expected `=`"));
            };
            if eq.as_char() != '=' {
                return Err(item_error(&raw, "expected `=`"));
            }
            if validate
                .replace(given.iter().cloned().collect::<TokenStream2>())
                .is_some()
            {
                return Err(item_error(&raw, "`validate` is given twice"));
            }
        } else if key.is("help") {
            let about = Ident::new("about", key.span);
            options.push(quote!(#about #value));
        } else if key.is("long_help") {
            let long_about = Ident::new("long_about", key.span);
            options.push(quote!(#long_about #value));
        } else {
            options.push(raw.tokens.iter().cloned().collect());
        }
    }
    // An enum filed under another name has its variants filed under it too;
    // a variant that states its own `spec` keeps it.
    let stated = (info.stated_spec.is_none() && input.ident != filed)
        .then(|| format!("__{filed}_{}", variant.ident));
    if let Some(stated) = &stated {
        let spec = Ident::new("spec", variant.ident.span());
        options.push(quote!(#spec = #stated));
    }
    let mut attrs: Vec<Attribute> = variant
        .attrs
        .iter()
        .filter(|a| a.path == "doc")
        .cloned()
        .collect();
    let arg = quote_spanned!(variant.span=> #[arg(#(#options),*)]);
    attrs
        .extend(parse_stream(arg, attributes).map_err(|_| error(variant.span, "invalid options"))?);
    let derived = DeriveInput {
        span: variant.span,
        keyword_span: variant.span,
        attrs,
        vis: TokenStream2::new(),
        ident: name.clone(),
        generics: Generics::default(),
        data: Data::Struct(Fields::Named(fields.clone())),
    };
    let args = crate::args::expand(&derived)?;
    // The definition has no derive, so no attribute of ours or of another
    // derive of the enum: only what the compiler itself reads.
    let plain = fields.iter().map(|field: &Field| {
        let attrs = field.attrs.iter().filter(|a| a.path == "cfg");
        let ident = field.ident.as_ref().expect("a named field");
        let ty = type_tokens(&field.ty);
        quote!(#(#attrs)* #ident: #ty)
    });
    let tokens = quote! {
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        struct #name { #(#plain),* }
        #args
    };
    Ok((name, tokens, stated, validate))
}

fn generic_param_tokens(
    param: &GenericParam,
    lifetimes: &std::collections::HashSet<String>,
) -> TokenStream2 {
    match param {
        GenericParam::Lifetime {
            ident: l, bounds, ..
        } => {
            let l = lifetime_tokens(l);
            if bounds.is_empty() {
                l
            } else {
                let bounds = bounds.iter().map(|b| bound_tokens(b, lifetimes));
                quote!(#l : #(#bounds)+*)
            }
        }
        GenericParam::Type { ident, bounds, .. } => {
            if bounds.is_empty() {
                quote!(#ident)
            } else {
                let bounds = bounds.iter().map(|b| bound_tokens(b, lifetimes));
                quote!(#ident : #(#bounds)+*)
            }
        }
        GenericParam::Const { ident, ty, .. } => {
            let ty = type_tokens(ty);
            quote!(const #ident : #ty)
        }
    }
}

/// `Run` or `RunAsync` for an enum of subcommands.
fn run_impl(input: &DeriveInput, runs: Runs, held: &[(Ident, Type, bool)]) -> TokenStream2 {
    if held.is_empty() {
        return quote!();
    }
    let name = &input.ident;
    let (_, ty_generics, _) = common::split_for_impl(&input.generics);
    let lifetimes = lifetime_names(Some(&input.generics));
    let params = input
        .generics
        .params
        .iter()
        .map(|p| generic_param_tokens(p, &lifetimes));
    let (the_trait, method) = match runs {
        Runs::Sync => (quote!(::winnow_args::run::Run), quote!(run)),
        Runs::Async => (quote!(::winnow_args::run::RunAsync), quote!(run_async)),
    };
    let bounds = held.iter().map(|(_, ty, _)| {
        let ty = type_tokens(ty);
        quote!(#ty : #the_trait<__C, Output = __O>)
    });
    let own_bounds = input
        .generics
        .where_clause
        .iter()
        .flat_map(|clause| clause.predicates.iter())
        .map(|p| where_predicate_tokens_with(p, &lifetimes));
    let arms = held.iter().map(|(ident, ty, is_boxed)| {
        let ty = type_tokens(ty);
        let command = match is_boxed {
            true => quote!(*__command),
            false => quote!(__command),
        };
        let call = quote!(<#ty as #the_trait<__C>>::#method(#command, __context));
        match runs {
            Runs::Sync => quote!(Self::#ident(__command) => #call,),
            Runs::Async => quote!(Self::#ident(__command) => #call.await,),
        }
    });
    let function = match runs {
        Runs::Sync => quote!(fn run(self, __context: __C) -> Self::Output),
        Runs::Async => quote!(async fn run_async(self, __context: __C) -> Self::Output),
    };
    quote! {
        #[automatically_derived]
        #[allow(clippy::future_not_send)]
        impl<#(#params,)* __C, __O> #the_trait<__C> for #name #ty_generics
        where
            #(#own_bounds,)*
            #(#bounds,)*
        {
            type Output = __O;

            #function {
                match self {
                    #(#arms)*
                }
            }
        }
    }
}

/// One `match` on the subcommand's name; the variant's `Args` parses the rest.
pub fn expand(input: &DeriveInput) -> common::Result<TokenStream2> {
    let Data::Enum(data) = &input.data else {
        return common::fail(input.span, "`Subcommand` can only be derived for enums");
    };
    let mut options = EnumOptions::default();
    let case = enum_options(input, &mut options)?;
    let EnumOptions { runs, multicall } = options;
    let mut names: Vec<(String, Ident)> = Vec::new();
    let mut arms = Vec::new();
    let mut patterns = Vec::new();
    let mut negatives = Vec::new();
    let mut signeds = Vec::new();
    let mut subs = Vec::new();
    let mut held: Vec<(Ident, Type, bool)> = Vec::new();
    let mut structs = Vec::new();
    let mut external: Option<(Ident, Type)> = None;
    let filed = common::filed(input)?;
    #[cfg(doc_fragments)]
    let spec = crate::spec::Spec::current(input.ident.span())?;
    #[cfg(doc_fragments)]
    let identity = spec.identity(&filed);
    #[cfg(not(doc_fragments))]
    let identity = filed.clone();
    #[cfg(doc_fragments)]
    let spec_on = spec.on();
    #[cfg(doc_fragments)]
    let mut spec_variants = Vec::new();
    #[cfg(doc_fragments)]
    let mut spec_checks = Vec::new();
    #[cfg(not(doc_fragments))]
    let spec_checks: Vec<TokenStream2> = Vec::new();

    for variant in data {
        let ident = &variant.ident;
        if let Some(ty) = external_variant(variant)? {
            if runs.is_some() {
                return Err(error(
                    ident.span(),
                    "`run` calls the type a variant holds, and an `external` variant holds words",
                ));
            }
            if external.replace((ident.clone(), ty)).is_some() {
                return Err(error(ident.span(), "one variant at most is `external`"));
            }
            continue;
        }
        let info = variant_names(variant, &mut names, case)?;
        let pattern = common::byte_patterns(info.names.iter().map(String::as_str));
        let primary = Literal::string(&info.names[0]);
        let fields_of = match &variant.fields {
            Fields::Named(_) => Some(variant_struct(input, variant, &info, &filed)?),
            _ => None,
        };
        #[cfg(doc_fragments)]
        let fields_of_stated = fields_of
            .as_ref()
            .and_then(|(_, _, stated, _)| stated.clone());
        let inner = match &variant.fields {
            Fields::Unnamed(fields) if fields.len() == 1 => {
                let ty = &fields[0].ty;
                boxed(ty).unwrap_or(ty).clone()
            }
            Fields::Named(_) => path_type(&fields_of.as_ref().expect("a struct for the fields").0),
            _ => path_type(ident),
        };
        let has_inner = !matches!(variant.fields, Fields::Unit);
        if has_inner {
            for name in &info.names {
                let name = Literal::byte_string(name.as_bytes());
                let ty = type_tokens(&inner);
                negatives.push(quote!((#name, <#ty as ::winnow_args::Args>::NEGATIVE_FIRST)));
                signeds.push(quote!((#name, <#ty as ::winnow_args::Args>::SIGNED_FIRST)));
            }
        }
        let mut validate = None;
        if let Some((_, tokens, _, check)) = fields_of {
            structs.push(tokens);
            validate = check;
            if runs.is_some() {
                return Err(error(
                    ident.span(),
                    "`run` calls the type a variant holds, and this variant has fields of its own",
                ));
            }
        }
        match &variant.fields {
            Fields::Unnamed(fields) if fields.len() == 1 => {
                let is_boxed = boxed(&fields[0].ty).is_some();
                held.push((ident.clone(), inner.clone(), is_boxed));
            }
            Fields::Named(_) => {}
            _ if runs.is_some() => {
                return Err(error(
                    ident.span(),
                    "`run` calls the type a variant holds, and this variant holds none",
                ));
            }
            _ => {}
        }
        let unit_long_about = match has_inner {
            true => None,
            false => {
                let (doc, long_doc) = docs(&variant.attrs)?;
                Some(if doc == info.about {
                    long_doc
                } else {
                    info.about.clone()
                })
            }
        };
        #[cfg(doc_fragments)]
        if spec_on {
            let ty = if has_inner {
                let stated = info.stated_spec.clone().or(fields_of_stated.clone());
                let name = spec.spec_type(stated, &inner)?;
                spec_checks.extend(crate::spec::spec_filed(
                    &input.generics,
                    quote!(Args),
                    &inner,
                    &name,
                ));
                Some(name)
            } else {
                None
            };
            let deprecated = info.deprecation.as_ref().map(|doc| {
                (
                    doc.message.clone(),
                    doc.warn_at.clone(),
                    doc.remove_at.clone(),
                )
            });
            spec_variants.push(crate::spec::VariantDoc {
                name: info.names[0].clone(),
                aliases: info.names[1..=info.shown].to_vec(),
                hidden_aliases: info.names[info.shown + 1..].to_vec(),
                about: info.about.clone(),
                long_about: unit_long_about.clone().unwrap_or_default(),
                hide: info.hide,
                surface: info.surface.clone(),
                available_if: info.available_if.clone(),
                ty,
                deprecated,
            });
        }
        let inner_tokens = type_tokens(&inner);
        let command = match has_inner {
            true => quote!(<#inner_tokens as ::winnow_args::Args>::HELP),
            false => {
                let (about, long_about) = match &info.about_constant {
                    Some(c) => {
                        let shown = quote!(::winnow_args::__text!(@expr #c));
                        (shown.clone(), shown)
                    }
                    None => (
                        common::text(&info.about),
                        common::text(unit_long_about.as_deref().unwrap_or_default()),
                    ),
                };
                quote!(&::winnow_args::help::Command {
                    about: #about,
                    long_about: #long_about,
                    help_flag: true,
                    help_short: true,
                    ..::winnow_args::help::Command::EMPTY
                })
            }
        };
        let about = match (&info.about_constant, has_inner, info.about.is_empty()) {
            (Some(c), _, _) => quote!(::winnow_args::__text!(@expr #c)),
            (None, true, true) => quote!(<#inner_tokens as ::winnow_args::Args>::HELP.about),
            _ => common::text(&info.about),
        };
        let shown = &info.names[1..=info.shown];
        let all = &info.names;
        let hide = info.hide;
        let deprecated = deprecation_tokens(info.deprecation.as_ref());
        subs.push(quote! {
            ::winnow_args::help::Sub {
                name: #primary,
                aliases: &[#(#shown),*],
                names: &[#(#all),*],
                command: #command,
                about: #about,
                hide: #hide,
                deprecated: #deprecated,
            }
        });
        let read_payload = quote! {
            |__item| match __item {
                Self::#ident(__read) => {
                    let _ = __read;
                }
                #[allow(unreachable_patterns)]
                _ => {}
            }
        };
        let parse = match &variant.fields {
            Fields::Unit => {
                let index = subs.len() - 1;
                quote! {
                    __wa::finish_with(
                        __input,
                        __globals,
                        <Self as ::winnow_args::Args>::HELP.subcommands[#index].command,
                    )
                    .map(|()| Self::#ident)
                }
            }
            Fields::Unnamed(fields) if fields.len() == 1 => {
                let ty = &fields[0].ty;
                let ty_tokens = type_tokens(ty);
                match boxed(ty) {
                    Some(inner) => {
                        let inner_tokens = type_tokens(inner);
                        let guard = common::no_unknown_env(inner, "a subcommand", &input.generics);
                        quote! {{
                            #guard
                            <#inner_tokens as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                                .map(|v| Self::#ident(::std::boxed::Box::new(v)))
                                .inspect(#read_payload)
                        }}
                    }
                    None => {
                        let guard = common::no_unknown_env(ty, "a subcommand", &input.generics);
                        quote! {{
                            #guard
                            <#ty_tokens as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                                .map(Self::#ident)
                                .inspect(#read_payload)
                        }}
                    }
                }
            }
            Fields::Named(named) => {
                let ty = &inner_tokens;
                let names: Vec<_> = named.iter().map(|f| f.ident.as_ref().unwrap()).collect();
                let check = validate.as_ref().map(|path| {
                    quote! {
                        .and_then(|__built| {
                            (#path)(&__built)?;
                            ::core::result::Result::Ok(__built)
                        })
                    }
                });
                quote! {
                    <#ty as ::winnow_args::Args>::parse_argv_with(__input, __globals)
                        .map(|#ty { #(#names),* }| Self::#ident { #(#names),* })
                        #check
                }
            }
            _ => {
                return Err(error(
                    variant.span,
                    "a subcommand variant is a unit, holds one `Args` type or has named fields",
                ));
            }
        };
        let record = info.deprecation.as_ref().map(|_| {
            quote! {
                if let ::core::option::Option::Some(__deprecation) = #deprecated {
                    __wa::deprecated_command(__name, __deprecation);
                }
            }
        });
        arms.push(quote!(#pattern => { #record (#parse).map_err(|e| e.within(#primary)) },));
        patterns.push(pattern);
    }
    let (about_text, long_about_text) = docs(&input.attrs)?;
    let about = common::text(&about_text);
    let long_about = common::text(&long_about_text);
    #[cfg(doc_fragments)]
    if spec_on {
        crate::spec::write_subcommands(
            &spec,
            &filed,
            &crate::spec::SubsDoc {
                about: &about_text,
                long_about: &long_about_text,
                variants: &spec_variants,
                external: external.is_some(),
                multicall,
            },
        )?;
    }

    let has_external = external.is_some();
    let (external_const, external_arm, external_word) = match &external {
        Some((ident, ty)) => {
            let ty = type_tokens(ty);
            (
                quote!(
                    const EXTERNAL: bool = true;
                ),
                quote! {
                    _ => __wa::external::<#ty>(__name, __input, "<COMMAND>").map(Self::#ident),
                },
                quote! {
                    if !__word.after_separator {
                        return <Self as __wa::Subcommand>::parse_subcommand(
                            &**__word.value, __input, __globals,
                        );
                    }
                },
            )
        }
        None => (
            quote!(),
            quote! {
                _ => ::core::result::Result::Err(__wa::Error::unexpected_arg(
                    __input.offset(),
                    ::std::string::String::from_utf8_lossy(__name),
                )),
            },
            quote!(),
        ),
    };
    let has_body = match patterns.is_empty() {
        true => quote!(false),
        false => quote!(matches!(__name, #(#patterns)|*)),
    };
    let negative_first = (!negatives.is_empty()).then(|| {
        quote! {
            const NEGATIVE_FIRST: &'static [(&'static [u8], bool)] = &[#(#negatives),*];
        }
    });
    let signed_first = (!signeds.is_empty()).then(|| {
        quote! {
            const SIGNED_FIRST: &'static [(&'static [u8], bool)] = &[#(#signeds),*];
        }
    });
    let name = &input.ident;
    let (impl_generics, ty_generics, where_clause) = common::split_for_impl(&input.generics);
    let run_impl = runs.map(|runs| run_impl(input, runs, &held));
    let multicall = match multicall {
        true => quote!(true),
        false => quote!(false),
    };
    Ok(quote! {
        #(#structs)*
        #(#spec_checks)*
        #run_impl
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Subcommand for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;
            #external_const

            #[inline]
            fn has(__name: &[u8]) -> bool {
                #has_body
            }

            #negative_first
            #signed_first

            fn parse_subcommand(
                __name: &[u8],
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                match __name {
                    #(#arms)*
                    #external_arm
                }
            }
        }

        #[automatically_derived]
        impl #impl_generics ::winnow_args::Args for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;

            #[inline(never)]
            fn help_data() -> &'static ::winnow_args::help::Command {
                <Self as ::winnow_args::Args>::HELP
            }

            const HELP: &'static ::winnow_args::help::Command = &::winnow_args::help::Command {
                about: #about,
                long_about: #long_about,
                subcommands: &[#(#subs),*],
                subcommand_required: true,
                help_flag: true,
                help_short: true,
                multicall: #multicall,
                external_subcommands: #has_external,
                ..::winnow_args::help::Command::EMPTY
            };

            fn parse_argv_with(
                __input: &mut ::winnow_args::Argv<'_>,
                __globals: &mut dyn ::winnow_args::Globals,
            ) -> ::core::result::Result<Self, ::winnow_args::Error> {
                use ::winnow_args::__private as __wa;
                let __help = <Self as ::winnow_args::Args>::HELP;
                loop {
                    if __input.is_empty() {
                        return ::core::result::Result::Err(
                            __wa::Error::missing_subcommand(__input.offset()),
                        );
                    }
                    let __arg = __wa::arg(__input)?;
                    match __arg {
                        __wa::Arg::Word(__word) => {
                            if <Self as __wa::Subcommand>::has(&**__word.value) {
                                return <Self as __wa::Subcommand>::parse_subcommand(
                                    &**__word.value, __input, __globals,
                                );
                            }
                            if &**__word.value == b"help" {
                                return ::core::result::Result::Err(__wa::help_word(__help, __input));
                            }
                            #external_word
                        }
                        __wa::Arg::Long(_) | __wa::Arg::Short(_)
                            if __globals.bind(&__arg, __input)? =>
                        {
                            continue;
                        }
                        __wa::Arg::Long(__flag) if __flag.name == b"help" => {
                            return ::core::result::Result::Err(__wa::Error::help(__help, true));
                        }
                        __wa::Arg::Short(__flag) if __flag.letter == 'h' => {
                            return ::core::result::Result::Err(__wa::Error::help(__help, false));
                        }
                        _ => {}
                    }
                    return ::core::result::Result::Err(__arg.unexpected());
                }
            }
        }
    })
}
