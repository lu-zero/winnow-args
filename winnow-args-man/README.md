# winnow-args-man

[![LICENSE](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Crates.io](https://img.shields.io/crates/v/winnow-args-man.svg)](https://crates.io/crates/winnow-args-man)
[![docs.rs](https://docs.rs/winnow-args-man/badge.svg)](https://docs.rs/winnow-args-man)
[![CI](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml/badge.svg)](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml)
[![dependency status](https://deps.rs/repo/github/lu-zero/winnow-args/status.svg)](https://deps.rs/repo/github/lu-zero/winnow-args)

Renders a command stitched by [winnow-args-spec](https://docs.rs/winnow-args-spec)
as one [roff](https://docs.rs/roff) man page per subcommand.

```rust,no_run
use std::path::Path;
use winnow_args_spec::Catalog;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Written by `WINNOW_ARGS_SPEC=/abs/target/spec cargo check`.
    let catalog = Catalog::load(Path::new("target/spec"))?;
    let command = catalog.stitch(&catalog.root()?)?;
    for (name, page) in winnow_args_man::Manual::default().render_pages(&command, "tool")? {
        std::fs::write(Path::new("man").join(name), page)?;
    }
    Ok(())
}
```

A page is named after its command, `tool-use-add.1`. A `multicall`
program's commands are named alone, `ls.1`, with the usage under both
names, and each shown alias is a page that sources its command's with
`.so`. `Manual` holds the header's date, source and title;
`Manual::date_of` turns `SOURCE_DATE_EPOCH` into the date. A description's
`` `code` `` and `**strong**` spans are bold, its `*emphasized*` ones
italic; the backticks are kept and the stars dropped.

The repository's
[examples](https://github.com/lu-zero/winnow-args/tree/HEAD/examples) have a
whole generator, for one target or another.

## License

MIT or Apache-2.0, at your option: [`LICENSE-MIT`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-MIT),
[`LICENSE-APACHE`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-APACHE).
