#!/usr/bin/env python3
"""Copy the pages listed in SUMMARY.md into target/site-src for guidebook.

Links to files left out point at GitHub, docs.rs links name the version being
built, and api.md, the API reference page, is written here.
"""

import pathlib
import posixpath
import re
import shutil
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = ROOT / "target" / "site-src"
LINK = re.compile(r"(\]\()([^)\s]+)(\))")
DOCS_RS = re.compile(r"https://docs\.rs/(winnow-args[a-z-]*)/latest/")
API = "api.md"
CRATES = [
    ("winnow-args", "the parser, help, errors and the runtime the derives call"),
    ("winnow-args-derive", "the derives; the same pages are re-exported by `winnow-args`"),
    ("winnow-args-spec", "reads what the derives write under `WINNOW_ARGS_SPEC`"),
    ("winnow-args-man", "man pages from that data"),
    ("winnow-args-markdown", "markdown pages from that data"),
]
DERIVES = ["Args", "Subcommand", "ValueEnum", "Occurrence", "ArgGroup"]


def docs_rs(version: str, crate: str, path: str = "") -> str:
    return f"https://docs.rs/{crate}/{version}/{crate.replace('-', '_')}/{path}"


def api_page(version: str) -> str:
    release = "the latest release" if version == "latest" else version
    lines = ["# API reference", "", f"The rustdoc of each crate, on docs.rs, for {release}.", ""]
    lines += [f"- [`{crate}`]({docs_rs(version, crate)}): {what}." for crate, what in CRATES]
    lines += ["", "## The derives", "", "Each page lists every attribute its derive accepts, with examples.", ""]
    lines += [f"- [`#[derive({d})]`]({docs_rs(version, 'winnow-args', f'derive.{d}.html')})" for d in DERIVES]
    return "\n".join(lines) + "\n"


def rewrite(text: str, page: str, staged: set[str], images: dict[str, str], blob: str, tree: str, version: str) -> str:
    here = posixpath.dirname(page)

    def fix(m: re.Match) -> str:
        target = m.group(2)
        if re.match(r"^[a-z][a-z0-9+.-]*:|^#|^/", target):
            return m.group(0)
        path, _, anchor = target.partition("#")
        resolved = posixpath.normpath(posixpath.join(here, path))
        if resolved in images:
            path = posixpath.relpath(images[resolved], here)
        elif resolved in staged:
            return m.group(0)
        else:
            base = tree if (ROOT / resolved).is_dir() else blob
            return f"{m.group(1)}{base}{resolved}{'#' + anchor if anchor else ''}{m.group(3)}"
        return f"{m.group(1)}{path}{'#' + anchor if anchor else ''}{m.group(3)}"

    text = LINK.sub(fix, text)
    return DOCS_RS.sub(lambda m: f"https://docs.rs/{m.group(1)}/{version}/", text)


def main() -> None:
    # Links to files left out of the site point at this ref: the release tag
    # on a release build, master otherwise.
    ref = sys.argv[1] if len(sys.argv) > 1 else "master"
    version = ref[1:] if re.fullmatch(r"v\d+\.\d+\.\d+.*", ref) else "latest"
    blob = f"https://github.com/lu-zero/winnow-args/blob/{ref}/"
    tree = f"https://github.com/lu-zero/winnow-args/tree/{ref}/"
    summary = (ROOT / "site" / "SUMMARY.md").read_text(encoding="utf-8")
    pages = [p for p in re.findall(r"\]\(([^)]+\.md)\)", summary) if p != API]
    figures = sorted((ROOT / "docs").glob("*.svg"))
    images = {p.relative_to(ROOT).as_posix(): f"docs/images/{p.name}" for p in figures}
    sources = {dest: src for src, dest in images.items()}
    # guidebook resolves inlined SVG paths from the output root, not the page's directory
    sources.update({f"images/{p.name}": p.relative_to(ROOT).as_posix() for p in figures})
    staged = set(pages) | set(sources) | {API}
    shutil.rmtree(OUT, ignore_errors=True)
    for rel in sorted(staged - {API}):
        dest = OUT / rel
        dest.parent.mkdir(parents=True, exist_ok=True)
        if rel.endswith(".md"):
            text = (ROOT / rel).read_text(encoding="utf-8")
            dest.write_text(rewrite(text, rel, staged, images, blob, tree, version), encoding="utf-8")
        else:
            shutil.copyfile(ROOT / sources[rel], dest)
    (OUT / API).write_text(api_page(version), encoding="utf-8")
    (OUT / "SUMMARY.md").write_text(summary, encoding="utf-8")
    shutil.copyfile(ROOT / "site" / "book.json", OUT / "book.json")
    shutil.copytree(ROOT / "site" / "styles", OUT / "styles", dirs_exist_ok=True)


if __name__ == "__main__":
    main()
