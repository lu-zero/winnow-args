//! Values of `#[arg(...)]` options, read by the option's own grammar.
//!
//! A value ends where its grammar says, and must be followed by `,` or the
//! end of the arguments.  A value that does not parse reports the derive's
//! own message at the value's first token, as the released derive does.

use proc_macro2::{Delimiter, Group, Ident, Span, TokenStream, TokenTree};
use winnow::combinator::{alt, eof, opt, preceded, terminated};
use winnow::error::ModalError;
use winnow::prelude::*;
use winnow::stream::Stream;
use winnow::token::any;
use winnow_syn::attrs::{
    AttrKind, AttrPath, Attribute, eq, key, list, lit_str, opaque, parens_list, value_or,
};
use winnow_syn::{P, SpanError, Tokens};

pub type Parsed<T> = winnow_syn::Result<T>;

pub const TEXT_EXPECTED: &str = "expected a string literal or `env!(\"VAR\")`";

thread_local! {
    /// Environment variables read by `env!` inside an option.
    pub static ENV_READ: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

pub fn fail<T>(span: Span, message: impl Into<String>) -> Parsed<T> {
    Err(SpanError::new_owned(span, message).cut())
}

fn is_punct(token: &TokenTree, c: char) -> bool {
    matches!(token, TokenTree::Punct(p) if p.as_char() == c)
}

/// The tokens an entry has used so far, from `start`, as one span.
pub fn entry_span(start: &[TokenTree], input: &Tokens<'_>) -> Span {
    winnow_syn::attrs::span_over(&start[..start.len() - input.len()])
}

/// The span of the last token an entry has used.
pub fn entry_end(start: &[TokenTree], input: &Tokens<'_>, key: Span) -> Span {
    start[..start.len() - input.len()]
        .last()
        .map_or(key, TokenTree::span)
}

/// Whatever follows a key whose value is ignored: nothing, `= value` or `(...)`.
pub fn skip_value(input: &mut Tokens<'_>) -> Parsed<()> {
    let value = alt((winnow_syn::attrs::expr, opaque));
    opt(alt((eq(value).void(), any_group.void())))
        .void()
        .parse_next(input)
}

/// Each of `attr`'s options, read by `option`.  A bare `#[arg]` is an error,
/// as it is for the released derive.
pub fn options<'a, T>(
    attr: &'a Attribute,
    option: impl Parser<Tokens<'a>, T, SpanError>,
) -> crate::common::Result<Vec<T>> {
    if let AttrKind::Flag = attr.kind() {
        // syn points at the attribute's path, not its `#`.
        let span = attr.meta_item().map_or(attr.span(), |item| item.span);
        return Err(crate::common::Error::new(
            span,
            "expected attribute arguments in parentheses: #[arg(...)]",
        ));
    }
    attr.parse_args(options_list(option))
        .map_err(crate::common::parse_error)
}

/// `item (, item)* ,?` with the released derive's separator error: after an
/// item, a token that is neither `,` nor the end is "expected `,`" at it.
pub fn options_list<'t, T>(
    mut item: impl Parser<Tokens<'t>, T, SpanError>,
) -> impl Parser<Tokens<'t>, Vec<T>, SpanError> {
    move |input: &mut Tokens<'t>| {
        let mut items = Vec::new();
        loop {
            if input.is_empty() {
                return Ok(items);
            }
            items.push(item.parse_next(input).map_err(SpanError::cut)?);
            let after = input.checkpoint();
            if P(',').parse_next(input).is_err() {
                input.reset(&after);
                if input.is_empty() {
                    return Ok(items);
                }
                let span = input.first().map_or_else(Span::call_site, TokenTree::span);
                return fail(span, "expected `,`");
            }
        }
    }
}

/// An option as written: its key, all of its tokens, and those after the key.
pub struct Raw<'a> {
    pub key: AttrPath,
    pub tokens: &'a [TokenTree],
    pub value: &'a [TokenTree],
}

pub fn raw<'t>(input: &mut Tokens<'t>) -> Parsed<Raw<'t>> {
    let start = input.peek_finish();
    let key = key(input)?;
    let value = skip_value.take().parse_next(input)?;
    Ok(Raw {
        key,
        tokens: &start[..start.len() - input.len()],
        value,
    })
}

