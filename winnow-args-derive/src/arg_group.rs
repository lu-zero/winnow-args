//! `ArgGroup` derive: one enum's variants as a group's related flags.
//!
//! Written against winnow-syn's native AST and emit APIs, as the other derives
//! of this crate: attributes are read from `winnow_syn::attrs`, variants and
//! fields from `winnow_syn::derive`, and the expansion is built with `quote!`.

use proc_macro2::{Delimiter, Span, TokenStream as TokenStream2, TokenTree};
use quote::quote;
use winnow::Parser;
use winnow::stream::Stream;
use winnow_syn::derive::{Data, DeriveInput, Fields};
use winnow_syn::emit::type_tokens;
use winnow_syn::generics::GenericParam;
use winnow_syn::ty::Type;
use winnow_syn::{P, Tokens};

use crate::common::{self, Case, Error, Result};
use crate::grammar;

/// What a member variant's `#[arg(...)]` options say.
#[derive(Default)]
struct MemberOpts {
    long: Option<String>,
    short: Option<char>,
    alias: Vec<String>,
    visible: Vec<String>,
    value_name: Option<String>,
    help: Option<String>,
    long_help: Option<String>,
    hide: bool,
}

/// The span of a variant: its first attribute's `#`, or its name.  This is
/// where the released derive's `variant.span()` points on a stable compiler,
/// which keeps only a node's first token.
fn variant_span(variant: &winnow_syn::derive::Variant) -> Span {
    variant
        .attrs
        .first()
        .map(|attr| attr.span())
        .unwrap_or(variant.span)
}

/// The span of a generic parameter.
fn param_span(param: &GenericParam) -> Span {
    match param {
        GenericParam::Lifetime { ident, .. }
        | GenericParam::Type { ident, .. }
        | GenericParam::Const { ident, .. } => ident.span(),
    }
}

/// `T` in `Box<T>`.
fn boxed(ty: &Type) -> Option<&Type> {
    common::inner_of(ty, "Box")
}

