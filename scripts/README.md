# Scripts

The figures under `docs/` are generated. Edit the source, then run the script:

```sh
scripts/architecture.py docs/architecture.svg
scripts/comparison.py docs/comparison.svg
scripts/features.py docs/features.svg
scripts/performance.py docs/performance.svg
```

- `architecture.py`: the diagram of `docs/ARCHITECTURE.md`. Boxes and arrows
  are placed by hand, in a 720 × 770 drawing.
- `comparison.py`: the comparison table shown in the READMEs, drawn from the
  tables in [`docs/COMPARISON.md`](../docs/COMPARISON.md) — that page is the
  single place to edit them.
- `features.py`: the coverage graph in the READMEs. It counts the marks in
  [`docs/COMPARISON.md`](../docs/COMPARISON.md).
- `performance.py`: the graph in the READMEs. The times are copied from
  [`benchmarks/README.md`](../benchmarks/README.md); update `PANELS` after a
  new measurement.

The colors for both themes live in `svg_theme.py`, scoped to the figure's root
so the same SVG works as an image and inlined in the site.

All need only Python 3.

## Release

`release.sh` cuts a release: once CI is green it merges the `release-$VERSION`
PR (rebase, linear history), tags `v$VERSION` on the tip of `master`, publishes
the five crates to crates.io in dependency order, and creates the GitHub
release with the changelog section as notes:

```sh
scripts/release.sh            # asks before the irreversible steps
scripts/release.sh --yes      # no prompt
scripts/release.sh --dry-run  # plan and packaging check only
```

It is safe to re-run after a partial failure: merged PRs, pushed tags,
published crates and existing releases are detected and skipped. The GitHub
release triggers the Pages workflow, which builds the docs from the tag and
deploys them at the site root and under `v$VERSION/` (see
`.github/workflows/pages.yml`).

Before the plan the script also fails if `docs/comparison.svg` or
`docs/features.svg` is stale against the tables in `docs/COMPARISON.md` —
that page is the single place to edit the comparison; regenerate the figures
with the scripts above.

## Release image

`docs/release-template.svg` is the 1600 × 900 image for a release post, in the
colors of `Palette::DEFAULT_256`. Replace `{{VERSION}}`, rewrite the four
feature rows and the mock `--help` to match the changelog, then render it to
`release.png` (needs `rsvg-convert`):

```sh
just release-card          # the workspace version
just release-card 0.7.0    # another one
```
