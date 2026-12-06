#!/usr/bin/env bash
# release.sh — cut a winnow-args release end to end.
#
# Usage: scripts/release.sh [--dry-run] [--yes] [--pr N] [--skip-merge]
#   --dry-run      print the plan and validate packaging; change nothing
#   --yes, -y      skip the confirmation before the irreversible steps
#   --pr N         merge this PR first; default: the open PR with head release-$VERSION
#   --skip-merge   master already carries the `chore: release $VERSION` commit
#   --help, -h     show this help
#
# Steps: validate the tree (clean, changelog section present, the figures
# under docs/ fresh against their sources), gate on green CI, merge the
# release PR (rebase, keeping history linear), tag
# v$VERSION on the tip of origin/master, publish the five crates to crates.io
# in dependency order, create the GitHub release with the changelog section as
# notes. The release event itself triggers the Pages workflow, which deploys
# the tag's docs at the site root and under v$VERSION/.
#
# Requires: cargo (logged in to crates.io), gh (authenticated), curl, jq, git.
# Safe to re-run after a partial failure: merged PRs, pushed tags, published
# crates and existing releases are detected and skipped.

set -euo pipefail

cd "$(dirname "$0")/.."

# Dependencies before dependents: winnow-args pins the derive with `=` and
# dev-depends on spec; man and markdown depend on spec.
PUBLISH_ORDER=(
    winnow-args-derive
    winnow-args-spec
    winnow-args
    winnow-args-man
    winnow-args-markdown
)

# The crates.io sparse index lags a few seconds between a dependency landing
# and its dependents resolving it; retry that specific failure with backoff.
INDEX_LAG_RETRIES=${INDEX_LAG_RETRIES:-12}
INDEX_LAG_WAIT=${INDEX_LAG_WAIT:-30}
UA='winnow-args-release-script (https://github.com/lu-zero/winnow-args)'

DRY_RUN=no ASSUME_YES=no SKIP_MERGE=no PR_ARG=

die() { echo "release.sh: $*" >&2; exit 1; }
log() { printf '  %s\n' "$*"; }

usage() { sed -n '2,/^$/p' "$0" | sed 's/^# \{0,1\}//'; }

parse_args() {
    while [ $# -gt 0 ]; do
        case "$1" in
            --dry-run)   DRY_RUN=yes; shift ;;
            --yes|-y)    ASSUME_YES=yes; shift ;;
            --pr)        [ $# -ge 2 ] || die "--pr needs a number"; PR_ARG=$2; shift 2 ;;
            --skip-merge) SKIP_MERGE=yes; shift ;;
            --help|-h)   usage; exit 0 ;;
            *)           die "unknown flag: $1 (try --help)" ;;
        esac
    done
}

