"""Palette for the generated figures, scoped to the figure so it works inline or as an image.

Light values hold 4.5:1 (text) and 3:1 (marks, bars) on white; dark values the
same on a near-black canvas. The background stays transparent: the embedding
page supplies the canvas."""

STYLE = """<style>
.wa-figure {
    --ink: #17181a;
    --muted: #6b6b6b;
    --accent: #2f8f8f;
    --green: #3e8e41;
    --partial: #5f8787;
    --bad: #c95050;
    --warn: #c46a6a;
}
@media (prefers-color-scheme: dark) {
    .wa-figure {
        --ink: #e6e6e6;
        --muted: #a8a8a8;
        --accent: #7fd1d1;
        --green: #7fd17f;
        --partial: #afd0d0;
        --bad: #ef7f7f;
        --warn: #e7a0a0;
    }
}
.wa-ink { fill: var(--ink); }
.wa-muted { fill: var(--muted); }
.wa-accent { fill: var(--accent); }
.wa-green { fill: var(--green); }
.wa-partial { fill: var(--partial); }
.wa-bad { fill: var(--bad); }
.wa-warn { fill: var(--warn); }
.wa-box-accent { fill: var(--accent); fill-opacity: 0.08; stroke: var(--accent); }
.wa-box-green { fill: var(--green); fill-opacity: 0.08; stroke: var(--green); }
.wa-line-muted { fill: none; stroke: var(--muted); }
.wa-line-green { fill: none; stroke: var(--green); }
.wa-grid { stroke: var(--muted); stroke-opacity: 0.35; }
.wa-arrow-muted { fill: var(--muted); }
.wa-arrow-green { fill: var(--green); }
.wa-stroke-green { stroke: var(--green); }
.wa-stroke-partial { stroke: var(--partial); }
.wa-stroke-bad { stroke: var(--bad); }
</style>"""
