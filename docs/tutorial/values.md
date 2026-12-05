# Values and defaults

[`examples/values.rs`](../../examples/values.rs) is a small build tool. What
the command line leaves unset comes from a variable, then from a fallback
variable, then from a default. One default is computed from another field.

```rust
/// Build a project.
#[derive(Args, Debug)]
#[arg(name = "mk")]
struct Mk {
    /// Jobs at once.
    #[arg(short, long, env, env_fallback("NPROC"), default = "1")]
    jobs: u32,
    /// Features to enable.
    #[arg(long, default = "std", default = "derive")]
    features: Vec<String>,
    /// The source directory.
    #[arg(positional, default = "src")]
    source: PathBuf,
    /// Where the output goes.
    #[arg(short, long, default_from(source, |source| source.with_extension("out")))]
    out: Option<PathBuf>,
    /// The cache server, parsed by `FromStr`.
    #[arg(long, from_str)]
    cache: Option<Ipv6Addr>,
    /// Wait for the cache.
    #[arg(long, bool_value)]
    wait: bool,
    /// The image size.
    #[arg(long, value_names("W", "H"))]
    size: Vec<u32>,
}
```

A bare `env` names the field in capitals, so `jobs` reads `JOBS`, then
`NPROC`. A repeated `default` on a `Vec` is one value each. `default_from`
builds `out` from `source` when `--out` was not given. `from_str` parses
`cache` with `Ipv6Addr`'s `FromStr`. `bool_value` makes a switch that also
takes `=true` and `=false`. `value_names` makes `--size` take two words.
Those attributes are on the
[`Args`](https://docs.rs/winnow-args/latest/winnow_args/derive.Args.html)
page.

With `JOBS` and `NPROC` unset, every default is filled in, and `out` follows
`source`:

```text
env -u JOBS -u NPROC cargo run -q --example values
```

```text
jobs 1, features ["std", "derive"], source "src", out Some("src.out")
cache None, wait false, size []
```

`JOBS` is read before `NPROC`. A source word replaces the default, and `out`
is that directory with the extension `out`:

```text
env JOBS=4 NPROC=8 cargo run -q --example values -- lib
```

```text
jobs 4, features ["std", "derive"], source "lib", out Some("lib.out")
cache None, wait false, size []
```

With `JOBS` unset and `NPROC=8`, `cargo run -q --example values -- lib` prints
`jobs 8`.

`--cache ::1` is an `Ipv6Addr`. `--wait=false` sets the switch false; alone,
`--wait` would be true. `--size` takes the two words named `W` and `H`:

```text
env -u JOBS -u NPROC cargo run -q --example values -- --cache ::1 --wait=false --size 640 480
```

```text
jobs 1, features ["std", "derive"], source "src", out Some("src.out")
cache Some(::1), wait false, size [640, 480]
```

Next: [Rules and errors](rules.md).
