//! Colors for help and errors, for the terminal at hand.
//!
//! Terminals show 16, 256 or 16 million colors. [`Depth::detect`] reads the
//! environment, and a [`Theme`] offers a [`Palette`] for each depth: the richest one
//! the terminal can show is used, and a color deeper than the terminal is
//! mapped to the nearest one it has. The default theme uses only the 16 basic
//! colors, which the terminal's own theme defines — so they suit light and
//! dark backgrounds alike.
//!
//! A program that keeps variables of its own, as a shell does, detects from
//! them instead with [`Depth::detect_with`].

use alloc::string::String;
use core::fmt::Write as _;
#[cfg(feature = "std")]
use std::ffi::OsString;

/// How many colors a terminal shows. Ordered: a deeper terminal shows
/// everything a shallower one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[non_exhaustive]
pub enum Depth {
    /// No color and no attributes: a pipe, a file, `NO_COLOR`.
    None,
    /// The 16 basic colors, bold, underline: every color terminal.
    Ansi16,
    /// The xterm 256-color palette: `TERM=*-256color`.
    Ansi256,
    /// 24-bit color: `COLORTERM=truecolor`.
    TrueColor,
}

impl Depth {
    /// The depth for a stream that is (or is not) a terminal, from the
    /// environment:
    ///
    /// - a non-empty `NO_COLOR` means none, and it wins over `FORCE_COLOR`;
    /// - `FORCE_COLOR=0` or `false` means none too;
    /// - `FORCE_COLOR` (`1`–`3`, or empty/`true` for 1) is a minimum depth,
    ///   not the depth: a terminal that can show more still does.
    ///   `CLICOLOR_FORCE` (not `0`) gives color even to a pipe;
    /// - otherwise none for a pipe, `CLICOLOR=0`, `TERM=dumb`, or no `TERM`
    ///   at all;
    /// - then 24-bit for `COLORTERM=truecolor`/`24bit`, a `TERM` ending in
    ///   `direct` or `truecolor`, or iTerm2; 256 for a `TERM` ending in
    ///   `256`/`256color` or Apple's Terminal; else 16.
    ///
    /// Under [`with_env`](crate::with_env) the stream never counts as a
    /// terminal, so the answer depends only on the variables given.
    #[cfg(feature = "std")]
    pub fn detect(is_terminal: bool) -> Depth {
        let is_terminal = is_terminal && !crate::env::overridden();
        Depth::detect_with(is_terminal, crate::env::var)
    }

    /// [`detect`](Depth::detect), reading the variables from `var` instead of
    /// the environment: for a program that keeps variables of its own, such
    /// as a shell, whose `NO_COLOR=1 cmd` or `unset NO_COLOR` the process
    /// environment does not show. `var` returns `None` for a variable that is
    /// not set. `is_terminal` is taken as given, under
    /// [`with_env`](crate::with_env) too.
    ///
    /// ```
    /// use winnow_args::color::Depth;
    ///
    /// let vars = |name: &str| match name {
    ///     "TERM" => Some("xterm-256color".into()),
    ///     _ => None,
    /// };
    /// assert_eq!(Depth::detect_with(true, vars), Depth::Ansi256);
    /// assert_eq!(Depth::detect_with(false, vars), Depth::None);
    /// ```
    #[cfg(feature = "std")]
    pub fn detect_with(is_terminal: bool, var: impl Fn(&str) -> Option<OsString>) -> Depth {
        let text = |name| var(name).and_then(|v| v.into_string().ok());
        if var("NO_COLOR").is_some_and(|v| !v.is_empty()) {
            return Depth::None;
        }
        let forced = match text("FORCE_COLOR").as_deref() {
            Some("" | "true") => Depth::Ansi16,
            // A refusal, not "unset": nothing below turns color back on.
            Some("false" | "0") => return Depth::None,
            Some(level) => match level.parse::<u8>() {
                Ok(0) => return Depth::None,
                Ok(1) | Err(_) => Depth::Ansi16,
                Ok(2) => Depth::Ansi256,
                Ok(_) => Depth::TrueColor,
            },
            None if var("CLICOLOR_FORCE").is_some_and(|v| !v.is_empty() && v != "0") => {
                Depth::Ansi16
            }
            None => Depth::None,
        };
        let term = text("TERM");
        if forced == Depth::None {
            let refused = var("CLICOLOR").is_some_and(|v| v == "0");
            let dumb = term.as_deref().is_none_or(|term| term == "dumb");
            if !is_terminal || refused || dumb {
                return Depth::None;
            }
        }
        let term = term.as_deref().unwrap_or_default();
        let program = text("TERM_PROGRAM");
        let detected = if matches!(text("COLORTERM").as_deref(), Some("truecolor" | "24bit"))
            || term.ends_with("direct")
            || term.ends_with("truecolor")
            || program.as_deref() == Some("iTerm.app")
        {
            Depth::TrueColor
        } else if term.ends_with("256")
            || term.ends_with("256color")
            || program.as_deref() == Some("Apple_Terminal")
        {
            Depth::Ansi256
        } else {
            Depth::Ansi16
        };
        detected.max(forced)
    }
}

