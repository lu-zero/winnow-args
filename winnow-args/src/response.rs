//! Response files: `@file` words that stand for the file's contents.
//!
//! A linker's command line is often too long for the kernel, so compilers pass
//! it as `@file`: the file holds the words, separated by whitespace, with
//! `'…'` and `"…"` quoting and `\` escaping one byte, as GNU's `buildargv`
//! reads them. A word in a file may itself be `@file`, up to [`MAX_DEPTH`]
//! files deep.
//!
//! [`expand`] reads the files into a [`ResponseFiles`] that owns their bytes,
//! and returns the whole command line as words that borrow from it and from
//! the arguments, ready for [`Argv::new`](crate::Argv::new). Only a word that
//! had quotes or backslashes removed is copied.
//!
//! ```
//! # #[cfg(feature = "std")] {
//! use winnow_args::response::{ResponseFiles, expand};
//!
//! let dir = std::env::temp_dir().join("winnow-args-response-doc");
//! std::fs::create_dir_all(&dir).unwrap();
//! let file = dir.join("link.rsp");
//! std::fs::write(&file, "-o 'my out' main.o\n").unwrap();
//! let at = format!("@{}", file.display());
//!
//! let args = ["-shared", at.as_str(), "-lc"];
//! let mut files = ResponseFiles::default();
//! let words = expand(&args, &mut files).unwrap();
//! let words: Vec<&[u8]> = words.iter().map(|w| w.as_ref()).collect();
//! assert_eq!(words, [&b"-shared"[..], b"-o", b"my out", b"main.o", b"-lc"]);
//! # }
//! ```
//!
//! A program expands its arguments, then parses the words with
//! [`Args::parse_words`](crate::Args::parse_words) where it would call `parse()`;
//! nothing turns `@file` on but that call. `examples/ld.rs` does it.
//! Off Unix a response path is Unicode: bytes that are not UTF-8 are an
//! I/O error, not a file named by an empty path.
//!
//! [`split`] applies the same rules to one string without reading files, for
//! a value from an environment variable or a configuration file:
//!
//! ```
//! use std::borrow::Cow;
//! use winnow_args::response::split;
//!
//! let words = split("--jobs=4 --load-average 8").unwrap();
//! assert_eq!(words, [Cow::<str>::Borrowed("--jobs=4"), Cow::<str>::Borrowed("--load-average"), Cow::<str>::Borrowed("8")]);
//! let quoted = split("--exclude 'sys-apps/foo bar'").unwrap();
//! assert_eq!(quoted[1], Cow::<str>::Owned("sys-apps/foo bar".to_owned()));
//! ```

use alloc::borrow::Cow;
use alloc::string::String;
use alloc::vec::Vec;
use core::fmt;

#[cfg(feature = "std")]
use std::ffi::OsStr;
#[cfg(feature = "std")]
use std::path::{Path, PathBuf};

#[cfg(feature = "std")]
use winnow::stream::BStr;

/// How many response files deep `@file` may nest: a file named on the command
/// line is at depth 1. mold's limit.
#[cfg(feature = "std")]
pub const MAX_DEPTH: usize = 10;

/// How many response files one command line may read in all: nesting fans
/// out, and a file that names several others ten deep would never end.
#[cfg(feature = "std")]
pub const MAX_FILES: usize = 4096;

/// The storage [`expand`]'s words borrow from: the files' contents and the
/// words that had to be unquoted.
#[cfg(feature = "std")]
#[derive(Default, Debug)]
pub struct ResponseFiles {
    files: Vec<Vec<u8>>,
    owned: Vec<Vec<u8>>,
}

/// Why a response file could not be read.
#[cfg(feature = "std")]
#[derive(Debug)]
pub struct ResponseError {
    /// The file, as it was named.
    pub path: PathBuf,
    /// What went wrong.
    pub kind: ResponseErrorKind,
}

/// What went wrong reading a response file.
#[cfg(feature = "std")]
#[derive(Debug)]
#[non_exhaustive]
pub enum ResponseErrorKind {
    /// A path the platform cannot name or a file it cannot read. `expand`
    /// keeps such a file as a word, so this kind does not escape from it.
    Io(std::io::Error),
    /// A quote was not closed, or the file ends in a lone `\`.
    PrematureEnd,
    /// `@file` nested deeper than [`MAX_DEPTH`].
    TooDeep,
    /// More than [`MAX_FILES`] response files.
    TooMany,
}

#[cfg(feature = "std")]
impl fmt::Display for ResponseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let path = self.path.display();
        match &self.kind {
            ResponseErrorKind::Io(error) => write!(f, "{path}: {error}"),
            ResponseErrorKind::PrematureEnd => write!(f, "{path}: premature end of input"),
            ResponseErrorKind::TooDeep => write!(f, "{path}: response file nesting too deep"),
            ResponseErrorKind::TooMany => write!(f, "{path}: too many response files"),
        }
    }
}

#[cfg(feature = "std")]
impl core::error::Error for ResponseError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match &self.kind {
            ResponseErrorKind::Io(error) => Some(error),
            _ => None,
        }
    }
}

