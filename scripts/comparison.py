#!/usr/bin/env python3
"""Write the comparison table as a figure: comparison.py docs/comparison.svg

The rows come from the tables in docs/COMPARISON.md, the single place to edit
them."""
import pathlib
import sys
from svg_theme import STYLE

FONT = "ui-sans-serif,system-ui,Segoe UI,Helvetica,Arial,sans-serif"
INK, MUTED, ACCENT = "ink", "muted", "accent"
NAMES = ["winnow-args", "usage", "bpaf", "clap"]
MARKS = {"✓": "green", "~": "partial", "–": "bad"}
LABELS = [("green", "built in"), ("partial", "with some work"), ("bad", "not offered")]
W, PAD, LABEL_W, COL_W = 844, 10, 280, 136
SIZE, NOTE, LINE = 10.5, 9.5, 12
CHAR = 5.2  # rough width of a label character at SIZE
out = []


def esc(s):
    return s.replace("&", "&amp;").replace("<", "&lt;").replace(">", "&gt;")


def text(x, y, value, anchor="start", colour=MUTED, weight=None, size=SIZE, centred=False):
    w = f' font-weight="{weight}"' if weight else ""
    c = ' dominant-baseline="central"' if centred else ""
    out.append(
        f'<text x="{x:.1f}" y="{y:.1f}" font-family="{FONT}" font-size="{size}" '
        f'class="wa-{colour}" text-anchor="{anchor}"{c}{w}>{esc(value)}</text>'
    )


def wrap(label):
    words, lines, cur = label.split(), [], ""
    for word in words:
        if cur and (len(cur) + 1 + len(word)) * CHAR > LABEL_W - 6:
            lines.append(cur)
            cur = word
        else:
            cur = f"{cur} {word}".strip()
    if cur:
        lines.append(cur)
    return lines


def mark(cx, cy, colour):
    if colour == "green":
        out.append(
            f'<path d="M {cx - 5:.1f} {cy + 0.5:.1f} L {cx - 1.5:.1f} {cy + 4:.1f} L {cx + 5.5:.1f} {cy - 3.5:.1f}" '
            f'class="wa-stroke-green" stroke-width="2.2" fill="none" stroke-linecap="round" stroke-linejoin="round"/>'
        )
    elif colour == "partial":
        out.append(
            f'<path d="M {cx - 5.5:.1f} {cy + 1.5:.1f} q 2.75 -5 5.5 0 t 5.5 0" '
            f'class="wa-stroke-partial" stroke-width="2" fill="none" stroke-linecap="round"/>'
        )
    else:
        out.append(
            f'<line x1="{cx - 4.5:.1f}" y1="{cy:.1f}" x2="{cx + 4.5:.1f}" y2="{cy:.1f}" '
            f'class="wa-stroke-bad" stroke-width="2.2" stroke-linecap="round"/>'
        )


def parse(path):
    sections, heading = [], None
    for line in path.read_text(encoding="utf-8").splitlines():
        if line.startswith("## "):
            heading = line[3:].strip()
            sections.append((heading, []))
        elif line.startswith("|") and heading:
            cells = [c.strip() for c in line.strip("|").split("|")]
            if len(cells) != 5 or not cells[0] or set(cells[0]) <= set("-:"):
                continue
            row = []
            for cell in cells[1:]:
                kind = MARKS.get(cell[:1])
                note = cell[1:].strip().replace("`", "") if kind else cell.replace("`", "")
                row.append((kind, note))
            sections[-1][1].append((cells[0], row))
    return sections


src = pathlib.Path(__file__).resolve().parent.parent / "docs" / "COMPARISON.md"
sections = parse(src)
flat = [row for _, rows in sections for row in rows]
total = len(flat)
counts = {k: sum(1 for _, cells in flat if cells[0][0] == k) for k in MARKS.values()}
if not total or sum(counts.values()) != total:
    sys.exit("comparison.py: no mark read in some row's winnow-args cell of " + str(src))

CX = PAD + LABEL_W
text(PAD, 24, "Features matched against usage, bpaf and clap", colour=ACCENT, weight=600, size=14)
text(PAD, 42, f"{total} features · winnow-args: {counts['green']} built in, "
     f"{counts['partial']} with some work, {counts['bad']} not offered", size=11.5)

y = 54
for n, name in enumerate(NAMES):
    text(CX + n * COL_W + COL_W / 2, y, name, "middle",
         INK if n == 0 else MUTED, 600 if n == 0 else None, centred=True)
y += 14

body_top = y
for heading, rows in sections:
    y += 24
    text(PAD, y - 12, heading, colour=ACCENT, weight=600, centred=True)
    for feature, cells in rows:
        lines = wrap(feature)
        h = 8 + LINE * len(lines)
        cy = y + h / 2
        for i, line in enumerate(lines):
            text(PAD, cy + (i - (len(lines) - 1) / 2) * LINE, line, colour=INK, centred=True)
        for n, (kind, note) in enumerate(cells):
            col_cx = CX + n * COL_W + COL_W / 2
            if kind and note:
                group = 16 + len(note) * 4.7
                start = col_cx - group / 2
                mark(start + 6, cy, kind)
                text(start + 16, cy, note, colour=INK, size=NOTE)
            elif kind:
                mark(col_cx, cy, kind)
            else:
                text(col_cx, cy, note, "middle", colour=INK, size=NOTE, centred=True)
        out.append(f'<line x1="{PAD}" y1="{y + h:.1f}" x2="{W - PAD}" y2="{y + h:.1f}" '
                   f'style="stroke: var(--muted); stroke-opacity: 0.55" stroke-width="1"/>')
        y += h
body_bottom = y

out.insert(0, f'<rect x="{CX}" y="{body_top}" width="{COL_W}" height="{body_bottom - body_top}" '
              f'style="fill: var(--accent); fill-opacity: 0.07"/>')

y += 24
for i, (kind, label) in enumerate(LABELS):
    x = PAD + i * 200
    mark(x + 6, y, kind)
    text(x + 18, y, label)
H = y + 12

svg = (
    f'<svg xmlns="http://www.w3.org/2000/svg" class="wa-figure" width="{W}" height="{H}" '
    f'viewBox="0 0 {W} {H}" role="img" aria-label="Comparison of {total} features: winnow-args '
    f'{counts["green"]} built in, {counts["partial"]} with some work, {counts["bad"]} not offered, '
    f'against usage, bpaf and clap.">\n{STYLE}\n'
    f'<rect width="{W}" height="{H}" fill="none"/>\n' + "\n".join(out) + "\n</svg>\n"
)
open(sys.argv[1], "w", encoding="utf-8").write(svg)