/// The 16 basic colors. What they look like is the terminal theme's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[allow(missing_docs, reason = "the names are the colors")]
pub enum Ansi {
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    White,
    BrightBlack,
    BrightRed,
    BrightGreen,
    BrightYellow,
    BrightBlue,
    BrightMagenta,
    BrightCyan,
    BrightWhite,
}

impl Ansi {
    const ALL: [Ansi; 16] = [
        Ansi::Black,
        Ansi::Red,
        Ansi::Green,
        Ansi::Yellow,
        Ansi::Blue,
        Ansi::Magenta,
        Ansi::Cyan,
        Ansi::White,
        Ansi::BrightBlack,
        Ansi::BrightRed,
        Ansi::BrightGreen,
        Ansi::BrightYellow,
        Ansi::BrightBlue,
        Ansi::BrightMagenta,
        Ansi::BrightCyan,
        Ansi::BrightWhite,
    ];

    /// Its index, 0–15, as in the 256-color palette.
    pub const fn index(self) -> u8 {
        self as u8
    }

    /// The SGR foreground code: 30–37, 90–97.
    const fn code(self) -> u8 {
        let i = self.index();
        if i < 8 { 30 + i } else { 90 + i - 8 }
    }

    /// xterm's default RGB for it, to measure other colors against.
    const fn rgb(self) -> (u8, u8, u8) {
        match self {
            Ansi::Black => (0, 0, 0),
            Ansi::Red => (205, 0, 0),
            Ansi::Green => (0, 205, 0),
            Ansi::Yellow => (205, 205, 0),
            Ansi::Blue => (0, 0, 238),
            Ansi::Magenta => (205, 0, 205),
            Ansi::Cyan => (0, 205, 205),
            Ansi::White => (229, 229, 229),
            Ansi::BrightBlack => (127, 127, 127),
            Ansi::BrightRed => (255, 0, 0),
            Ansi::BrightGreen => (0, 255, 0),
            Ansi::BrightYellow => (255, 255, 0),
            Ansi::BrightBlue => (92, 92, 255),
            Ansi::BrightMagenta => (255, 0, 255),
            Ansi::BrightCyan => (0, 255, 255),
            Ansi::BrightWhite => (255, 255, 255),
        }
    }
}

/// A foreground color at any depth.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Color {
    /// One of the 16 basic colors.
    Ansi(Ansi),
    /// An entry of the xterm 256-color palette.
    Ansi256(u8),
    /// 24-bit color.
    Rgb(u8, u8, u8),
}

/// The six levels of each channel in the 256-color cube (entries 16–231).
const CUBE: [u8; 6] = [0, 95, 135, 175, 215, 255];

impl Color {
    /// The depth it needs.
    pub const fn depth(self) -> Depth {
        match self {
            Color::Ansi(_) => Depth::Ansi16,
            Color::Ansi256(_) => Depth::Ansi256,
            Color::Rgb(..) => Depth::TrueColor,
        }
    }