/// A word of the expanded command line, before the storage is borrowed.
#[cfg(feature = "std")]
#[derive(Clone, Copy)]
enum Word {
    Arg(usize),
    File {
        file: usize,
        start: usize,
        end: usize,
    },
    Owned(usize),
}

/// Replace every `@file` argument with the words of the file, recursively.
///
/// Every other argument is kept as it is. Inside a file, a word that starts
/// with `@` once unquoted names a file too, as in GNU ld and mold. A file that
/// cannot be read stays a word, as GNU ld does; a file that cannot be parsed,
/// or a depth or count limit, is an error.
#[cfg(feature = "std")]
pub fn expand<'a, S: AsRef<OsStr>>(
    args: &'a [S],
    files: &'a mut ResponseFiles,
) -> Result<Vec<&'a BStr>, ResponseError> {
    let mut words = Vec::with_capacity(args.len());
    for (index, arg) in args.iter().enumerate() {
        match arg.as_ref().as_encoded_bytes().strip_prefix(b"@") {
            Some(path) => {
                let Ok(path) = path_of(path) else {
                    words.push(Word::Arg(index));
                    continue;
                };
                match read(files, path, 1, &mut words) {
                    Ok(()) => {}
                    Err(error) if matches!(error.kind, ResponseErrorKind::Io(_)) => {
                        words.push(Word::Arg(index));
                    }
                    Err(error) => return Err(error),
                }
            }
            None => words.push(Word::Arg(index)),
        }
    }
    let files: &'a ResponseFiles = files;
    Ok(words
        .into_iter()
        .map(|word| {
            BStr::new(match word {
                Word::Arg(index) => args[index].as_ref().as_encoded_bytes(),
                Word::File { file, start, end } => &files.files[file][start..end],
                Word::Owned(index) => &files.owned[index],
            })
        })
        .collect())
}

/// Why a string could not be split by [`split`].
#[derive(Debug)]
#[non_exhaustive]
pub enum SplitError {
    /// A `'` or `"` was not closed; the field says which.
    UnclosedQuote(char),
    /// The text ends in a `\`.
    TrailingBackslash,
    /// Unquoting a `\` before a byte of a multi-byte character left bytes
    /// that are not UTF-8.
    InvalidUtf8(alloc::string::FromUtf8Error),
}

impl fmt::Display for SplitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SplitError::UnclosedQuote(quote) => write!(f, "unclosed `{quote}`"),
            SplitError::TrailingBackslash => f.write_str("trailing `\\`"),
            SplitError::InvalidUtf8(error) => write!(f, "invalid UTF-8 after unquoting: {error}"),
        }
    }
}

impl core::error::Error for SplitError {
    fn source(&self) -> Option<&(dyn core::error::Error + 'static)> {
        match self {
            SplitError::InvalidUtf8(error) => Some(error),
            _ => None,
        }
    }
}

/// Split one string into words with the response-file rules: whitespace
/// separates, `'…'` and `"…"` quote, and `\` escapes one byte.
///
/// A word with nothing to unquote borrows from `text`; only a quoted or
/// escaped word is copied. `@x` is an ordinary word: no file is read.
pub fn split(text: &str) -> Result<Vec<Cow<'_, str>>, SplitError> {
    let tokens = tokenize(text.as_bytes()).map_err(|error| match error {
        TokenError::UnclosedQuote(quote) => SplitError::UnclosedQuote(char::from(quote)),
        TokenError::TrailingBackslash => SplitError::TrailingBackslash,
    })?;
    tokens
        .into_iter()
        .map(|token| match token {
            Token::Range(start, end) => Ok(Cow::<str>::Borrowed(&text[start..end])),
            Token::Owned(bytes) => String::from_utf8(bytes)
                .map(Cow::Owned)
                .map_err(SplitError::InvalidUtf8),
        })
        .collect()
}

#[cfg(feature = "std")]
fn read(
    files: &mut ResponseFiles,
    path: &Path,
    depth: usize,
    words: &mut Vec<Word>,
) -> Result<(), ResponseError> {
    let error = |kind| ResponseError {
        path: path.to_owned(),
        kind,
    };
    if depth > MAX_DEPTH {
        return Err(error(ResponseErrorKind::TooDeep));
    }
    if files.files.len() >= MAX_FILES {
        return Err(error(ResponseErrorKind::TooMany));
    }
    let data = std::fs::read(path).map_err(|e| error(ResponseErrorKind::Io(e)))?;
    let file = files.files.len();
    let tokens = tokenize(&data).map_err(|_| error(ResponseErrorKind::PrematureEnd))?;
    files.files.push(data);

    for token in tokens {
        let bytes = match &token {
            Token::Range(start, end) => &files.files[file][*start..*end],
            Token::Owned(bytes) => bytes,
        };
        if let Some(nested) = bytes.strip_prefix(b"@") {
            let nested = match path_of(nested) {
                Ok(path) => path.to_owned(),
                Err(_) => {
                    words.push(word(files, file, token));
                    continue;
                }
            };
            match read(files, &nested, depth + 1, words) {
                Ok(()) => {}
                Err(error) if matches!(error.kind, ResponseErrorKind::Io(_)) => {
                    words.push(word(files, file, token));
                }
                Err(error) => return Err(error),
            }
            continue;
        }
        words.push(word(files, file, token));
    }
    Ok(())
}

