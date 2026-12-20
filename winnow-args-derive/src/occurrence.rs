//! `Occurrence`: the flags and words a sequence consumes, derived with only
//! winnow-syn's native AST/emit APIs and `crate::common` helpers.
//!
//! A `from_arg` match on long names and on short/plus letters, a `from_word`
//! for the positional variant, and help items for everything the user may
//! write. Values are converted with `FromArg`; `Spanned<T>` also records the
//! word's offset and whether its value was attached.

use proc_macro2::{Delimiter, Literal, Span, TokenStream as TokenStream2, TokenTree};
use quote::quote;
use std::collections::HashMap;
use winnow::Parser;
use winnow::stream::Stream;
use winnow_syn::{P, Tokens};

use crate::grammar::{self, Raw, raw_options};
use winnow_syn::derive::{Data, DeriveInput, Fields, Variant};
use winnow_syn::emit::{type_tokens, unraw};
use winnow_syn::ty::Type;

use crate::common::{self, Error, Result};

/// How a variant whose `plus` equals its `short` holds the sign of `-x`/`+x`.
#[derive(Clone, Copy, PartialEq)]
enum Sign {
    None,
    /// `V(bool)`.
    Alone,
    /// `V(bool, T)`.
    Pair,
    /// `V((bool, T))`.
    Tuple,
}