    /// Its approximate RGB (xterm's defaults for the palette colors).
    pub fn rgb(self) -> (u8, u8, u8) {
        match self {
            Color::Ansi(a) => a.rgb(),
            Color::Ansi256(n @ 0..=15) => Ansi::ALL[usize::from(n)].rgb(),
            Color::Ansi256(n @ 16..=231) => {
                let n = n - 16;
                let level = |i: u8| CUBE[usize::from(i)];
                (level(n / 36), level(n / 6 % 6), level(n % 6))
            }
            Color::Ansi256(n) => {
                let gray = 8 + (n - 232) * 10;
                (gray, gray, gray)
            }
            Color::Rgb(r, g, b) => (r, g, b),
        }
    }

    /// The nearest color a terminal of `depth` can show; `None` for
    /// [`Depth::None`].
    pub fn at(self, depth: Depth) -> Option<Color> {
        match depth {
            Depth::None => None,
            _ if self.depth() <= depth => Some(self),
            Depth::Ansi256 => Some(Color::Ansi256(to_256(self.rgb()))),
            Depth::Ansi16 | Depth::TrueColor => Some(Color::Ansi(to_16(self.rgb()))),
        }
    }

    /// Append the SGR parameters that select it as the foreground.
    fn write_sgr(self, out: &mut String) {
        let _ = match self {
            Color::Ansi(a) => write!(out, "{}", a.code()),
            Color::Ansi256(n) => write!(out, "38;5;{n}"),
            Color::Rgb(r, g, b) => write!(out, "38;2;{r};{g};{b}"),
        };
    }
}

/// Squared distance between two colors, weighted for how the eye sees them.
fn distance((r1, g1, b1): (u8, u8, u8), (r2, g2, b2): (u8, u8, u8)) -> u32 {
    let d = |a: u8, b: u8| u32::from(a.abs_diff(b)).pow(2);
    2 * d(r1, r2) + 4 * d(g1, g2) + 3 * d(b1, b2)
}

/// The nearest basic color: by hue when the color has one, since a muted
/// tint is nearer to gray by distance and a palette of tints would all come
/// out as the same gray; a gray by distance.
fn to_16(rgb: (u8, u8, u8)) -> Ansi {
    let (r, g, b) = (i32::from(rgb.0), i32::from(rgb.1), i32::from(rgb.2));
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let chroma = max - min;
    if chroma < 32 {
        return Ansi::ALL
            .into_iter()
            .min_by_key(|a| distance(a.rgb(), rgb))
            .unwrap_or(Ansi::White);
    }
    // The hue in degrees, then the nearest of the six at 0, 60, … 300.
    let hue = if max == r {
        (60 * (g - b) / chroma + 360) % 360
    } else if max == g {
        120 + 60 * (b - r) / chroma
    } else {
        240 + 60 * (r - g) / chroma
    };
    let (normal, bright) = match (hue + 30) / 60 % 6 {
        0 => (Ansi::Red, Ansi::BrightRed),
        1 => (Ansi::Yellow, Ansi::BrightYellow),
        2 => (Ansi::Green, Ansi::BrightGreen),
        3 => (Ansi::Cyan, Ansi::BrightCyan),
        4 => (Ansi::Blue, Ansi::BrightBlue),
        _ => (Ansi::Magenta, Ansi::BrightMagenta),
    };
    if distance(bright.rgb(), rgb) < distance(normal.rgb(), rgb) {
        bright
    } else {
        normal
    }
}

/// The nearest entry of the cube or the gray ramp (16–255): the basic colors
/// are left out, since their look is the terminal theme's.
fn to_256(rgb: (u8, u8, u8)) -> u8 {
    let level = |c: u8| {
        CUBE.iter()
            .enumerate()
            .min_by_key(|(_, l)| l.abs_diff(c))
            .map_or(0, |(i, _)| i as u8)
    };
    let (r, g, b) = (level(rgb.0), level(rgb.1), level(rgb.2));
    let cube = 16 + 36 * r + 6 * g + b;
    let average = (u16::from(rgb.0) + u16::from(rgb.1) + u16::from(rgb.2)) / 3;
    let step = (average.saturating_sub(3) / 10).min(23) as u8;
    let gray = 232 + step;
    if distance(Color::Ansi256(gray).rgb(), rgb) < distance(Color::Ansi256(cube).rgb(), rgb) {
        gray
    } else {
        cube
    }
}

