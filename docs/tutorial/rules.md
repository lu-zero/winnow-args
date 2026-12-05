# Rules and errors

[`examples/rules.rs`](../../examples/rules.rs) is a deploy command. Two flags
are required, one more is required for production, two flags conflict in the
program's own words, and `validate` checks the struct after the line is
read. The choices are a [`ValueEnum`](https://docs.rs/winnow-args/latest/winnow_args/derive.ValueEnum.html):
each variant's doc comment says what the value means.

```rust
/// Deploy a release.
#[derive(Args, Debug)]
#[arg(name = "deploy", version = "1.0.0", validate = check)]
struct Deploy {
    /// Where to deploy.
    #[arg(long)]
    target: Target,
    /// The release to deploy.
    #[arg(long, value_name = "TAG")]
    release: String,
    /// The approver, needed for production.
    #[arg(long, required_if("--target", "production"))]
    approver: Option<String>,
    /// How to roll it out.
    #[arg(long, default = "rolling")]
    strategy: Strategy,
    /// Wait for the health checks.
    #[arg(long, bool_value)]
    wait: bool,
    /// Traffic shifted per step, as a range.
    #[arg(long, value_names("FROM", "TO"))]
    shift: Vec<u8>,
    /// Print what would be done.
    #[arg(long, conflicts("--wait", message = "{0} never waits: drop {1}"))]
    dry_run: bool,
}

#[derive(ValueEnum, Debug, PartialEq)]
enum Target {
    /// The shared test cluster
    Staging,
    /// Customers see it
    Production,
}

#[derive(ValueEnum, Debug)]
enum Strategy {
    /// Replace the instances a few at a time
    Rolling,
    /// Start a second set and switch over
    BlueGreen,
    /// Send a share of the traffic first
    Canary,
}

fn check(d: &Deploy) -> Result<(), Error> {
    if !d.shift.is_empty() && !matches!(d.strategy, Strategy::Canary) {
        return Err(Error::invalid("--shift needs --strategy canary"));
    }
    Ok(())
}
```

`target` and `release` have no default, so a bare line names both. The
process exits with status 2:

```text
cargo run -q --example rules
```

```text
error: the following required arguments were not provided:

      --target <TARGET>  Where to deploy. [possible values: staging, production]
      --release <TAG>    The release to deploy.

For more information, try '--help'.
```

`required_if` asks for `--approver` when the target is production. This is
the line the example's header runs:

```text
cargo run -q --example rules -- --target production --release v2
```

```text
error: `--approver` is required by `--target=production`

For more information, try '--help'.
```

The conflict's `message` is the error. `{0}` is the flag that was set and
`{1}` is the one it rejects:

```text
cargo run -q --example rules -- --target staging --release v2 --dry-run --wait
```

```text
error: --dry-run never waits: drop --wait

For more information, try '--help'.
```

`validate` runs `check` on the struct. `--shift` without a canary strategy
is refused, in the words that function returns:

```text
cargo run -q --example rules -- --target staging --release v2 --shift 10 50
```

```text
error: --shift needs --strategy canary

For more information, try '--help'.
```

`-h` puts the value names on the flag's line. `--help` gives each value the
doc comment of its variant.

```text
cargo run -q --example rules -- -h
```

```text
Deploy a release.

Usage: deploy [OPTIONS]

Options:
      --target <TARGET>       Where to deploy. [possible values: staging,
                              production]
      --release <TAG>         The release to deploy.
      --approver <APPROVER>   The approver, needed for production.
      --strategy <STRATEGY>   How to roll it out. [default: rolling] [possible
                              values: rolling, blue-green, canary]
      --wait[=<BOOL>]         Wait for the health checks. [possible values:
                              true, false]
      --shift <FROM> <TO>...  Traffic shifted per step, as a range.
      --dry-run               Print what would be done.
  -h, --help                  Print help (see more with '--help')
  -V, --version               Print version
```

```text
cargo run -q --example rules -- --help
```

```text
Deploy a release.

Usage: deploy [OPTIONS]

Options:
      --target <TARGET>
          Where to deploy.

          Possible values:
          - staging: The shared test cluster
          - production: Customers see it

      --release <TAG>
          The release to deploy.

      --approver <APPROVER>
          The approver, needed for production.

      --strategy <STRATEGY>
          How to roll it out.
          [default: rolling]

          Possible values:
          - rolling: Replace the instances a few at a time
          - blue-green: Start a second set and switch over
          - canary: Send a share of the traffic first

      --wait[=<BOOL>]
          Wait for the health checks.
          [possible values: true, false]

      --shift <FROM> <TO>...
          Traffic shifted per step, as a range.

      --dry-run
          Print what would be done.

  -h, --help
          Print help (see a summary with '-h')

  -V, --version
          Print version
```

A value that is none of those, such as `--strategy canry`, is refused and
the error names `canary` as a close spelling.

Next: [One of several flags](groups.md).
