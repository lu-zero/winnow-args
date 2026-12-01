# winnow-args-derive

[![LICENSE](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Crates.io](https://img.shields.io/crates/v/winnow-args-derive.svg)](https://crates.io/crates/winnow-args-derive)
[![docs.rs](https://docs.rs/winnow-args-derive/badge.svg)](https://docs.rs/winnow-args-derive)
[![CI](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml/badge.svg)](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml)
[![dependency status](https://deps.rs/repo/github/lu-zero/winnow-args/status.svg)](https://deps.rs/repo/github/lu-zero/winnow-args)

The derive macros of [winnow-args](https://crates.io/crates/winnow-args):
`Args`, `Subcommand`, `ValueEnum` and `Occurrence`.

Depend on `winnow-args`, which re-exports them under its `derive` feature (on
by default); this crate is not meant to be used on its own. The attributes
each derive accepts are listed in its documentation.

## License

MIT or Apache-2.0, at your option: [`LICENSE-MIT`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-MIT),
[`LICENSE-APACHE`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-APACHE).