/// How to paint one kind of text: a color and attributes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Paint {
    /// The foreground color, if any.
    pub fg: Option<Color>,
    /// Bold (or bright, on some terminals).
    pub bold: bool,
    /// Dim.
    pub dim: bool,
    /// Italic.
    pub italic: bool,
    /// Underlined.
    pub underline: bool,
}

impl Paint {
    /// Nothing: the text as the terminal shows it.
    pub const NONE: Paint = Paint {
        fg: None,
        bold: false,
        dim: false,
        italic: false,
        underline: false,
    };

    /// In `color`.
    pub const fn fg(color: Color) -> Paint {
        Paint {
            fg: Some(color),
            ..Paint::NONE
        }
    }

    /// In one of the basic colors.
    pub const fn ansi(color: Ansi) -> Paint {
        Paint::fg(Color::Ansi(color))
    }

    /// And bold.
    pub const fn bold(self) -> Paint {
        Paint { bold: true, ..self }
    }

    /// And dim.
    pub const fn dim(self) -> Paint {
        Paint { dim: true, ..self }
    }

    /// And italic.
    pub const fn italic(self) -> Paint {
        Paint {
            italic: true,
            ..self
        }
    }

    /// And underlined.
    pub const fn underline(self) -> Paint {
        Paint {
            underline: true,
            ..self
        }
    }

    /// The deepest color it uses.
    pub const fn depth(self) -> Depth {
        match self.fg {
            Some(color) => color.depth(),
            None => Depth::Ansi16,
        }
    }

    /// A paint from SGR parameters as `GCC_COLORS` spells them: numbers
    /// joined by `;`. `1` bold, `2` dim, `3` italic, `4` underline, `30`–`37`
    /// and `90`–`97` the basic colors, `38;5;N` and `38;2;R;G;B` deeper ones,
    /// `39` no color, `0`, an empty field and the empty string nothing,
    /// `22`–`24` take an attribute off. `None` for anything else, a background included.
    pub fn parse_sgr(spec: &str) -> Option<Paint> {
        let mut paint = Paint::NONE;
        if spec.is_empty() {
            return Some(paint);
        }
        // An empty field is `0`, as a terminal reads it; a sign is no SGR.
        let code = |text: &str| match text {
            "" => Some(0),
            _ if text.starts_with('+') => None,
            _ => text.parse::<u8>().ok(),
        };
        let mut codes = spec.split(';');
        let number = |codes: &mut dyn Iterator<Item = &str>| code(codes.next()?);
        while let Some(text) = codes.next() {
            match code(text)? {
                0 => paint = Paint::NONE,
                1 => paint.bold = true,
                2 => paint.dim = true,
                3 => paint.italic = true,
                4 => paint.underline = true,
                22 => (paint.bold, paint.dim) = (false, false),
                23 => paint.italic = false,
                24 => paint.underline = false,
                n @ (30..=37 | 90..=97) => {
                    let index = if n < 90 { n - 30 } else { n - 90 + 8 };
                    paint.fg = Some(Color::Ansi(Ansi::ALL[usize::from(index)]));
                }
                38 => {
                    paint.fg = Some(match number(&mut codes)? {
                        5 => Color::Ansi256(number(&mut codes)?),
                        2 => {
                            let r = number(&mut codes)?;
                            let g = number(&mut codes)?;
                            Color::Rgb(r, g, number(&mut codes)?)
                        }
                        _ => return None,
                    });
                }
                39 => paint.fg = None,
                _ => return None,
            }
        }
        Some(paint)
    }

    /// Append `text` painted for a terminal of `depth`: one SGR sequence,
    /// the text, a reset. Plain when `depth` is [`Depth::None`] or there is
    /// nothing to paint.
    pub fn write(self, out: &mut String, depth: Depth, text: &str) {
        if depth == Depth::None || self == Paint::NONE {
            out.push_str(text);
            return;
        }
        out.push_str("\u{1b}[");
        let mut first = true;
        let mut sep = |out: &mut String| {
            if !first {
                out.push(';');
            }
            first = false;
        };
        for (on, code) in [
            (self.bold, '1'),
            (self.dim, '2'),
            (self.italic, '3'),
            (self.underline, '4'),
        ] {
            if on {
                sep(out);
                out.push(code);
            }
        }
        if let Some(color) = self.fg.and_then(|c| c.at(depth)) {
            sep(out);
            color.write_sgr(out);
        }
        out.push('m');
        out.push_str(text);
        out.push_str("\u{1b}[0m");
    }
}

