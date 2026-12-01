# winnow-args-markdown

[![LICENSE](https://img.shields.io/badge/license-MIT%20OR%20Apache--2.0-blue.svg)](#license)
[![Crates.io](https://img.shields.io/crates/v/winnow-args-markdown.svg)](https://crates.io/crates/winnow-args-markdown)
[![docs.rs](https://docs.rs/winnow-args-markdown/badge.svg)](https://docs.rs/winnow-args-markdown)
[![CI](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml/badge.svg)](https://github.com/lu-zero/winnow-args/actions/workflows/ci.yml)
[![dependency status](https://deps.rs/repo/github/lu-zero/winnow-args/status.svg)](https://deps.rs/repo/github/lu-zero/winnow-args)

Renders a command stitched by [winnow-args-spec](https://docs.rs/winnow-args-spec)
as one Markdown page per subcommand.

```rust,no_run
use std::path::Path;
use winnow_args_spec::Catalog;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Written by `WINNOW_ARGS_SPEC=/abs/target/spec cargo check`.
    let catalog = Catalog::load(Path::new("target/spec"))?;
    let command = catalog.stitch(&catalog.root()?)?;
    for (name, page) in winnow_args_markdown::render_pages(&command, "tool")? {
        std::fs::write(Path::new("md").join(name), page)?;
    }
    Ok(())
}
```

A page is named after its command, `tool-use-add.md`, and a subcommand is a
link to its own page. A `multicall` program's commands are named alone,
`ls.md`, with the usage under both names. A description's `` `code` ``,
`*emphasized*` and `**strong**` spans are written as Markdown's own, and
other Markdown in it is escaped.

The repository's
[examples](https://github.com/lu-zero/winnow-args/tree/HEAD/examples) have a
whole generator, for one target or another.

## License

MIT or Apache-2.0, at your option: [`LICENSE-MIT`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-MIT),
[`LICENSE-APACHE`](https://github.com/lu-zero/winnow-args/blob/HEAD/LICENSE-APACHE).
