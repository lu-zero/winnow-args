//! Environment variables as a source of values, after the command line and
//! before defaults.

use std::borrow::Cow;
use std::cell::RefCell;
use std::ffi::{OsStr, OsString};

use winnow::stream::BStr;

use crate::error::Error;
use crate::value::FromArg;

thread_local! {
    static OVERRIDE: RefCell<Option<Vec<(OsString, OsString)>>> = const { RefCell::new(None) };
}

/// Run `f` with parses on this thread reading `vars` instead of the process
/// environment: for tests, which then need neither `unsafe` `set_var` nor to
/// serialize against each other.
pub fn with_env<R>(vars: &[(&str, &str)], f: impl FnOnce() -> R) -> R {
    let vars = vars
        .iter()
        .map(|(k, v)| (OsString::from(k), OsString::from(v)))
        .collect();
    /// Puts the previous override back, even when `f` panics.
    struct Restore(Option<Vec<(OsString, OsString)>>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OVERRIDE.with(|o| *o.borrow_mut() = self.0.take());
        }
    }
    let _restore = Restore(OVERRIDE.with(|o| o.replace(Some(vars))));
    f()
}

/// Whether [`with_env`] stands in for the environment on this thread: then
/// the process's surroundings, the terminal included, are not consulted either.
pub(crate) fn overridden() -> bool {
    OVERRIDE.with(|o| o.borrow().is_some())
}

/// The variable `name`, from the override set by [`with_env`] if there is one.
pub fn var(name: &str) -> Option<OsString> {
    OVERRIDE.with(|o| match &*o.borrow() {
        Some(vars) => vars
            .iter()
            .find(|(k, _)| k == OsStr::new(name))
            .map(|(_, v)| v.clone()),
        None => std::env::var_os(name),
    })
}

/// A switch set from the environment: true unless empty, `0`, `false`, `no` or `off`.
pub fn truthy(value: &OsStr) -> bool {
    !matches!(
        value.as_encoded_bytes(),
        b"" | b"0" | b"false" | b"no" | b"off"
    )
}

/// The variable `name` converted with [`FromArg`]; errors name it as `$name`.
pub fn value<T: FromArg>(name: &str) -> Result<Option<T>, Error> {
    let Some(raw) = var(name) else {
        return Ok(None);
    };
    let bytes = BStr::new(raw.as_encoded_bytes());
    T::from_arg(bytes)
        .map(Some)
        .map_err(|cause| Error::invalid_value(0, format!("${name}"), bytes, cause))
}

/// The variable `name` among those a command documents, found at compile
/// time by [`env_var!`](crate::env_var), which refuses a name not there.
#[doc(hidden)]
pub const fn documented(
    vars: &'static [crate::help::EnvVar],
    name: &str,
) -> Option<&'static crate::help::EnvVar> {
    let mut at = 0;
    while at < vars.len() {
        if crate::value::same(vars[at].name, name) {
            return Some(&vars[at]);
        }
        at += 1;
    }
    None
}

/// A documented variable read as [`env_var!`](crate::env_var) reads it:
/// unset is `None`; a value outside its `choices`, or one `T` refuses, is an
/// error naming it as `$NAME`, as a flag's variable is; a deprecated one
/// records a [`Warning`](crate::warn::Warning).
#[doc(hidden)]
pub fn documented_value<T: FromArg>(documented: &crate::help::EnvVar) -> Result<Option<T>, Error> {
    let name = documented.name;
    let Some(raw) = var(name) else {
        return Ok(None);
    };
    if let Some(deprecation) = documented.deprecated {
        crate::warn::record(crate::warn::Warning {
            kind: crate::warn::WarningKind::Env,
            name: name.to_owned(),
            deprecation: Some(*deprecation),
            replacement: None,
            message: None,
        });
    }
    let bytes = BStr::new(raw.as_encoded_bytes());
    let choices = documented.choices;
    if !choices.is_empty() && !choices.iter().any(|c| c.as_bytes() == &**bytes) {
        let cause = crate::value::ChoiceError { choices };
        return Err(Error::invalid_value(0, format!("${name}"), bytes, cause));
    }
    T::from_arg(bytes)
        .map(Some)
        .map_err(|cause| Error::invalid_value(0, format!("${name}"), bytes, cause))
}

/// What a program's [`unknown_env`](crate::help::UnknownEnv) check does with
/// a variable under its prefix that nothing reads. `None` says the default
/// message.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Verdict {
    /// Let it pass: something outside the command tree reads it.
    Ignore,
    /// Let it pass, recording a [`Warning`](crate::warn::Warning).
    Warn(Option<Cow<'static, str>>),
    /// Fail the parse with [`ErrorKind::UnknownEnv`](crate::ErrorKind::UnknownEnv).
    Error(Option<Cow<'static, str>>),
}

/// The variables set, from the override set by [`with_env`] if there is one.
fn vars() -> Vec<(OsString, OsString)> {
    OVERRIDE.with(|o| match &*o.borrow() {
        Some(vars) => vars.clone(),
        None => std::env::vars_os().collect(),
    })
}

/// Judge each variable set under `policy`'s prefix that nothing in
/// `command`'s tree reads: warnings are recorded, and the variables refused
/// are one error. Windows spells a name in any case, so there the
/// comparisons ignore it.
pub(crate) fn check_unknown(
    command: &'static crate::help::Command,
    policy: &crate::help::UnknownEnv,
) -> Result<(), Error> {
    let same = |a: &[u8], b: &[u8]| a == b || (cfg!(windows) && a.eq_ignore_ascii_case(b));
    let prefix = policy.prefix.as_bytes();
    let mut known: Vec<&'static str> = Vec::new();
    let mut stack = vec![command];
    while let Some(command) = stack.pop() {
        known.extend(command.items.iter().flat_map(|item| item.env_names));
        known.extend(command.env_vars.iter().map(|var| var.name));
        stack.extend(command.subcommands.iter().map(|sub| sub.command));
    }
    let mut unknown: Vec<(OsString, OsString)> = vars()
        .into_iter()
        .filter(|(name, _)| {
            let name = name.as_encoded_bytes();
            name.len() >= prefix.len()
                && same(&name[..prefix.len()], prefix)
                && !known.iter().any(|known| same(known.as_bytes(), name))
        })
        .collect();
    unknown.sort();
    let (mut refused, mut messages) = (Vec::new(), Vec::new());
    for (name, value) in unknown {
        let verdict = policy
            .check
            .map_or(Verdict::Error(None), |check| check(&name, &value));
        let name = name.to_string_lossy().into_owned();
        match verdict {
            Verdict::Ignore => {}
            Verdict::Warn(message) => crate::warn::record(crate::warn::Warning {
                kind: crate::warn::WarningKind::UnknownEnv,
                name,
                deprecation: None,
                replacement: None,
                message: message.map(Cow::into_owned),
            }),
            Verdict::Error(None) => refused.push(name),
            Verdict::Error(Some(message)) => messages.push(message.into_owned()),
        }
    }
    if refused.is_empty() && messages.is_empty() {
        return Ok(());
    }
    Err(Error::unknown_env(policy.prefix, &refused).said(messages))
}