/// A paint for each kind of text in help and errors.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Palette {
    /// `Options:` and the other headings.
    pub header: Paint,
    /// The `Usage:` heading, which clap styles apart; `None` paints it as
    /// `header`, as the built-in palettes do.
    pub usage: Option<Paint>,
    /// The program's name in the usage line.
    pub program: Paint,
    /// Flags as typed: `-v`, `--verbose`, `--no-cache`, and `--` in the usage line.
    pub flag: Paint,
    /// Subcommand names and their aliases.
    pub command: Paint,
    /// Value names: all of `<PATH>`, the name in `[FILE]`.
    pub placeholder: Paint,
    /// `error:`.
    pub error: Paint,
    /// The part of the command line an error is about.
    pub invalid: Paint,
    /// What an error says is missing: something to type.
    pub valid: Paint,
    /// The environment variable in `[env: …]`.
    pub env: Paint,
    /// The value in `[default: …]`.
    pub default: Paint,
    /// Each value in `[possible values: …]`.
    pub choice: Paint,
    /// What frames the rest: the labels of `[env: …]`, `[default: …]` and
    /// `[possible values: …]`, the brackets of an optional `[NAME]`, and `...`.
    pub dim: Paint,
    /// A `` `quoted` `` span in a description.
    pub code: Paint,
    /// An `*emphasized*` span in a description.
    pub emphasis: Paint,
    /// A `**strong**` span in a description.
    pub strong: Paint,
}

impl Palette {
    /// Nothing painted.
    pub const PLAIN: Palette = Palette {
        header: Paint::NONE,
        usage: None,
        program: Paint::NONE,
        flag: Paint::NONE,
        command: Paint::NONE,
        placeholder: Paint::NONE,
        error: Paint::NONE,
        invalid: Paint::NONE,
        valid: Paint::NONE,
        env: Paint::NONE,
        default: Paint::NONE,
        choice: Paint::NONE,
        dim: Paint::NONE,
        code: Paint::NONE,
        emphasis: Paint::NONE,
        strong: Paint::NONE,
    };

    /// The default in the 16 basic colors: greens for what is typed, cyans
    /// for structure and values, no yellow. Bold cyan headings, bold green
    /// flags and subcommands, cyan value names, the program plain; cyan
    /// environment variables, green defaults, bright green possible values,
    /// dim labels and brackets, bold `` `code` ``, italic `*emphasis*`, bold
    /// `**strong**`;
    /// bold red `error:`, red for what was typed wrong, green for what is
    /// missing.
    pub const DEFAULT: Palette = Palette {
        header: Paint::ansi(Ansi::Cyan).bold(),
        usage: None,
        program: Paint::NONE,
        flag: Paint::ansi(Ansi::Green).bold(),
        command: Paint::ansi(Ansi::Green).bold(),
        placeholder: Paint::ansi(Ansi::Cyan),
        error: Paint::ansi(Ansi::Red).bold(),
        invalid: Paint::ansi(Ansi::Red),
        valid: Paint::ansi(Ansi::Green),
        env: Paint::ansi(Ansi::Cyan),
        default: Paint::ansi(Ansi::Green),
        choice: Paint::ansi(Ansi::BrightGreen),
        dim: Paint::NONE.dim(),
        code: Paint::NONE.bold(),
        emphasis: Paint::NONE.italic(),
        strong: Paint::NONE.bold(),
    };

