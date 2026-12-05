# One of several flags

[`examples/group.rs`](../../examples/group.rs) holds the output format as one
enum. [`ArgGroup`](https://docs.rs/winnow-args/latest/winnow_args/derive.ArgGroup.html)
on the enum and `arg_group` on the field make each variant a member of one
group. Two members on the same line conflict. The field is not optional, so
a line with none of them is refused.

```rust
/// Write a report.
#[derive(Args, Debug)]
#[arg(name = "report", version = "1.0.0")]
struct Report {
    #[arg(arg_group)]
    format: Format,
    /// Pretty-print it.
    #[arg(long, requires("format"))]
    pretty: bool,
    /// The data to report on.
    #[arg(positional)]
    input: PathBuf,
}

/// How to print the report, held as one enum: each variant is one flag of
/// the `format` group.
#[derive(ArgGroup, Debug)]
#[arg(name = "format")]
enum Format {
    /// Print JSON.
    Json,
    /// Print YAML.
    Yaml,
    /// Write to a file instead.
    #[arg(short = 'o', long = "out", value_name = "FILE")]
    Out(PathBuf),
}
```

`--json` selects the `Json` variant. `-h` lists one row per member:
`--json`, `--yaml`, and `-o, --out <FILE>`.

```text
cargo run -q --example group -- --json data.csv
```

```text
Report { format: Json, pretty: false, input: "data.csv" }
```

`--json` and `--yaml` together are two members:

```text
cargo run -q --example group -- --json --yaml data.csv
```

```text
error: `--yaml` cannot be used with `--json`

For more information, try '--help'.
```

A line that names no member is the same refusal as `--pretty` without one.
`pretty` requires the group, and the group is required on its own. The
process exits with status 2:

```text
cargo run -q --example group -- data.csv
```

```text
error: one of --json, --yaml, --out is required (format)

For more information, try '--help'.
```

Next: [Subcommands](subcommands.md).