fn lit_str(text: &str) -> TokenStream2 {
    let literal = proc_macro2::Literal::string(text);
    quote!(#literal)
}

fn lit_char(c: char) -> TokenStream2 {
    let literal = proc_macro2::Literal::character(c);
    quote!(#literal)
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

fn text(prose: &str) -> TokenStream2 {
    common::text(prose)
}

/// A variant's options, as written.
fn member_options(variant: &winnow_syn::derive::Variant) -> Result<MemberOpts> {
    let mut opts = MemberOpts::default();
    for raw in grammar::raw_options(&variant.attrs)? {
        let key = &raw.key;
        if key.is("long") {
            opts.long = Some(lit_text(&raw)?);
        } else if key.is("short") {
            opts.short = Some(raw.char_value().ok_or_else(|| {
                if raw.eq_value().is_none() {
                    Error::new(raw.key.span, grammar::takes_value_message(&raw.key, "'x'"))
                } else {
                    Error::new(raw.value_span(), "expected character literal")
                }
            })?);
        } else if key.is("alias") || key.is("visible_alias") {
            let names = aliases(&raw)?;
            if key.is("alias") {
                opts.alias.extend(names);
            } else {
                opts.visible.extend(names);
            }
        } else if key.is("value_name") {
            opts.value_name = Some(lit_text(&raw)?);
        } else if key.is("help") || key.is("long_help") {
            let said = lit_text(&raw)?;
            if key.is("help") {
                opts.help = Some(said);
            } else {
                opts.long_help = Some(said);
            }
        } else if key.is("hide") {
            // The released derive reads no value here, so its option loop
            // fails on one with syn's separator error.
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
            opts.hide = true;
        } else {
            return Err(Error::new(
                raw.span(),
                "expected `long`, `short`, `alias`, `visible_alias`, `value_name`, \
                 `help`, `long_help` or `hide`",
            ));
        }
    }
    Ok(opts)
}

/// The text of an option's value, as the released derive's `lit_text` reads
/// it: a string literal or `env!("VAR")`, read at derive time.  Anything
/// else errors with TEXT_EXPECTED at the value; a token left over after the
/// text errors with syn's separator error, as the released derive's option
/// loop reports it.
fn lit_text(raw: &grammar::Raw<'_>) -> Result<String> {
    let Some(value) = raw.eq_value() else {
        return Err(Error::new(
            raw.key.span,
            grammar::takes_value_message(&raw.key, "\"…\""),
        ));
    };
    let mut input = Tokens::new(value);
    let span = input.first().map_or(raw.key.span, token_span);
    match grammar::text_only.parse_next(&mut input) {
        Ok(text) if input.is_empty() => Ok(text),
        Ok(_) => {
            let at = input.first().map_or(raw.key.span, token_span);
            Err(Error::new(at, "expected `,`"))
        }
        Err(error) if !error.is_cut() => Err(Error::new(span, grammar::TEXT_EXPECTED)),
        Err(error) => Err(common::parse_error(error)),
    }
}

/// The names of `alias = "x"` or `alias("x", "y")`, as the released derive's
/// `aliases` reads them: one text, or a parenthesized list of texts.
fn aliases(raw: &grammar::Raw<'_>) -> Result<Vec<String>> {
    match raw.value {
        [TokenTree::Group(group)] if group.delimiter() == Delimiter::Parenthesis => {
            let tokens = winnow_syn::token_vec(group.stream());
            let mut input = Tokens::new(&tokens);
            let mut names = Vec::new();
            loop {
                if input.is_empty() {
                    return Ok(names);
                }
                names.push(alias_name(&mut input).map_err(common::parse_error)?);
                let after = input.checkpoint();
                if P(',').parse_next(&mut input).is_err() {
                    input.reset(&after);
                    if input.is_empty() {
                        return Ok(names);
                    }
                    let span = input.first().map_or_else(Span::call_site, token_span);
                    return Err(Error::new(span, "expected `,`"));
                }
            }
        }
        _ => lit_text(raw).map(|name| vec![name]),
    }
}

/// One name in an `alias(..)` list: a string literal or `env!("VAR")`.
fn alias_name(input: &mut Tokens<'_>) -> winnow_syn::Result<String> {
    let span = input.first().map_or_else(Span::call_site, token_span);
    match grammar::text_only.parse_next(input) {
        Ok(name) => Ok(name),
        Err(error) if !error.is_cut() => grammar::fail(span, grammar::TEXT_EXPECTED),
        Err(error) => Err(error),
    }
}

/// The span syn gives a token in an error: a group's opening delimiter,
/// which rustc underlines alone, not the whole group.
fn token_span(token: &TokenTree) -> Span {
    match token {
        TokenTree::Group(group) => group.span_open(),
        _ => token.span(),
    }
}

/// Syn's separator error at an option's value: the released derive reads no
/// value there, so its option loop fails on one with "expected `,`".
fn separator_error(raw: &grammar::Raw<'_>) -> Error {
    let span = raw.value.first().map_or(raw.key.span, token_span);
    Error::new(span, "expected `,`")
}

/// `#[derive(ArgGroup)]`: the trait impl the `Args` derive reads the members
/// from, all `const` or `fn` so a holding struct's tables stay `static`.
pub fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    let Data::Enum(variants) = &input.data else {
        return Err(Error::new(
            input.keyword_span,
            "`ArgGroup` can only be derived for enums",
        ));
    };
    if let Some(param) = input.generics.params.first() {
        return Err(Error::new(
            input.generics.open.unwrap_or_else(|| param_span(param)),
            "`ArgGroup` cannot be derived for a generic enum",
        ));
    }
    let ident = &input.ident;
    let mut group_name = None;
    for raw in grammar::raw_options(&input.attrs)? {
        if raw.key.is("name") {
            group_name = Some(lit_text(&raw)?);
        } else if raw.key.is("spec") {
            // `filed` reads the name; read the value here too, so a bad one
            // errors here.
            lit_text(&raw)?;
        } else {
            return Err(Error::new(
                raw.key.span,
                "expected `name = \"…\"` or `spec = \"…\"`",
            ));
        }
    }
    let group_name = group_name.unwrap_or_else(|| Case::Kebab.apply(&ident.to_string()));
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
    let mut spec_items = Vec::new();
    #[cfg(doc_fragments)]
    let mut spec_checks = Vec::new();
    #[cfg(not(doc_fragments))]
    let spec_checks: Vec<TokenStream2> = Vec::new();
    let mut seen: Vec<(String, String)> = Vec::new();
    let mut members = Vec::new();
    let mut displays = Vec::new();
    let mut items = Vec::new();
    let mut long_arms = Vec::new();
    let mut short_arms = Vec::new();
    let mut build_arms = Vec::new();
    for variant in variants {
        let vident = &variant.ident;
        let opts = member_options(variant)?;
        let MemberOpts {
            long,
            short,
            alias,
            visible,
            value_name,
            help,
            long_help,
            hide,
        } = opts;
        let (takes_value, payload) = match &variant.fields {
            Fields::Unit => (false, None),
            Fields::Unnamed(f) if f.len() == 1 => {
                let ty = &f[0].ty;
                (true, Some(boxed(ty).unwrap_or(ty).clone()))
            }
            _ => {
                return Err(Error::new(
                    variant_span(variant),
                    "an `ArgGroup` variant is a switch or holds one value, `Output(PathBuf)`",
                ));
            }
        };
        let canonical = long.unwrap_or_else(|| Case::Kebab.apply(&vident.to_string()));
        let mut longs = vec![canonical.clone()];
        longs.extend(alias.iter().cloned());
        longs.extend(visible.iter().cloned());
        for l in &longs {
            if let Some((_, other)) = seen.iter().find(|(n, _)| n == l) {
                return Err(Error::new(
                    vident.span(),
                    format!("`--{l}` is already used by `{other}`"),
                ));
            }
            seen.push((l.clone(), vident.to_string()));
        }
        if let Some(c) = short {
            let key = format!("-{c}");
            if seen.iter().any(|(n, _)| n == &key) {
                return Err(Error::new(vident.span(), format!("`-{c}` is already used")));
            }
            seen.push((key, vident.to_string()));
        }
        // A member always has its canonical long, so the display is a long.
        let display = format!("--{}", longs[0]);
        if longs.iter().any(|l| l == "help") || short == Some('h') {
            return Err(Error::new(
                vident.span(),
                "a member cannot name the help flag (`--help` or `-h`), which prints help: \
                 choose another spelling",
            ));
        }
        let i = members.len();
        let display_lit = lit_str(&display);
        displays.push(display_lit.clone());
        members.push(quote! {
            ::winnow_args::__private::GroupMember {
                takes_value: #takes_value,
                display: #display_lit,
            }
        });
        for l in &longs {
            let lit = proc_macro2::Literal::byte_string(l.as_bytes());
            long_arms.push(quote!(#lit => ::core::option::Option::Some(#i),));
        }
        if let Some(c) = short {
            let lit = lit_char(c);
            short_arms.push(quote!(#lit => ::core::option::Option::Some(#i),));
        }
        let build = match &payload {
            None => quote!(::core::result::Result::Ok(Self::#vident)),
            Some(ty) => {
                let ty = type_tokens(ty);
                quote! {{
                    let __v = value.ok_or_else(|| -> ::winnow_args::error::BoxError {
                        "a value was expected".into()
                    })?;
                    let __b: &::winnow_args::BStr = ::winnow_args::BStr::new(__v);
                    <#ty as ::winnow_args::FromArg>::from_arg(__b).map(Self::#vident)
                }}
            }
        };
        build_arms.push(quote!(#i => #build,));
        // One help row a variant, as a field's `help_item` makes it.
        let (doc, _) = crate::args::docs(&variant.attrs, false)?;
        let about = help.unwrap_or_else(|| {
            doc.split("\n\n")
                .next()
                .unwrap_or_default()
                .replace('\n', " ")
        });
        let long_about = long_help.unwrap_or(doc);
        let help_t = text(&about);
        let long_help_t = text(&long_about);
        let short_lit = opt_char(short);
        let long_lit = opt_str(Some(&longs[0]));
        let alias_lits: Vec<TokenStream2> = alias.iter().map(|l| lit_str(l)).collect();
        let visible_lits: Vec<TokenStream2> = visible.iter().map(|l| lit_str(l)).collect();
        let value_name_t = if takes_value {
            opt_str(value_name.as_deref().or(Some("VALUE")))
        } else {
            quote!(::core::option::Option::None)
        };
        let (choices, hint) = match &payload {
            Some(ty) => {
                let ty = type_tokens(ty);
                (
                    quote!(<#ty as ::winnow_args::FromArg>::CHOICES),
                    quote!(<#ty as ::winnow_args::FromArg>::HINT),
                )
            }
            None => (quote!(&[]), quote!(::winnow_args::complete::Hint::Nothing)),
        };
        #[cfg(doc_fragments)]
        if spec_on {
            let value_ty = payload.as_ref();
            spec_checks.extend(spec.spec_check(&input.generics, value_ty, None));
            spec_items.push(crate::spec::ItemDoc {
                short,
                long: longs.first().cloned(),
                aliases: alias.clone(),
                visible_aliases: visible.clone(),
                value_name: takes_value
                    .then(|| value_name.clone().unwrap_or_else(|| "VALUE".to_owned())),
                help: about.clone(),
                long_help: long_about.clone(),
                hide,
                choices_ty: value_ty.and_then(|ty| spec.type_path(ty)),
                ..crate::spec::ItemDoc::default()
            });
        }
        items.push(quote! {
            ::winnow_args::help::Item {
                short: #short_lit,
                long: #long_lit,
                aliases: &[#(#alias_lits),*],
                visible_aliases: &[#(#visible_lits),*],
                negate: ::core::option::Option::None,
                value_name: #value_name_t,
                value_names: &[],
                help: #help_t,
                long_help: #long_help_t,
                heading: ::core::option::Option::None,
                hide: #hide,
                positional: false,
                required: false,
                multiple: false,
                trailing: false,
                stop_flags: false,
                default: ::core::option::Option::None,
                env: ::core::option::Option::None,
                choices: #choices,
                choice_help: ::core::option::Option::None,
                hide_choices: false,
                choices_open: false,
                deprecated: ::core::option::Option::None,
                require_equals: false,
                global: false,
                more_shorts: &[],
                plus: ::core::option::Option::None,
                optional_value: false,
                values: 1,
                more_values: false,
                hint: #hint,
                complete: ::core::option::Option::None,
                admonitions: &[],
                warning: "",
                no_flag: false,
                env_names: &[],
            }
        });
    }
    if members.is_empty() {
        return Err(Error::new(
            input.keyword_span,
            "an `ArgGroup` enum has at least one variant",
        ));
    }
    if members.len() > 128 {
        return Err(Error::new(
            input.keyword_span,
            "an `ArgGroup` enum has at most 128 variants: the seen-member bits are a u128",
        ));
    }
    let name_lit = lit_str(&group_name);
    #[cfg(doc_fragments)]
    if spec_on {
        crate::spec::write_group(&spec, &filed, &spec_items)?;
    }
    Ok(quote! {
        #(#spec_checks)*
        impl ::winnow_args::ArgGroup for #ident {
            const NAME: &'static str = #name_lit;
            const SPEC: &'static str = #identity;
            const MEMBERS: &'static [::winnow_args::__private::GroupMember] = &[#(#members),*];
            const DISPLAYS: &'static [&'static str] = &[#(#displays),*];
            const ITEMS: &'static [::winnow_args::help::Item] = &[#(#items),*];

            fn member_by_long(name: &[u8]) -> ::core::option::Option<usize> {
                match name {
                    #(#long_arms)*
                    _ => ::core::option::Option::None,
                }
            }

            fn member_by_short(letter: char) -> ::core::option::Option<usize> {
                match letter {
                    #(#short_arms)*
                    _ => ::core::option::Option::None,
                }
            }

            fn from_member(
                member: usize,
                value: ::core::option::Option<&[u8]>,
            ) -> ::core::result::Result<Self, ::winnow_args::error::BoxError> {
                match member {
                    #(#build_arms)*
                    _ => ::core::result::Result::Err("no such member".into()),
                }
            }
        }
    })
}