    /// [`Palette::DEFAULT`] in tamer tints of the 256-color palette, readable
    /// on dark and light backgrounds: bold teal 73 (`#5fafaf`) headings, bold
    /// green 71 (`#5faf5f`) flags and subcommands, slate teal 109 (`#87afaf`)
    /// value names; teal 37 (`#00afaf`) environment variables, sea green 72
    /// (`#5faf87`) defaults, green 71 possible values, gray 245 labels and
    /// brackets, bold `` `code` ``, italic `*emphasis*`, bold `**strong**`;
    /// bold red 167
    /// (`#d75f5f`) `error:`, rose 174 (`#d78787`) for what was typed wrong,
    /// sage 108 (`#87af87`) for what is missing.
    pub const DEFAULT_256: Palette = Palette {
        header: Paint::fg(Color::Ansi256(73)).bold(),
        usage: None,
        program: Paint::NONE,
        flag: Paint::fg(Color::Ansi256(71)).bold(),
        command: Paint::fg(Color::Ansi256(71)).bold(),
        placeholder: Paint::fg(Color::Ansi256(109)),
        error: Paint::fg(Color::Ansi256(167)).bold(),
        invalid: Paint::fg(Color::Ansi256(174)),
        valid: Paint::fg(Color::Ansi256(108)),
        env: Paint::fg(Color::Ansi256(37)),
        default: Paint::fg(Color::Ansi256(72)),
        choice: Paint::fg(Color::Ansi256(71)),
        dim: Paint::fg(Color::Ansi256(245)),
        code: Paint::NONE.bold(),
        emphasis: Paint::NONE.italic(),
        strong: Paint::NONE.bold(),
    };

    /// No color in help: bold underlined headings and bold program, flags and
    /// commands, everything else plain. Color only in errors: bold red
    /// `error:`, yellow for what was typed wrong, green for what is missing.
    pub const CLAP: Palette = Palette {
        header: Paint::NONE.bold().underline(),
        usage: None,
        program: Paint::NONE.bold(),
        flag: Paint::NONE.bold(),
        command: Paint::NONE.bold(),
        placeholder: Paint::NONE,
        error: Paint::ansi(Ansi::Red).bold(),
        invalid: Paint::ansi(Ansi::Yellow),
        valid: Paint::ansi(Ansi::Green),
        env: Paint::NONE,
        default: Paint::NONE,
        choice: Paint::NONE,
        dim: Paint::NONE,
        code: Paint::NONE,
        emphasis: Paint::NONE,
        strong: Paint::NONE,
    };

    /// The palette with the roles `spec` names repainted. `spec` is `GCC_COLORS`
    /// style: `role=SGR` entries joined by `:`, as `error=01;31:flag=38;5;71`
    /// (see [`Paint::parse_sgr`]). The roles are the field names; an entry
    /// with an unknown role or an SGR that is not understood is skipped.
    pub fn with_spec(mut self, spec: &str) -> Palette {
        for entry in spec.split(':') {
            let Some((role, sgr)) = entry.split_once('=') else {
                continue;
            };
            let Some(paint) = Paint::parse_sgr(sgr) else {
                continue;
            };
            match role {
                "header" => self.header = paint,
                "usage" => self.usage = Some(paint),
                "program" => self.program = paint,
                "flag" => self.flag = paint,
                "command" => self.command = paint,
                "placeholder" => self.placeholder = paint,
                "error" => self.error = paint,
                "invalid" => self.invalid = paint,
                "valid" => self.valid = paint,
                "env" => self.env = paint,
                "default" => self.default = paint,
                "choice" => self.choice = paint,
                "dim" => self.dim = paint,
                "code" => self.code = paint,
                "emphasis" => self.emphasis = paint,
                "strong" => self.strong = paint,
                _ => {}
            }
        }
        self
    }

    /// [`with_spec`](Palette::with_spec) for the environment variable `var`,
    /// if it is set: the user's palette, as `GCC_COLORS` is.
    #[cfg(feature = "std")]
    pub fn with_env(self, var: &str) -> Palette {
        match crate::env::var(var).and_then(|spec| spec.into_string().ok()) {
            Some(spec) => self.with_spec(&spec),
            None => self,
        }
    }