#[cfg(feature = "std")]
fn word(files: &mut ResponseFiles, file: usize, token: Token) -> Word {
    match token {
        Token::Range(start, end) => Word::File { file, start, end },
        Token::Owned(bytes) => {
            files.owned.push(bytes);
            Word::Owned(files.owned.len() - 1)
        }
    }
}

#[cfg(feature = "std")]
#[cfg(unix)]
fn path_of(bytes: &[u8]) -> Result<&Path, ResponseError> {
    use std::os::unix::ffi::OsStrExt;
    Ok(Path::new(OsStr::from_bytes(bytes)))
}

#[cfg(feature = "std")]
#[cfg(not(unix))]
fn path_of(bytes: &[u8]) -> Result<&Path, ResponseError> {
    unicode_path(bytes)
}

/// A response path where the platform's paths are Unicode.
#[cfg(feature = "std")]
#[cfg(any(test, not(unix)))]
fn unicode_path(bytes: &[u8]) -> Result<&Path, ResponseError> {
    match core::str::from_utf8(bytes) {
        Ok(text) => Ok(Path::new(text)),
        Err(error) => Err(ResponseError {
            path: PathBuf::from(String::from_utf8_lossy(bytes).into_owned()),
            kind: ResponseErrorKind::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                error,
            )),
        }),
    }
}

enum Token {
    Range(usize, usize),
    Owned(Vec<u8>),
}

#[derive(Debug)]
enum TokenError {
    UnclosedQuote(u8),
    TrailingBackslash,
}

fn is_space(c: u8) -> bool {
    matches!(c, b' ' | b'\t' | b'\n' | 0x0b | 0x0c | b'\r')
}

/// Split a response file into words: ranges of `data` where nothing was
/// unquoted, copies where something was. An error on an unclosed quote or
/// a trailing `\`.
fn tokenize(data: &[u8]) -> Result<Vec<Token>, TokenError> {
    let mut tokens = Vec::new();
    let mut i = 0;
    while i < data.len() {
        if is_space(data[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < data.len() && !is_space(data[i]) && !matches!(data[i], b'\\' | b'\'' | b'"') {
            i += 1;
        }
        if i == data.len() || is_space(data[i]) {
            tokens.push(Token::Range(start, i));
            continue;
        }

        let mut word = data[start..i].to_vec();
        let mut quote = None;
        while i < data.len() {
            let c = data[i];
            if c == b'\\' {
                word.push(*data.get(i + 1).ok_or(TokenError::TrailingBackslash)?);
                i += 2;
            } else if let Some(q) = quote {
                if c == q {
                    quote = None;
                } else {
                    word.push(c);
                }
                i += 1;
            } else if c == b'\'' || c == b'"' {
                quote = Some(c);
                i += 1;
            } else if is_space(c) {
                break;
            } else {
                word.push(c);
                i += 1;
            }
        }
        if let Some(quote) = quote {
            return Err(TokenError::UnclosedQuote(quote));
        }
        tokens.push(Token::Owned(word));
    }
    Ok(tokens)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(data: &str) -> Option<Vec<String>> {
        let tokens = tokenize(data.as_bytes()).ok()?;
        Some(
            tokens
                .into_iter()
                .map(|token| match token {
                    Token::Range(start, end) => data[start..end].to_owned(),
                    Token::Owned(bytes) => String::from_utf8(bytes).unwrap(),
                })
                .collect(),
        )
    }

    #[test]
    fn splits_on_whitespace() {
        assert_eq!(words(" a\tb\n\nc \r\n").unwrap(), ["a", "b", "c"]);
        assert!(words("").unwrap().is_empty());
    }

    #[test]
    fn quotes_and_backslashes() {
        assert_eq!(
            words(r#"'a b' "c d" e\ f g'h i'j "it's" 'say "hi"' '' \\"#).unwrap(),
            ["a b", "c d", "e f", "gh ij", "it's", "say \"hi\"", "", "\\"]
        );
    }

    #[test]
    fn plain_words_borrow() {
        let tokens = tokenize(b"plain 'quoted'").unwrap();
        assert!(matches!(tokens[0], Token::Range(0, 5)));
        assert!(matches!(tokens[1], Token::Owned(_)));
    }

    #[test]
    fn premature_end() {
        assert!(words("'open").is_none());
        assert!(words("trailing\\").is_none());
    }

    #[cfg(feature = "std")]
    #[test]
    fn a_non_utf8_path_is_not_an_empty_name() {
        let error = unicode_path(b"\xff").unwrap_err();
        assert!(matches!(error.kind, ResponseErrorKind::Io(_)));
        assert!(!error.path.as_os_str().is_empty());
    }
}
