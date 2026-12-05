# Benchmarks

What a command line costs to parse in winnow-args, [usage](https://github.com/jdx/usage),
[bpaf](https://github.com/pacak/bpaf) and [clap](https://github.com/clap-rs/clap),
measured the way usage measures its own parser. The package is `bench`,
unpublished.

## What is compared

- **A small CLI**, `example`, with a bit of everything: counts, values,
  negation, optional values, a subcommand, positionals. It is written once per
  framework in `src/lib.rs`: the winnow-args derive (`wa`), a hand-written
  `dispatch!` (`wa-disp`), the combinators (`wa-comb`), usage, bpaf and clap.
  The lines parsed are `argv.txt`.
- **mise's whole CLI**, 211 commands, as usage's generator declares it for
  each framework (`shadows/`, vendored from usage with its license; ours,
  `mise-wa`, is translated from usage's by `just gen mise-shadow`). The lines
  are `mise-argv.txt`.
- **A CLI with rules**, `export`: requirements that depend on another flag
  (`required_if`), one that depends on two (`required_unless_all`), a default
  chosen by another flag (`default_if`), and a check of the parsed values
  (`validate`). It is `src/rules.rs`, in winnow-args, usage and clap; bpaf has
  none of these rules built in. The lines are `rules-argv.txt`.

`tests/` holds every framework to the same answer on every line, so the
numbers compare parsers that do the same thing. Where one cannot (bpaf has no
hyphen values, and cannot route words after `--` past a greedy positional),
the test skips it on those lines and says why.

## What is measured

Each framework has a `parse-n-*` binary that parses its arguments `PARSE_N`
times. A CLI parses once per process, so setup counts: clap and bpaf build
their parser inside the loop.

- **Instructions, cold**: the binary run with `PARSE_N=1` minus `PARSE_N=0`,
  one parse in a fresh process. Counted by cachegrind where valgrind runs, by
  `perf stat` (median of 31 runs) otherwise.
- **Time, cold**: the first parse of a fresh process, median of 31 processes.
- **Time, warm**: per parse in a hot loop, minimum and median over 2 000
  rounds (`time-sweep`); noise only ever adds time, so the minimum is the
  estimate.
- **Size**: the binary, stripped.

Instruction counts are the stable measure; times move with the machine.

## Running

```
just perf                           # every line of argv.txt, one table each
just perf -v --path /tmp/x a b c    # one line
SUITE=mise just perf                # mise's CLI, every line of mise-argv.txt
SUITE=rules just perf               # the CLI with rules, every line of rules-argv.txt
PROFILE=release-lto just perf       # one codegen unit and fat LTO
BPAF010=1 just perf                 # with the unreleased bpaf 0.10 as well
numactl -N 2 -m 2 taskset -c 64 just perf   # pinned, as the results below
```

`bpaf010/` is a crate of its own, outside the workspace: bpaf 0.10 is not
released and comes from git, pinned to commit `844357f`, so only `BPAF010=1`
builds it.

`just bench-examples`, `bench-shell` and `bench-ld` measure the two examples
and the brush and mold ports; they are described in the `justfile`.

## Results

Test hardware: an Ampere-1a desktop (aarch64, 128 cores, 3.4 GHz). `release`
profile, pinned to one core, `perf stat`, rustc/cargo 1.100.1, winnow 1.0.5,
usage 7.5, bpaf 0.9, clap 4.6.10. Cold instructions, warm time, stripped size,
each the median of three runs.
[TOOLCHAIN.md](./TOOLCHAIN.md) records the change from the 1.99.1 run and
compares the two compilers on the same host.

`example -v --path /tmp/x a b c`:

| framework | instructions | × usage | warm | size |
|---|---:|---:|---:|---:|
| winnow-args, derive | 3 014 | 0.6 | 198 ns | 389 KB |
| winnow-args, `dispatch!` | 3 315 | 0.6 | 253 ns | 389 KB |
| winnow-args, combinators | 4 573 | 0.8 | 418 ns | 389 KB |
| usage | 5 397 | 1 | 526 ns | 389 KB |
| bpaf 0.9 | 150 086 | 28 | 15.9 µs | 581 KB |
| clap 4 | 152 716 | 28 | 17.3 µs | 773 KB |
| bpaf 0.10, pre-release (`844357f`) | 143 842 | 27 | 17.2 µs | 837 KB |

`mise use -g node@20`, 211 commands declared:

| framework | instructions | × usage | warm | size |
|---|---:|---:|---:|---:|
| winnow-args, derive | 4 004 | 0.5 | 328 ns | 1.69 MB |
| usage | 7 397 | 1 | 810 ns | 1.13 MB |
| bpaf 0.10, pre-release (`844357f`) | 1 187 790 | 161 | 164 µs | 2.88 MB |
| clap 4 | 5 075 307 | 686 | 804 µs | 2.19 MB |
| bpaf 0.9 | 21 877 989 | 2 958 | 2.67 ms | 1.88 MB |

usage and winnow-args generate their parser at compile time; clap and bpaf
build theirs at each start, which is what grows with the number of commands.
winnow-args' binary is larger than usage's at mise's scale because each
struct's loop is its own code.

`export --format json --schema s.json --target t`, the rules CLI:

| framework | instructions | × usage | warm | size |
|---|---:|---:|---:|---:|
| winnow-args, derive | 1 543 | 0.4 | 160 ns | 389 KB |
| usage | 4 040 | 1 | 327 ns | 389 KB |
| clap 4 | 78 563 | 19 | 8.43 µs | 709 KB |

[`docs/PERF.md`](../docs/PERF.md) has every line, and what each feature cost
when it was added.