workspace_version() {
    awk '/^\[workspace.package\]/ {f=1; next}
         /^\[/ {f=0}
         f && /^version[[:space:]]*=/ {sub(/^[^=]*= */, ""); gsub(/"/, ""); print; exit}' Cargo.toml
}

# The release notes are the version's section of CHANGELOG.md, heading excluded.
changelog_notes() { # $1=version $2=outfile
    awk -v v="$1" '
        index($0, "## " v " (") == 1 {f=1; next}
        /^## / {f=0}
        f {print}
    ' CHANGELOG.md > "$2"
    [ -s "$2" ] || die "no changelog section for $1 in CHANGELOG.md"
}

# The figures comparison.svg and features.svg are generated from the tables in
# docs/COMPARISON.md; a release must not ship a stale one.
check_figures_fresh() {
    local rows tmp fig
    rows=$(grep -cE '^\|' docs/COMPARISON.md || true)
    [ "$rows" -ge 52 ] || die "docs/COMPARISON.md has $rows table rows, expected at least 52"
    for fig in comparison features; do
        tmp=$(mktemp)
        python3 "scripts/$fig.py" "$tmp"
        cmp -s "$tmp" "docs/$fig.svg" \
            || { rm -f "$tmp"; die "docs/$fig.svg is stale — run scripts/$fig.py docs/$fig.svg"; }
        rm -f "$tmp"
    done
}

crate_newest() { # $1=crate: newest version on crates.io, empty on error
    curl -s -H "User-Agent: $UA" "https://crates.io/api/v1/crates/$1" \
        | jq -r '.crate.newest_version // empty' 2>/dev/null || true
}

tag_exists() { git ls-remote --exit-code --tags origin "refs/tags/v$1" >/dev/null 2>&1; }

release_exists() { gh release view "v$1" >/dev/null 2>&1; }

resolve_pr() {
    if [ -n "$PR_ARG" ]; then echo "$PR_ARG"; return; fi
    local n
    n=$(gh pr list --state open --head "release-$VERSION" --json number --jq '.[0].number' 2>/dev/null || true)
    [ -n "$n" ] || die "no open PR with head release-$VERSION (pass --pr N or --skip-merge)"
    echo "$n"
}

gate_pr_checks() { # $1=pr: every CI check completed and green
    local pending failed
    pending=$(gh pr checks "$1" --json name,bucket --jq '[.[] | select(.bucket == "pending") | .name] | join(", ")')
    [ -z "$pending" ] || die "PR $1 has checks still running: $pending"
    failed=$(gh pr checks "$1" --json name,bucket --jq '[.[] | select(.bucket != "pass" and .bucket != "skipping") | .name + "=" + .bucket] | join(", ")')
    [ -z "$failed" ] || die "PR $1 has failing checks: $failed"
}

# Classify a `cargo publish` failure: already / index-lag / other.
classify_failure() {
    if printf '%s' "$1" | grep -qiE 'already (published|exists)|409'; then echo already
    elif printf '%s' "$1" | grep -q "candidate versions found which didn't match"; then echo index-lag
    else echo other; fi
}

publish_one() { # $1=crate
    local crate=$1 attempt=0 out kind
    local newest; newest=$(crate_newest "$crate")
    if [ "$newest" = "$VERSION" ]; then
        log "SKIP $crate $VERSION (already on crates.io)"
        return 0
    fi
    while :; do
        if out=$(cargo publish -p "$crate" 2>&1); then
            log "OK   $crate $VERSION published"
            return 0
        fi
        kind=$(classify_failure "$out")
        case "$kind" in
            already)
                log "SKIP $crate $VERSION (already on crates.io)"
                return 0
                ;;
            index-lag)
                attempt=$((attempt + 1))
                if [ "$attempt" -le "$INDEX_LAG_RETRIES" ]; then
                    log "WAIT $crate $VERSION: index lag, retry $attempt/$INDEX_LAG_RETRIES in ${INDEX_LAG_WAIT}s"
                    sleep "$INDEX_LAG_WAIT"
                    continue
                fi
                ;;
        esac
        log "FAIL $crate $VERSION"
        printf '%s\n' "$out" | sed 's/^/     /' >&2
        return 1
    done
}

packaging_dry_run() { # $1=crate
    local out kind
    if out=$(cargo publish -p "$1" --dry-run 2>&1); then
        log "OK   $1 $VERSION packaging valid"
        return 0
    fi
    kind=$(classify_failure "$out")
    # A dependent's workspace dep is not on the registry yet: expected here.
    if [ "$kind" = index-lag ]; then
        log "OK   $1 $VERSION packaging valid (dep not on registry yet)"
        return 0
    fi
    log "FAIL $1 $VERSION packaging invalid"
    printf '%s\n' "$out" | sed 's/^/     /' >&2
    return 1
}

merge_pr() { # $1=pr
    local state
    state=$(gh pr view "$1" --json state --jq .state)
    if [ "$state" = MERGED ]; then
        log "PR $1 already merged"
        return 0
    fi
    [ "$state" = OPEN ] || die "PR $1 is $state, not OPEN"
    if [ "$DRY_RUN" = no ]; then gate_pr_checks "$1"; fi
    gh pr merge "$1" --rebase >/dev/null
    log "merged PR $1 (rebase)"
}

check_tip() {
    local subject
    subject=$(git log -1 --format=%s origin/master)
    [ "$subject" = "chore: release $VERSION" ] \
        || die "origin/master tip is '$subject', expected 'chore: release $VERSION'"
}

sync_local_master() {
    git fetch -q origin master
    git show-ref --verify --quiet refs/heads/master || return 0
    if [ -n "$(git rev-list origin/master..master)" ]; then
        log "local master has unique commits; left untouched"
    elif [ "$(git rev-parse --abbrev-ref HEAD)" = master ]; then
        git reset -q --hard origin/master
    else
        git branch -f master origin/master
    fi
}

tag_and_push() {
    if tag_exists "$VERSION"; then
        log "tag v$VERSION already pushed"
        return 0
    fi
    git tag -a "v$VERSION" -m "winnow-args $VERSION" origin/master
    git push -q origin "v$VERSION"
    log "tagged v$VERSION on $(git rev-parse --short origin/master) and pushed"
}

create_release() {
    if release_exists "$VERSION"; then
        log "release v$VERSION already exists: $(gh release view "v$VERSION" --json url --jq .url)"
        return 0
    fi
    local notes
    notes=$(mktemp)
    changelog_notes "$VERSION" "$notes"
    gh release create "v$VERSION" --title "winnow-args $VERSION" --notes-file "$notes" >/dev/null
    rm -f "$notes"
    log "created release: $(gh release view "v$VERSION" --json url --jq .url)"
}

verify() {
    local c newest
    for c in "${PUBLISH_ORDER[@]}"; do
        newest=$(crate_newest "$c")
        [ "$newest" = "$VERSION" ] || die "verify: $c is $newest on crates.io, expected $VERSION"
    done
    release_exists "$VERSION" || die "verify: GitHub release v$VERSION missing"
    log "verified: all five crates at $VERSION on crates.io, release v$VERSION published"
}

print_plan() {
    local c newest action tag_action rel_action
    echo "Plan for winnow-args $VERSION:"
    if [ "$SKIP_MERGE" = yes ]; then
        log "skip merge (--skip-merge)"
    else
        log "merge PR $PR (rebase) once CI is green"
    fi
    if tag_exists "$VERSION"; then tag_action=skip; else tag_action=create; fi
    if release_exists "$VERSION"; then rel_action=skip; else rel_action=create; fi
    log "tag v$VERSION on origin/master: $tag_action"
    for c in "${PUBLISH_ORDER[@]}"; do
        newest=$(crate_newest "$c")
        if [ "$newest" = "$VERSION" ]; then action=skip; else action=publish; fi
        log "cargo publish -p $c: $action (crates.io has ${newest:-none})"
    done
    log "GitHub release 'winnow-args $VERSION' on v$VERSION with the changelog notes: $rel_action"
}

main() {
    parse_args "$@"

    local tool
    for tool in cargo gh curl jq git python3; do
        command -v "$tool" >/dev/null 2>&1 || die "$tool not found in PATH"
    done
    grep -q '^\[workspace\]' Cargo.toml 2>/dev/null || die "no [workspace] Cargo.toml — run from the workspace root"
    # Untracked files (target/, this script) do not affect what gets released.
    [ -z "$(git status --porcelain --untracked-files=no)" ] || die "working tree has uncommitted changes"

    local VERSION
    VERSION=$(workspace_version)
    [ -n "$VERSION" ] || die "no [workspace.package] version in Cargo.toml"

    local PR=
    if [ "$SKIP_MERGE" = no ]; then
        PR=$(resolve_pr)
    fi

    local notes
    notes=$(mktemp)
    changelog_notes "$VERSION" "$notes"   # fail early if the changelog lags the version
    rm -f "$notes"

    check_figures_fresh                   # fail early if a generated figure is stale

    print_plan

    if [ "$DRY_RUN" = yes ]; then
        echo
        echo "Dry-run: validating packaging only, nothing is merged, tagged, published or released."
        local rc=0 c
        for c in "${PUBLISH_ORDER[@]}"; do packaging_dry_run "$c" || rc=1; done
        return "$rc"
    fi

    if [ "$ASSUME_YES" = no ]; then
        echo
        echo "This merges, tags, pushes, publishes to crates.io and creates a GitHub release."
        printf "Type 'yes' to proceed: "
        local ans
        read -r ans || die "no confirmation (stdin closed — pass --yes)"
        [ "$ans" = yes ] || { echo "aborted."; exit 1; }
    fi
    echo

    git fetch -q origin master
    if [ "$SKIP_MERGE" = no ]; then
        merge_pr "$PR"
        git fetch -q origin master
    fi
    check_tip
    sync_local_master

    tag_and_push

    local c rc=0
    for c in "${PUBLISH_ORDER[@]}"; do
        publish_one "$c" || { rc=1; break; }   # a dependent cannot resolve until its dep lands
    done
    [ "$rc" -eq 0 ] || die "publish incomplete — fix and re-run; published crates are skipped"

    create_release

    verify
    echo
    echo "Released winnow-args $VERSION: https://github.com/lu-zero/winnow-args/releases/tag/v$VERSION"
}

main "$@"