pub fn expand(input: &DeriveInput) -> Result<TokenStream2> {
    let Data::Enum(variants) = &input.data else {
        return common::fail(input.span, "`Occurrence` can only be derived for enums");
    };
    let (mut long_arms, mut short_arms, mut plus_arms) = (Vec::new(), Vec::new(), Vec::new());
    let (mut single_dash, mut prefixes): (Vec<String>, Vec<u8>) = (Vec::new(), Vec::new());
    let mut letters: Vec<TokenStream2> = Vec::new();
    let (mut word, mut unknown, mut bundle) = (None, None, None);
    let mut seen: HashMap<String, winnow_syn::Ident> = HashMap::new();
    let mut help_items: Vec<TokenStream2> = Vec::new();
    let (mut enum_hyphen_values, mut enum_keep_equals) = (false, false);
    #[cfg(doc_fragments)]
    let spec = crate::spec::Spec::current(input.ident.span())?;
    #[cfg(doc_fragments)]
    let spec_on = spec.on();
    #[cfg(doc_fragments)]
    let mut spec_rows = Vec::new();
    #[cfg(doc_fragments)]
    let mut spec_checks = Vec::new();
    #[cfg(not(doc_fragments))]
    let spec_checks: Vec<TokenStream2> = Vec::new();

    // Options on the enum are defaults for every value-taking variant.
    for raw in raw_options(&input.attrs)? {
        let key = &raw.key;
        if key.is("allow_hyphen_values") {
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
            enum_hyphen_values = true;
        } else if key.is("keep_equals") {
            if !raw.value.is_empty() {
                return Err(separator_error(&raw));
            }
            enum_keep_equals = true;
        } else if key.is("spec") {
            // `filed` reads the name; read the value here too, so a bad one
            // errors here.
            lit_text(&raw)?;
        } else {
            return Err(meta_error(
                &raw,
                "expected `allow_hyphen_values`, `keep_equals` or `spec`",
            ));
        }
    }

    for variant in variants {
        // A flag takes no value: one is syn's separator error at it.
        let flag = |item: &Raw<'_>, set: &mut bool| -> Result<()> {
            if !item.value.is_empty() {
                return Err(separator_error(item));
            }
            *set = true;
            Ok(())
        };
        let ident = &variant.ident;
        let (mut short, mut plus): (Option<char>, Option<char>) = (None, None);
        let (mut longs, mut visible): (Vec<String>, Vec<String>) = (Vec::new(), Vec::new());
        let mut positional = false;
        let (mut two_dashes, mut prefix, mut value_name) = (false, false, None);
        let (mut hyphen_values, mut negative_numbers, mut numeric_numbers) =
            (enum_hyphen_values, false, false);
        let (mut require_equals, mut default_missing) = (false, None);
        let mut keep_equals = enum_keep_equals;
        let mut detached_only = false;
        let (mut skip, mut is_unknown, mut is_bundle) = (false, false, false);
        #[cfg(doc_fragments)]
        let mut stated: Option<String> = None;

        for raw in raw_options(&variant.attrs)? {
            let item = &raw;
            match item.key.to_string().as_str() {
                "allow_hyphen_values" => flag(item, &mut hyphen_values)?,
                "allow_negative_numbers" => flag(item, &mut negative_numbers)?,
                "numeric" => flag(item, &mut numeric_numbers)?,
                "require_equals" => flag(item, &mut require_equals)?,
                "keep_equals" => flag(item, &mut keep_equals)?,
                "detached_only" => flag(item, &mut detached_only)?,
                "default_missing" => default_missing = Some(lit_text(item)?),
                "skip" => flag(item, &mut skip)?,
                "bundle" => flag(item, &mut is_bundle)?,
                "unknown" => flag(item, &mut is_unknown)?,
                "short" => {
                    if short.is_some() {
                        return Err(Error::new(
                            item.key.span,
                            "an `Occurrence` variant has one `short`",
                        ));
                    }
                    short = Some(item.char_value().ok_or_else(|| {
                        if item.eq_value().is_none() {
                            meta_error(item, grammar::takes_value_message(&item.key, "'x'"))
                        } else {
                            meta_error(item, "expected character literal")
                        }
                    })?);
                }
                "plus" => {
                    if plus.is_some() {
                        return Err(Error::new(
                            item.key.span,
                            "an `Occurrence` variant has one `plus`",
                        ));
                    }
                    plus = Some(item.char_value().ok_or_else(|| {
                        if item.eq_value().is_none() {
                            meta_error(item, grammar::takes_value_message(&item.key, "'+'"))
                        } else {
                            meta_error(item, "expected character literal")
                        }
                    })?);
                }
                "long" => {
                    if item.eq_value().is_some() {
                        longs.push(lit_text(item)?);
                    } else if item.value.is_empty() {
                        longs.push(common::Case::Kebab.apply(unraw(&ident.to_string())));
                    } else {
                        // A group the reference leaves unread, so its option
                        // loop fails on it with syn's separator error.
                        return Err(separator_error(item));
                    }
                }
                "alias" => longs.extend(aliases(item)?),
                "visible_alias" => visible.extend(aliases(item)?),
                "positional" => flag(item, &mut positional)?,
                "two_dashes" => flag(item, &mut two_dashes)?,
                "prefix" => flag(item, &mut prefix)?,
                "value_name" => value_name = Some(lit_text(item)?),
                "spec" => {
                    let text = lit_text(item)?;
                    if text.is_empty() || text.contains(['/', '\\', ':', '.']) {
                        return Err(Error::new(
                            item.value_span(),
                            "`spec` is a name as a type's is: a file is named after it",
                        ));
                    }
                    #[cfg(doc_fragments)]
                    {
                        stated = Some(text);
                    }
                }
                "verbatim_doc_comment" => {
                    if !item.value.is_empty() {
                        return Err(separator_error(item));
                    }
                }
                _ => {
                    return Err(meta_error(
                        item,
                        "expected `short`, `plus`, `long`, `alias`, `visible_alias`, `positional`, `two_dashes`, `prefix`, \
                             `value_name`, `verbatim_doc_comment`, `allow_hyphen_values`, `allow_negative_numbers`, `numeric`, \
                             `require_equals`, `keep_equals`, `detached_only`, `default_missing`, `skip`, `unknown` or `bundle`",
                    ));
                }
            }
        }

        let held: Vec<Type> = match &variant.fields {
            Fields::Unnamed(f) => f.iter().map(|f| f.ty.clone()).collect(),
            _ => Vec::new(),
        };
        // `-x` and `+x` as one variant: it holds the sign, as the fields do.
        let same_letter = plus.is_some() && plus == short;
        let (sign, takes): (Sign, Option<Type>) = match (held.as_slice(), &variant.fields) {
            (_, Fields::Named(_)) => (Sign::None, None),
            ([], _) => (Sign::None, None),
            ([ty], _) if same_letter && is_bool(ty) => (Sign::Alone, None),
            ([ty], _) if same_letter && signed(ty).is_some() => (Sign::Tuple, signed(ty)),
            ([ty], _) => (Sign::None, Some(ty.clone())),
            ([sign_ty, ty], _) if same_letter && is_bool(sign_ty) => (Sign::Pair, Some(ty.clone())),
            _ => (Sign::None, None),
        };
        let shape_ok = match (&variant.fields, held.len()) {
            (Fields::Unit, _) | (Fields::Unnamed(_), 1) => true,
            (Fields::Unnamed(_), 2) => sign == Sign::Pair,
            _ => false,
        };
        if !shape_ok {
            return Err(Error::new(
                variant_span(variant),
                "an `Occurrence` variant is a unit (a switch) or holds one value; with `plus` \
                 equal to `short`, it holds the sign (`bool`) and may hold a value after it",
            ));
        }
        if same_letter && sign == Sign::None {
            return Err(Error::new(
                variant_span(variant),
                "with `plus` equal to `short`, the variant holds the sign of `-x` and `+x`: \
                 `bool`, `(bool, T)`, or `bool` and a value",
            ));
        }
        let takes = takes.as_ref();
        if skip {
            // Built by the program itself, never parsed nor shown in help.
            continue;
        }
        // A `Spanned<T>` value also records where it was and whether it was attached.
        let spanned = takes.and_then(|ty| common::inner_of(ty, "Spanned"));
        // An `Option<T>` field takes `T`, and a bare flag is `None` under
        // `require_equals`, not a converted default.
        let optional = takes.and_then(|ty| common::inner_of(ty, "Option"));

        if positional || is_unknown || is_bundle {
            let Some(ty) = takes else {
                return Err(Error::new(
                    variant_span(variant),
                    "a positional, `unknown` or `bundle` variant holds its value",
                ));
            };
            let ty = spanned.unwrap_or(ty);
            let ty_tokens = type_tokens(ty);
            let slot = if positional {
                &mut word
            } else if is_unknown {
                &mut unknown
            } else {
                &mut bundle
            };
            if slot.is_some() {
                return Err(Error::new(
                    variant_span(variant),
                    "at most one positional, one `unknown` and one `bundle` variant",
                ));
            }
            let name = value_name.unwrap_or_else(|| unraw(&ident.to_string()).to_uppercase());
            if positional {
                help_items.push(occurrence_item(
                    variant,
                    None,
                    None,
                    &[],
                    &[],
                    Some(&name),
                    Some(ty),
                    false,
                    false,
                )?);
                #[cfg(doc_fragments)]
                if spec_on {
                    spec_checks.extend(spec.spec_check(&input.generics, Some(ty), stated.as_ref()));
                    spec_rows.push(occurrence_spec(
                        variant,
                        crate::spec::ItemDoc {
                            value_name: Some(name.clone()),
                            choices_ty: stated.clone().or_else(|| spec.type_path(ty)),
                            ..crate::spec::ItemDoc::default()
                        },
                    )?);
                }
            }
            let value = wrap(
                quote!(__word.convert::<#ty_tokens>(#name)?),
                quote!(__word.offset),
                quote!(false),
                spanned.is_some(),
            );
            *slot = Some(quote!({
                let __item = Self::#ident(#value);
                // Read here, so a value only printed is not dead code.
                match &__item {
                    Self::#ident(__read) => {
                        let _ = __read;
                    }
                    #[allow(unreachable_patterns)]
                    _ => {}
                }
                ::core::result::Result::Ok(::core::option::Option::Some(__item))
            }));
            continue;
        }
        if plus.is_some() && prefix {
            return Err(Error::new(
                variant_span(variant),
                "`prefix` is for a `short` letter, not `plus`",
            ));
        }
        if short.is_none() && longs.is_empty() && plus.is_none() {
            longs.push(common::Case::Kebab.apply(unraw(&ident.to_string())));
        }
        let mut spelled: Vec<String> = Vec::with_capacity(1 + longs.len() + visible.len());
        if let Some(c) = short {
            spelled.push(format!("-{c}"));
        }
        if let Some(c) = plus {
            spelled.push(format!("+{c}"));
        }
        spelled.extend(longs.iter().chain(visible.iter()).map(|l| format!("--{l}")));
        for name in spelled {
            if let Some(other) = seen.insert(name.clone(), ident.clone()) {
                return Err(Error::new(
                    variant_span(variant),
                    format!("`{name}` is already used by `{other}`"),
                ));
            }
        }
        let value = takes.map(|ty| spanned.or(optional).unwrap_or(ty));
        help_items.push(occurrence_item(
            variant,
            short,
            plus,
            &longs,
            &visible,
            takes
                .is_some()
                .then(|| value_name.as_deref().unwrap_or("VALUE")),
            value,
            require_equals,
            default_missing.is_some(),
        )?);
        #[cfg(doc_fragments)]
        if spec_on {
            let value_ty = takes.map(|ty| spanned.or(optional).unwrap_or(ty));
            spec_checks.extend(spec.spec_check(&input.generics, value_ty, stated.as_ref()));
            spec_rows.push(occurrence_spec(
                variant,
                crate::spec::ItemDoc {
                    short,
                    plus,
                    long: longs.first().cloned(),
                    aliases: longs.iter().skip(1).cloned().collect(),
                    visible_aliases: visible.clone(),
                    value_name: value_ty
                        .as_ref()
                        .map(|_| value_name.clone().unwrap_or_else(|| "VALUE".to_owned())),
                    choices_ty: value_ty
                        .and_then(|ty| stated.clone().or_else(|| spec.type_path(ty))),
                    require_equals,
                    optional_value: default_missing.is_some(),
                    two_dashes,
                    prefix,
                    ..crate::spec::ItemDoc::default()
                },
            )?);
        }
        // `true` for `-x` (or a long name), `false` for `+x`.
        let sign_of = (sign != Sign::None).then(|| {
            quote!(let __sign = !matches!(__arg, ::winnow_args::Arg::Short(__flag) if __flag.plus);)
        });
        let build = |value: TokenStream2| match sign {
            Sign::Pair => quote!(Self::#ident(__sign, #value)),
            Sign::Tuple => quote!(Self::#ident((__sign, #value))),
            Sign::None | Sign::Alone => quote!(Self::#ident(#value)),
        };
        let read_pattern = match sign {
            Sign::Pair => quote!(Self::#ident(_, __read)),
            _ => quote!(Self::#ident(__read)),
        };
        let body = match takes {
            None if sign == Sign::Alone => quote! {
                __arg.check_switch()?;
                #sign_of
                ::core::result::Result::Ok(::core::option::Option::Some(Self::#ident(__sign)))
            },
            None => quote! {
                __arg.check_switch()?;
                ::core::result::Result::Ok(::core::option::Option::Some(Self::#ident))
            },
            Some(_) => {
                let ty = spanned.or(optional).unwrap_or_else(|| takes.unwrap());
                let ty = type_tokens(ty);
                let options = quote! {
                    ::winnow_args::token::ValueOptions {
                        negative_numbers: #negative_numbers,
                        hyphen_values: #hyphen_values,
                        require_equals: #require_equals,
                        keep_equals: #keep_equals,
                        detached_only: #detached_only,
                    }
                };
                let (read_opt, read_or, read) = if numeric_numbers {
                    (
                        quote!(read_value_signed_opt_with),
                        quote!(read_value_signed_or_with),
                        quote!(read_value_signed_with),
                    )
                } else {
                    (
                        quote!(read_value_opt_with),
                        quote!(read_value_or_with),
                        quote!(read_value_with),
                    )
                };
                let attached = spanned
                    .is_some()
                    .then(|| quote!(let __attached = __arg.has_attached_value(__input);));
                let value = wrap(
                    quote!(__arg.convert::<#ty>(__value)?),
                    quote!(__arg.offset()),
                    quote!(__attached),
                    spanned.is_some(),
                );
                let item = if optional.is_some() && require_equals && default_missing.is_none() {
                    let some = build(quote!(::core::option::Option::Some(#value)));
                    let none = build(quote!(::core::option::Option::None));
                    quote! {
                        if let ::core::option::Option::Some(__value) =
                            __arg.#read_opt(__input, #options)
                        {
                            #some
                        } else {
                            #none
                        }
                    }
                } else {
                    let read = match &default_missing {
                        Some(missing) => {
                            let bytes = Literal::byte_string(missing.as_bytes());
                            quote! {
                                __arg.#read_or(
                                    __input,
                                    #options,
                                    ::winnow_args::__private::BStr::new(#bytes),
                                )
                            }
                        }
                        None => quote!(__arg.#read(__input, #options)?),
                    };
                    let built = build(value);
                    quote! {{
                        let __value = #read;
                        #built
                    }}
                };
                quote! {
                    #attached
                    #sign_of
                    let __item = #item;
                    // Read here, so a value only printed is not dead code.
                    match &__item {
                        #read_pattern => {
                            let _ = __read;
                        }
                        #[allow(unreachable_patterns)]
                        _ => {}
                    }
                    ::core::result::Result::Ok(::core::option::Option::Some(__item))
                }
            }
        };
        let mut names = Vec::with_capacity(longs.len() + visible.len());
        names.extend(longs.iter().cloned());
        names.extend(visible.iter().cloned());
        if !names.is_empty() {
            let pattern = common::byte_patterns(names.iter().map(String::as_str));
            long_arms.push(quote!(#pattern => { #body }));
            if !two_dashes {
                single_dash.extend(names);
            }
        }
        if let Some(c) = short {
            if prefix {
                if !c.is_ascii() || takes.is_none() {
                    return Err(Error::new(
                        variant_span(variant),
                        "`prefix` is for a value-taking variant with an ASCII `short` letter",
                    ));
                }
                prefixes.push(c as u8);
            }
            let letter = common::char_literal(c);
            let takes_value = takes.is_some();
            letters.push(quote!(#letter => ::core::option::Option::Some(#takes_value),));
            short_arms.push(quote!(#letter => { #body }));
        }
        if let Some(c) = plus {
            let letter = common::char_literal(c);
            plus_arms.push(quote!(#letter => { #body }));
        }
    }

    // `+x` variants are read only where the parent has `plus_options`.
    let has_plus = !plus_arms.is_empty();
    let plus_match = has_plus.then(|| {
        quote! {
            ::winnow_args::Arg::Short(__flag) if __flag.plus => match __flag.letter {
                #(#plus_arms)*
                _ => ::core::result::Result::Ok(::core::option::Option::None),
            },
        }
    });
    let plus_const = has_plus.then(|| {
        quote!(
            const PLUS: bool = true;
        )
    });
    let has_positional = word.is_some();
    let word =
        word.unwrap_or_else(|| quote!(::core::result::Result::Ok(::core::option::Option::None)));
    let bundle = bundle.map(|body| {
        quote! {
            const BUNDLES: bool = true;

            fn from_bundle(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                #body
            }
        }
    });
    let unknown = unknown.map(|body| {
        quote! {
            fn from_unknown(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                #body
            }
        }
    });
    let is_long = matches_name(&single_dash);
    let name = &input.ident;
    let filed = common::filed(input)?;
    #[cfg(doc_fragments)]
    let identity = spec.identity(&filed);
    #[cfg(not(doc_fragments))]
    let identity = filed.clone();
    #[cfg(doc_fragments)]
    if spec_on {
        crate::spec::write_occurrence(&spec, &filed, &spec_rows)?;
    }
    let (impl_generics, ty_generics, where_clause) = common::split_for_impl(&input.generics);

    Ok(quote! {
        #(#spec_checks)*
        #[automatically_derived]
        impl #impl_generics ::winnow_args::Occurrence for #name #ty_generics #where_clause {
            const SPEC: &'static str = #identity;

            const PREFIXES: &'static [u8] = &[#(#prefixes),*];

            const POSITIONAL: bool = #has_positional;

            #plus_const

            const ITEMS: &'static [::winnow_args::help::Item] = &[#(#help_items),*];

            fn from_arg<'__i>(
                __arg: &::winnow_args::Arg<'__i>,
                __input: &mut ::winnow_args::Argv<'__i>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                let _ = &__input;
                match __arg {
                    ::winnow_args::Arg::Long(__flag) => match __flag.name {
                        #(#long_arms)*
                        _ => ::core::result::Result::Ok(::core::option::Option::None),
                    },
                    ::winnow_args::Arg::Short(__flag) if !__flag.plus => match __flag.letter {
                        #(#short_arms)*
                        _ => ::core::result::Result::Ok(::core::option::Option::None),
                    },
                    #plus_match
                    _ => ::core::result::Result::Ok(::core::option::Option::None),
                }
            }

            fn from_word(
                __word: &::winnow_args::token::Word<'_>,
            ) -> ::core::result::Result<::core::option::Option<Self>, ::winnow_args::Error> {
                let _ = __word;
                #word
            }

            fn is_long(__name: &[u8]) -> bool {
                #is_long
            }

            #unknown

            #bundle

            fn short(__letter: char) -> ::core::option::Option<bool> {
                match __letter {
                    #(#letters)*
                    _ => ::core::option::Option::None,
                }
            }
        }
    })
}

/// An `Occurrence` variant's row in help: a flag by `short`, `longs` and the
/// shown `visible` names, or the positional when it has neither.
#[allow(clippy::too_many_arguments)]
fn occurrence_item(
    variant: &Variant,
    short: Option<char>,
    plus: Option<char>,
    longs: &[String],
    visible: &[String],
    value_name: Option<&str>,
    value: Option<&Type>,
    require_equals: bool,
    optional_value: bool,
) -> Result<TokenStream2> {
    let (doc, long_doc) = crate::args::docs(
        &variant.attrs,
        common::flag(&variant.attrs, "verbatim_doc_comment"),
    )?;
    let (help, long_help) = (common::text(&doc), common::text(&long_doc));
    // What the value's type says of it, when the variant holds one.
    let (choices, choice_help, hint) = match value {
        Some(ty) => {
            let ty = type_tokens(ty);
            (
                quote!(<#ty as ::winnow_args::FromArg>::CHOICES),
                choice_help_fn(&[], None, Some(&ty)),
                quote!(<#ty as ::winnow_args::FromArg>::HINT),
            )
        }
        None => (
            quote!(&[]),
            quote!(::core::option::Option::None),
            quote!(::winnow_args::complete::Hint::Nothing),
        ),
    };
    let positional = short.is_none() && plus.is_none() && longs.is_empty();
    let short = opt_char(short);
    let plus = opt_char(plus);
    let long = opt_str(longs.first().map(String::as_str));
    let aliases = longs.iter().skip(1);
    let value_name = opt_str(value_name);
    Ok(quote!(::winnow_args::help::Item {
        short: #short,
        long: #long,
        aliases: &[#(#aliases),*],
        visible_aliases: &[#(#visible),*],
        negate: ::core::option::Option::None,
        value_names: &[],
        value_name: #value_name,
        help: #help,
        long_help: #long_help,
        heading: ::core::option::Option::None,
        hide: false,
        positional: #positional,
        required: false,
        multiple: #positional,
        trailing: false,
        stop_flags: false,
        default: ::core::option::Option::None,
        env: ::core::option::Option::None,
        choices: #choices,
        choice_help: #choice_help,
        hide_choices: false,
        choices_open: false,
        deprecated: ::core::option::Option::None,
        require_equals: #require_equals,
        global: false,
        more_shorts: &[],
        plus: #plus,
        optional_value: #optional_value,
        values: 1,
        more_values: false,
        hint: #hint,
        complete: ::core::option::Option::None,
        admonitions: &[],
        warning: "",
        no_flag: false,
        env_names: &[],
    }))
}

/// A help item's `choice_help`: `None` unless a choice is described, and always
/// without the `help-text` feature, so most items cost no relocation.
/// A variant's help and doc, read into its spec row.
#[cfg(doc_fragments)]
fn occurrence_spec(
    variant: &Variant,
    mut item: crate::spec::ItemDoc,
) -> Result<crate::spec::ItemDoc> {
    let (help, long_help) = crate::args::docs(
        &variant.attrs,
        common::flag(&variant.attrs, "verbatim_doc_comment"),
    )?;
    item.help = help;
    item.long_help = long_help;
    item.positional = item.short.is_none() && item.long.is_none();
    item.multiple = item.positional;
    Ok(item)
}

fn choice_help_fn(
    written: &[String],
    declared: Option<&[String]>,
    ty: Option<&TokenStream2>,
) -> TokenStream2 {
    let arms = written
        .iter()
        .enumerate()
        .filter(|(_, help)| !help.is_empty())
        .map(|(index, help)| {
            let help = common::text(help);
            quote!(#index => #help,)
        });
    let default = quote!(match __index { #(#arms)* _ => "" });
    let said = written.iter().any(|help| !help.is_empty());
    let help_text = quote!(::winnow_args::__private::HELP_TEXT);
    let ask = match (ty, declared) {
        (Some(ty), Some(declared)) => quote! {
            let __declared: &[&str] = &[#(#declared),*];
            let __choices = <#ty as ::winnow_args::FromArg>::CHOICES;
            match __choices.iter().position(|c| __declared.get(__index) == Some(c)) {
                ::core::option::Option::Some(__at) => {
                    <#ty as ::winnow_args::FromArg>::choice_help(__at, #default)
                }
                ::core::option::Option::None => #default,
            }
        },
        (Some(ty), None) => quote!(<#ty as ::winnow_args::FromArg>::choice_help(__index, #default)),
        (None, _) => default,
    };
    let describes = match ty {
        Some(ty) => quote!(<#ty as ::winnow_args::FromArg>::DESCRIBES_CHOICES),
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

/// `Some("s")`/`None` and `Some('c')`/`None`, spelled out.
fn opt_str(s: Option<&str>) -> TokenStream2 {
    match s {
        Some(s) => quote!(::core::option::Option::Some(#s)),
        None => quote!(::core::option::Option::None),
    }
}

fn opt_char(c: Option<char>) -> TokenStream2 {
    match c {
        Some(c) => {
            let c = common::char_literal(c);
            quote!(::core::option::Option::Some(#c))
        }
        None => quote!(::core::option::Option::None),
    }
}

/// Whether `__name` is one of `names`.
fn matches_name(names: &[String]) -> TokenStream2 {
    if names.is_empty() {
        quote!(false)
    } else {
        let names = common::byte_patterns(names.iter().map(String::as_str));
        quote!(matches!(__name, #names))
    }
}

fn wrap(
    value: TokenStream2,
    offset: TokenStream2,
    attached: TokenStream2,
    spanned: bool,
) -> TokenStream2 {
    if spanned {
        quote! {
            ::winnow_args::value::Spanned {
                value: #value,
                offset: #offset,
                attached: #attached,
            }
        }
    } else {
        value
    }
}

/// A span covering a bad meta item, not just its key: `key = value` is
/// underlined in full, the way syn's `meta.error(..)` reports it.
fn meta_error(raw: &Raw<'_>, message: impl Into<winnow_syn::SharedStr>) -> Error {
    Error::new_ranged(raw.value_span(), raw.end_span(), message)
}

/// The text of an option's value, as the released derive's `lit_text` reads
/// it: a string literal or `env!("VAR")`, read at derive time.  Anything
/// else errors with TEXT_EXPECTED at the value; a token left over after the
/// text errors with syn's separator error, as the released derive's option
/// loop reports it.
fn lit_text(raw: &Raw<'_>) -> Result<String> {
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
fn aliases(raw: &Raw<'_>) -> Result<Vec<String>> {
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
fn separator_error(raw: &Raw<'_>) -> Error {
    let span = raw.value.first().map_or(raw.key.span, token_span);
    Error::new(span, "expected `,`")
}

/// A span covering a variant, starting at its first attribute when present.
fn variant_span(variant: &Variant) -> proc_macro2::Span {
    variant
        .attrs
        .first()
        .map(|attr| attr.span())
        .unwrap_or(variant.span)
}

/// `T` of a `(bool, T)` tuple: the sign and the value of `V((bool, T))`.
fn signed(ty: &Type) -> Option<Type> {
    let Type::Tuple { elems, .. } = ty else {
        return None;
    };
    match elems.as_slice() {
        [sign, value] if is_bool(sign) => Some(value.clone()),
        _ => None,
    }
}

fn is_bool(ty: &Type) -> bool {
    common::is_bool(ty) && common::generic_args(ty).next().is_none()
}