/// The options of every `#[arg(...)]` among `attrs`, as written, for a derive that looks one up
/// or passes them on.
pub fn raw_options(attrs: &[Attribute]) -> crate::common::Result<Vec<Raw<'_>>> {
    let mut all = Vec::new();
    for attr in crate::common::ours_attrs(attrs) {
        all.extend(options(attr, raw)?);
    }
    Ok(all)
}

/// Whether an option is given.  An attribute that does not parse is left to the grammar that reads it.
pub fn has_option(attrs: &[Attribute], name: &str) -> bool {
    crate::common::ours_attrs(attrs)
        .flat_map(|attr| options(attr, raw).unwrap_or_default())
        .any(|raw| raw.key.is(name))
}

impl<'a> Raw<'a> {
    pub fn span(&self) -> Span {
        winnow_syn::attrs::span_over(self.tokens)
    }

    /// The first token of the value: after its `=`, its group, or else the key.
    pub fn value_span(&self) -> Span {
        match self.value {
            [TokenTree::Punct(eq), value, ..] if eq.as_char() == '=' => value.span(),
            [TokenTree::Group(group), ..] => group.span(),
            _ => self.key.span,
        }
    }

    /// The last token of the option.
    pub fn end_span(&self) -> Span {
        self.tokens.last().map_or(self.key.span, TokenTree::span)
    }

    /// The tokens after `=`, for `key = value`.
    pub fn eq_value(&self) -> Option<&'a [TokenTree]> {
        match self.value {
            [TokenTree::Punct(eq), rest @ ..] if eq.as_char() == '=' => Some(rest),
            _ => None,
        }
    }

    /// The text of `key = value` as the released derive's `lit_text` reads
    /// it: a string literal or `env!("VAR")`, read at derive time. A bare `key`
    /// fails naming the assignment to write; a bad value errors with
    /// TEXT_EXPECTED at the value's first token. A cut `env!` error (a missing
    /// variable) propagates with its own message.
    pub fn text_value(&self) -> crate::common::Result<String> {
        let Some(value) = self.eq_value() else {
            return Err(crate::common::Error::new(
                self.key.span,
                takes_value_message(&self.key, "\"…\""),
            ));
        };
        let span = value.first().map_or(self.key.span, TokenTree::span);
        match opt(terminated(text, eof)).parse_next(&mut Tokens::new(value)) {
            Ok(Some((text, _))) => Ok(text),
            Ok(None) => Err(crate::common::Error::new(span, TEXT_EXPECTED)),
            Err(error) => Err(crate::common::parse_error(error)),
        }
    }

    /// The character of `key = 'c'`.
    pub fn char_value(&self) -> Option<char> {
        char_lit.parse(Tokens::new(self.eq_value()?)).ok()
    }
}

/// The string literals of `tokens`, separated by commas.
pub fn strings(tokens: &[TokenTree]) -> Option<Vec<String>> {
    list(lit_str.map(|s| s.to_string()))
        .parse(Tokens::new(tokens))
        .ok()
}

/// The message for a value-taking option given bare: names the assignment to
/// write. `example` is the value shape shown, like `"\"…\""` or `'x'`.
pub fn takes_value_message(key: &AttrPath, example: &str) -> String {
    let name = key
        .ident()
        .map_or_else(|| "the option".to_string(), |ident| ident.to_string());
    format!("`{name}` takes a value: write `{name} = {example}`")
}

/// `key` takes a value: without `=` or a parenthesised value, fail naming the
/// assignment to write.
pub fn takes_value(input: &Tokens<'_>, key: &AttrPath, example: &str) -> Parsed<()> {
    match input.first() {
        Some(TokenTree::Punct(p)) if p.as_char() == '=' => return Ok(()),
        Some(TokenTree::Group(_)) => return Ok(()),
        _ => {}
    }
    fail(key.span, takes_value_message(key, example))
}