    /// The deepest color any role uses.
    pub const fn depth(&self) -> Depth {
        let usage = match self.usage {
            Some(paint) => paint,
            None => self.header,
        };
        let roles = [
            self.header,
            usage,
            self.program,
            self.flag,
            self.command,
            self.placeholder,
            self.error,
            self.invalid,
            self.valid,
            self.env,
            self.default,
            self.choice,
            self.dim,
            self.code,
            self.emphasis,
            self.strong,
        ];
        let mut deepest = Depth::Ansi16;
        let mut i = 0;
        while i < roles.len() {
            let depth = roles[i].depth();
            if depth as u8 > deepest as u8 {
                deepest = depth;
            }
            i += 1;
        }
        deepest
    }
}

/// Palettes for each depth: the richest one a terminal can show is used.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Theme {
    /// For every color terminal; the fallback for the others.
    pub ansi16: Palette,
    /// For 256-color terminals, if different.
    pub ansi256: Option<Palette>,
    /// For 24-bit terminals, if different.
    pub truecolor: Option<Palette>,
}

impl Theme {
    /// [`Palette::DEFAULT`] on 16-color terminals, [`Palette::DEFAULT_256`] on
    /// 256-color and 24-bit ones.
    pub const DEFAULT: Theme = Theme {
        ansi16: Palette::DEFAULT,
        ansi256: Some(Palette::DEFAULT_256),
        truecolor: None,
    };

    /// One palette at every depth (its colors mapped down where deeper than
    /// the terminal).
    pub const fn uniform(palette: Palette) -> Theme {
        Theme {
            ansi16: palette,
            ansi256: None,
            truecolor: None,
        }
    }

