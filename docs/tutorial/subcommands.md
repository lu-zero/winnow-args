# Subcommands

[`examples/subcommands.rs`](../../examples/subcommands.rs) is a package
manager. One variant is the default command. Flags of a flattened struct are
global, so they still bind after the subcommand's name. Package names are
completed by a function the program supplies.

```rust
/// A package manager.
#[derive(Args, Debug)]
#[arg(
    name = "pm",
    version = "1.0.0",
    default_subcommand = "install",
    default_subcommand_flags,
    default_subcommand_help,
    default_subcommand_on_empty,
    example("pm -pu firefox", header = "Update firefox, pretending")
)]
struct Pm {
    #[arg(flatten)]
    common: Common,
    #[arg(subcommand)]
    command: Command,
}

/// Flags every command takes.
#[derive(Args, Debug)]
struct Common {
    /// Print each step.
    #[arg(short, long, global)]
    verbose: bool,
    /// Install under this directory.
    #[arg(long, global, hint = "dir")]
    root: Option<String>,
}

#[derive(Subcommand, Debug)]
enum Command {
    /// Install packages.
    #[arg(alias = "i")]
    Install(Install),
    /// Remove packages.
    #[arg(alias = "rm")]
    // Read only through `Debug`.
    #[allow(dead_code)]
    Remove {
        /// Say what would be removed.
        #[arg(short = 'n', long)]
        dry_run: bool,
        /// The packages to remove.
        #[arg(positional, complete = packages)]
        packages: Vec<String>,
    },
}
```

`Install` is a struct with its own flags (`-u` and `-p`) and a package list.
`Remove` carries its fields on the variant. The attributes are on the
[`Args`](https://docs.rs/winnow-args/latest/winnow_args/derive.Args.html)
and
[`Subcommand`](https://docs.rs/winnow-args/latest/winnow_args/derive.Subcommand.html)
pages.

`default_subcommand_flags` lets `install`'s own flags select it, with the
word `install` left out. `-p` and `-u` are `pretend` and `update`:

```text
cargo run -q --example subcommands -- -pu firefox
```

```text
Common { verbose: false, root: None }
Install(Install { update: true, pretend: true, packages: ["firefox"] })
```

With no arguments, `default_subcommand_on_empty` runs that same command and
the package list is empty. `--help` prints the default command's page under
the program's, and marks `install` as `(default)`, which is
`default_subcommand_help`.

`-v` is global. It is set on `common` when it comes before `rm`. `rm -h`
lists `-v` and `--root` under `Global options`.

```text
cargo run -q --example subcommands -- -v rm -n vim
```

```text
Common { verbose: true, root: None }
Remove { dry_run: true, packages: ["vim"] }
```

Completion is the header's last step. With the binary on `PATH` as `pm`,
`source <(pm --bash-completion)` loads the script this branch prints:

```rust
    if let Some(answer) = Pm::completion_request(&args) {
        print!("{answer}");
        return;
    }
    if args.first().is_some_and(|a| a == "--bash-completion") {
        print!("{}", Pm::completion_script(Shell::Bash));
        return;
    }
```

```text
cargo run -q --example subcommands -- --bash-completion
```

```text
# Completion for pm, answered by `pm __complete_word__`.
_pm_complete() {
    local line ask= cur="${COMP_WORDS[COMP_CWORD]}"
    # Right after `--name=`, the current word is the `=` itself.
    [[ $cur == = ]] && cur=
    COMPREPLY=()
    while IFS= read -r line; do
        case $line in
            $'\001files') ask=f ;;
            $'\001dirs') ask=d ;;
            $'\001commands') ask=c ;;
            ?*) COMPREPLY+=("$line") ;;
        esac
    done < <(command pm __complete_word__ --shell bash --line "${COMP_LINE:0:COMP_POINT}" \
        --bash-word "${COMP_WORDS[COMP_CWORD]}" 2>/dev/null)
    if [[ -n $ask ]]; then
        [[ $ask == c ]] || compopt -o filenames 2>/dev/null
        local IFS=$'\n'
        COMPREPLY+=($(compgen -$ask -- "$cur"))
    fi
}
complete -F _pm_complete pm
```

The script calls the program back. `packages` answers that call. For the
word after `rm` the candidates are the four names it returns:

```rust
fn packages(_typed: &str) -> Vec<Candidate> {
    ["firefox", "fish", "vim", "virtualbox"]
        .into_iter()
        .map(|value| Candidate {
            value: value.to_owned(),
            help: "a package",
        })
        .collect()
}
```

```text
cargo run -q --example subcommands -- __complete_word__ --shell bash --line 'pm rm '
```

```text
firefox
fish
vim
virtualbox
```

Next: [Help and pages](help-and-pages.md).