/// `key` must be followed by `(...)`.
pub fn needs_group(input: &Tokens<'_>, key: Span, message: &'static str) -> Parsed<()> {
    match is_parens(input) {
        true => Ok(()),
        false => fail(key, message),
    }
}

pub fn has_eq(input: &Tokens<'_>) -> bool {
    input.first().is_some_and(|t| is_punct(t, '='))
}

/// Text that must be one of `words`, or `message` at it.
pub fn one_of<'t>(
    key: Span,
    words: &'static [&'static str],
    message: &'static str,
) -> impl Parser<Tokens<'t>, String, SpanError> {
    let mut text = value_or(key, TEXT_EXPECTED, text);
    move |input: &mut Tokens<'t>| {
        let (text, span) = text.parse_next(input)?;
        match words.contains(&text.as_str()) {
            true => Ok(text),
            false => fail(span, message),
        }
    }
}

pub fn ident(input: &mut Tokens<'_>) -> Parsed<Ident> {
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Ident(ident) => Some(ident.clone()),
        _ => None,
    })
    .parse_next(input)
}

/// The rest of a group, unread.
pub fn skip_rest(input: &mut Tokens<'_>) -> Parsed<()> {
    input.finish();
    Ok(())
}

fn any_group<'t>(input: &mut Tokens<'t>) -> Parsed<&'t Group> {
    any.verify_map(|token: &'t TokenTree| match token {
        TokenTree::Group(group) => Some(group),
        _ => None,
    })
    .parse_next(input)
}

pub fn paren_group<'t>(input: &mut Tokens<'t>) -> Parsed<&'t Group> {
    any_group
        .verify(|group: &&Group| group.delimiter() == Delimiter::Parenthesis)
        .parse_next(input)
}

pub fn is_parens(input: &Tokens<'_>) -> bool {
    matches!(input.first(), Some(TokenTree::Group(g)) if g.delimiter() == Delimiter::Parenthesis)
}

pub fn word<'t>(name: &'static str) -> impl Parser<Tokens<'t>, &'t TokenTree, SpanError> {
    any.verify(move |token: &TokenTree| matches!(token, TokenTree::Ident(i) if winnow_syn::ident_is(i, name)))
}

/// A string literal, and where it is.
pub fn string(input: &mut Tokens<'_>) -> Parsed<(String, Span)> {
    let span = input.first().map_or_else(Span::call_site, TokenTree::span);
    lit_str
        .map(|text| (text.to_string(), span))
        .parse_next(input)
}

/// `env!("VAR")` or `env!("VAR", "message")`, read at derive time.  A derive
/// cannot ask rustc to expand it, so the value is baked into a literal and the
/// variable is named in a generated `env!` to keep Cargo's rebuild tracking.
pub fn env_text(input: &mut Tokens<'_>) -> Parsed<(String, Span)> {
    let (name, _, group) = (word("env"), P('!'), paren_group).parse_next(input)?;
    let span = name.span();
    let args = winnow_syn::token_vec(group.stream());
    let mut args = Tokens::new(&args);
    let Ok((var, var_span)) = string.parse_next(&mut args) else {
        return fail(span, TEXT_EXPECTED);
    };
    let message = opt(preceded(P(','), opt(string)))
        .parse_next(&mut args)?
        .flatten();
    let _ = opt(P(',')).parse_next(&mut args)?;
    if !args.is_empty() {
        return fail(span, "`env!` takes a variable name and a message");
    }
    let text = std::env::var(&var).or_else(|error| {
        let said = match (error, message) {
            (std::env::VarError::NotPresent, Some(message)) => message.0,
            (std::env::VarError::NotPresent, None) => {
                format!("environment variable `{var}` not defined at compile time")
            }
            (std::env::VarError::NotUnicode(_), _) => {
                format!("environment variable `{var}` not valid unicode")
            }
        };
        fail(var_span, said)
    })?;
    ENV_READ.with_borrow_mut(|read| read.push(var));
    Ok((text, span))
}

/// A string literal or `env!("VAR")`.
pub fn text(input: &mut Tokens<'_>) -> Parsed<(String, Span)> {
    alt((string, env_text)).parse_next(input)
}