    /// The palette for a terminal of `depth`.
    pub fn palette(&self, depth: Depth) -> Palette {
        match depth {
            Depth::None => Palette::PLAIN,
            Depth::Ansi16 => self.ansi16,
            Depth::Ansi256 => self.ansi256.unwrap_or(self.ansi16),
            Depth::TrueColor => self.truecolor.or(self.ansi256).unwrap_or(self.ansi16),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colors_map_to_the_nearest_the_terminal_has() {
        let orange = Color::Rgb(255, 135, 0);
        assert_eq!(orange.at(Depth::TrueColor), Some(orange));
        assert_eq!(orange.at(Depth::Ansi256), Some(Color::Ansi256(208)));
        assert_eq!(orange.at(Depth::Ansi16), Some(Color::Ansi(Ansi::Yellow)));
        assert_eq!(orange.at(Depth::None), None);
        // Pure hues and grays land on their exact entries.
        assert_eq!(
            Color::Rgb(0, 255, 255).at(Depth::Ansi256),
            Some(Color::Ansi256(51))
        );
        assert_eq!(
            Color::Rgb(128, 128, 128).at(Depth::Ansi256),
            Some(Color::Ansi256(244))
        );
        assert_eq!(
            Color::Ansi256(196).at(Depth::Ansi16),
            Some(Color::Ansi(Ansi::BrightRed))
        );
        // A basic color is shown as itself everywhere.
        let cyan = Color::Ansi(Ansi::Cyan);
        assert_eq!(cyan.at(Depth::Ansi256), Some(cyan));
    }

    #[test]
    fn sgr_parameters_make_a_paint() {
        assert_eq!(
            Paint::parse_sgr("01;31"),
            Some(Paint::ansi(Ansi::Red).bold())
        );
        assert_eq!(
            Paint::parse_sgr("4;38;5;71"),
            Some(Paint::fg(Color::Ansi256(71)).underline())
        );
        assert_eq!(
            Paint::parse_sgr("38;2;1;2;3"),
            Some(Paint::fg(Color::Rgb(1, 2, 3)))
        );
        assert_eq!(
            Paint::parse_sgr("1;92;22"),
            Some(Paint::ansi(Ansi::BrightGreen))
        );
        assert_eq!(Paint::parse_sgr(""), Some(Paint::NONE));
        assert_eq!(Paint::parse_sgr("1;0"), Some(Paint::NONE));
        // A background, a half-written color and a word are not understood.
        assert_eq!(Paint::parse_sgr("1;;31"), Some(Paint::ansi(Ansi::Red)));
        for bad in ["41", "38;5", "38;7;1", "bold", "300", "+1"] {
            assert_eq!(Paint::parse_sgr(bad), None, "{bad}");
        }
    }

    #[test]
    fn a_spec_repaints_the_roles_it_names() {
        let palette =
            Palette::DEFAULT.with_spec("error=01;35:flag=:bogus=1:usage=4:code=zz:nonsense");
        assert_eq!(palette.error, Paint::ansi(Ansi::Magenta).bold());
        assert_eq!(palette.flag, Paint::NONE);
        assert_eq!(palette.usage, Some(Paint::NONE.underline()));
        // Skipped entries leave their role as it was.
        assert_eq!(palette.code, Palette::DEFAULT.code);
        assert_eq!(palette.header, Palette::DEFAULT.header);
    }

    #[cfg(feature = "std")]
    #[test]
    fn the_environment_names_the_spec() {
        let colors = |vars: &[(&str, &str)]| {
            crate::with_env(vars, || Palette::DEFAULT.with_env("EM_COLORS"))
        };
        assert_eq!(colors(&[]), Palette::DEFAULT);
        assert_eq!(
            colors(&[("EM_COLORS", "header=32")]).header,
            Paint::ansi(Ansi::Green)
        );
    }

    #[test]
    fn a_paint_is_one_sequence() {
        let mut out = String::new();
        Paint::ansi(Ansi::Yellow)
            .bold()
            .write(&mut out, Depth::Ansi16, "Usage:");
        assert_eq!(out, "\u{1b}[1;33mUsage:\u{1b}[0m");
        out.clear();
        Paint::fg(Color::Rgb(1, 2, 3))
            .underline()
            .write(&mut out, Depth::TrueColor, "x");
        assert_eq!(out, "\u{1b}[4;38;2;1;2;3mx\u{1b}[0m");
        out.clear();
        Paint::ansi(Ansi::BrightCyan).write(&mut out, Depth::Ansi16, "x");
        assert_eq!(out, "\u{1b}[96mx\u{1b}[0m");
        out.clear();
        Paint::ansi(Ansi::Red).write(&mut out, Depth::None, "x");
        assert_eq!(out, "x");
    }

    #[test]
    fn a_uniform_theme_maps_its_palette_down() {
        let theme = Theme::uniform(Palette::DEFAULT_256);
        assert_eq!(theme.palette(Depth::TrueColor), Palette::DEFAULT_256);
        assert_eq!(theme.palette(Depth::Ansi256), Palette::DEFAULT_256);
        // In 16 colors each role keeps its hue: none collapses to gray.
        let shown = |paint: Paint| paint.fg.and_then(|c| c.at(Depth::Ansi16));
        let palette = theme.palette(Depth::Ansi16);
        let ansi = |a| Some(Color::Ansi(a));
        assert_eq!(shown(palette.header), ansi(Ansi::Cyan));
        assert_eq!(shown(palette.flag), ansi(Ansi::Green));
        assert_eq!(shown(palette.placeholder), ansi(Ansi::Cyan));
        assert_eq!(shown(palette.error), ansi(Ansi::Red));
        assert_eq!(shown(palette.invalid), ansi(Ansi::Red));
        assert_eq!(shown(palette.valid), ansi(Ansi::Green));
    }

    #[test]
    fn a_theme_uses_the_richest_palette_the_terminal_shows() {
        let rich = Palette {
            header: Paint::fg(Color::Rgb(255, 135, 0)),
            ..Palette::DEFAULT
        };
        let theme = Theme {
            truecolor: Some(rich),
            ..Theme::DEFAULT
        };
        assert_eq!(theme.palette(Depth::TrueColor), rich);
        assert_eq!(theme.palette(Depth::Ansi256), Palette::DEFAULT_256);
        assert_eq!(
            Theme::DEFAULT.palette(Depth::TrueColor),
            Palette::DEFAULT_256
        );
        assert_eq!(Theme::DEFAULT.palette(Depth::Ansi16), Palette::DEFAULT);
        assert_eq!(theme.palette(Depth::None), Palette::PLAIN);
        assert_eq!(rich.depth(), Depth::TrueColor);
        assert_eq!(Palette::DEFAULT.depth(), Depth::Ansi16);
        assert_eq!(Palette::DEFAULT_256.depth(), Depth::Ansi256);
    }
}