/// `= "text"`.
pub fn text_of<'t>(key: Span) -> impl Parser<Tokens<'t>, String, SpanError> {
    value_or(key, TEXT_EXPECTED, text.map(|(text, _)| text))
}

pub fn text_only(input: &mut Tokens<'_>) -> Parsed<String> {
    text.map(|(text, _)| text).parse_next(input)
}

pub fn expr_owned(input: &mut Tokens<'_>) -> Parsed<TokenStream> {
    winnow_syn::attrs::expr
        .map(|raw: &[TokenTree]| raw.iter().cloned().collect())
        .parse_next(input)
}

/// `= "a"` or `("a", "b")`.
pub fn names<'t>(key: Span) -> impl Parser<Tokens<'t>, Vec<String>, SpanError> {
    move |input: &mut Tokens<'t>| {
        if is_parens(input) {
            parens_list(TEXT_EXPECTED, text_only).parse_next(input)
        } else {
            text_of(key).map(|name| vec![name]).parse_next(input)
        }
    }
}

/// A character literal.
pub fn char_lit(input: &mut Tokens<'_>) -> Parsed<char> {
    any.verify_map(|token: &TokenTree| match token {
        TokenTree::Literal(_) => winnow_syn::attrs::unquote_char(&TokenStream::from(token.clone())),
        _ => None,
    })
    .parse_next(input)
}

/// A decimal integer literal as syn's `LitInt::base10_parse` reads it:
/// underscores in the digits and a suffix are allowed, a float is not.
/// Not an integer fails without committing, so `opt` and `alt` can try
/// another form; an overflow commits with the parse error's own message,
/// which is what syn says.
pub fn uint_lit<T: std::str::FromStr>(input: &mut Tokens<'_>) -> Parsed<T>
where
    T::Err: std::fmt::Display,
{
    let span = input.first().map_or_else(Span::call_site, TokenTree::span);
    let Some(TokenTree::Literal(lit)) = input.first() else {
        return Err(SpanError::new(span, "an integer"));
    };
    let text = lit.to_string();
    let end = text
        .find(|c: char| c != '_' && !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (digits, rest) = text.split_at(end);
    if digits.is_empty() || rest.starts_with(['.', 'e', 'E']) {
        return Err(SpanError::new(span, "an integer"));
    }
    match digits.replace('_', "").parse::<T>() {
        Ok(value) => {
            any.parse_next(input)?;
            Ok(value)
        }
        Err(error) => Err(SpanError::new_owned(span, error.to_string()).cut()),
    }
}

/// An integer literal that fits in a `usize`.
pub fn usize_lit(input: &mut Tokens<'_>) -> Parsed<usize> {
    uint_lit(input)
}

/// A value the derive does not read, kept as tokens: a literal, `env!`, or any expression.
pub fn expression<'t>(key: Span) -> impl Parser<Tokens<'t>, TokenStream, SpanError> {
    move |input: &mut Tokens<'t>| {
        if !input.first().is_some_and(|t| is_punct(t, '=')) {
            return fail(key, "expected a value");
        }
        let tokens = preceded(P('='), winnow_syn::attrs::expr)
            .parse_next(input)
            .map_err(|error| error.cut())?;
        Ok(tokens.iter().cloned().collect())
    }
}

/// `= path`, kept as tokens: what the released derive accepts for `complete`
/// and `default_fn`, where any expression would be too much.
pub fn path_expression<'t>(key: Span) -> impl Parser<Tokens<'t>, TokenStream, SpanError> {
    move |input: &mut Tokens<'t>| {
        if !input.first().is_some_and(|t| is_punct(t, '=')) {
            return fail(key, "expected a value");
        }
        P('=').parse_next(input)?;
        let rest: &[TokenTree] = input;
        let mut slice = rest;
        let span = rest.first().map_or(key, TokenTree::span);
        match winnow_syn::path::expr_path(&mut slice) {
            Ok(_) => {
                let consumed = rest.len() - slice.len();
                let tokens = winnow::token::take(consumed).parse_next(input)?;
                Ok(tokens.iter().cloned().collect())
            }
            Err(_) => fail(span, "expected identifier"),
        }
    }
}
