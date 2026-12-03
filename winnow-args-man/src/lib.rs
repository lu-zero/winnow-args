#![doc = include_str!("../README.md")]
#![warn(missing_docs)]

use roff::{Inline, Roff};
use winnow_args_spec::marks::{Mark, pieces};
use winnow_args_spec::words::{Word, example_words};
use winnow_args_spec::{
    Command, Deprecated, EnvVar, Item, Page, Sub, append_sentence, applet_aliases, pages,
};

/// Header fields of a manual page. They are not part of the command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Manual {
    /// Section number, usually `"1"`.
    pub section: String,
    /// The date in the center of the header. Empty leaves it out.
    pub date: String,
    /// The source in the left of the footer, as `tool 1.2.3`. Empty leaves it
    /// out.
    pub source: String,
    /// The manual title in the center of the header. Empty leaves `man`'s
    /// default for the section ("General Commands Manual" for 1).
    pub manual: String,
}

impl Default for Manual {
    fn default() -> Self {
        Self {
            section: "1".to_owned(),
            date: String::new(),
            source: String::new(),
            manual: String::new(),
        }
    }
}

impl Manual {
    /// The day `seconds` after the Unix epoch falls on, in UTC, as a header
    /// shows it: `2026-10-10`. A reproducible build passes
    /// `SOURCE_DATE_EPOCH`.
    pub fn date_of(seconds: u64) -> String {
        // Days to a civil date, counted from a March that starts the year.
        let days = seconds / 86_400 + 719_468;
        let (era, day_of_era) = (days / 146_097, days % 146_097);
        let year_of_era =
            (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
        let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
        let month = (5 * day_of_year + 2) / 153;
        let day = day_of_year - (153 * month + 2) / 5 + 1;
        let (month, year) = if month < 10 {
            (month + 3, year_of_era + era * 400)
        } else {
            (month - 9, year_of_era + era * 400 + 1)
        };
        format!("{year:04}-{month:02}-{day:02}")
    }

    /// The root page and one page per visible subcommand.
    ///
    /// Each pair is `(file name, roff)`. `tool use` in section 1 is
    /// `tool-use.1`. Two paths that join to one name are an error. A
    /// `multicall` program's commands are pages of their own, `ls.1`, and
    /// each of their shown aliases a page that sources the command's.
    pub fn render_pages(
        &self,
        root: &Command,
        bin: &str,
    ) -> Result<Vec<(String, String)>, winnow_args_spec::Error> {
        let section = &self.section;
        let pages = pages(root, bin)?;
        let aliases = applet_aliases(root, &pages)?;
        let mut out: Vec<(String, String)> = pages
            .iter()
            .map(|page| (format!("{}.{section}", page.stem()), self.render(page)))
            .collect();
        // `man` reads `.so` from the top of the tree, in the directory of
        // the section's number: `man1/ls.1`, `man3/ls.3x`.
        let mut dir: String = section.chars().take_while(char::is_ascii_digit).collect();
        if dir.is_empty() {
            dir.clone_from(section);
        }
        for (alias, name) in aliases {
            let page = format!(".so man{dir}/{name}.{section}\n");
            out.push((format!("{alias}.{section}"), page));
        }
        Ok(out)
    }

    /// One roff page, with the command's help rendered as man sections.
    pub fn render(&self, page: &Page<'_>) -> String {
        let command = page.command;
        let mut doc = Roff::new();
        let name = page.stem();
        // The title as the command is written, as clap's pages have it. The
        // fields after the section go up to the last one given: an empty one
        // would replace the default `man` shows for it ("General Commands
        // Manual" for the manual's name).
        let mut header = vec![arg(&name), arg(&self.section)];
        let fields = [&self.date, &self.source, &self.manual];
        let given = fields.iter().rposition(|field| !field.is_empty());
        if let Some(last) = given {
            header.extend(fields[..=last].iter().map(|field| arg(field)));
        }
        doc.control("TH", header.iter().map(String::as_str));
        doc.control("SH", ["NAME"]);
        let about = one_line(if command.about.is_empty() {
            command.long_about.as_str()
        } else {
            command.about.as_str()
        });
        if about.is_empty() {
            doc.text([bold(&name)]);
        } else {
            let mut line = vec![bold(&name), roman(" - ")];
            line.extend(prose(&about));
            doc.text(line);
        }

        doc.control("SH", ["SYNOPSIS"]);
        for (n, line) in page.usage().lines().enumerate() {
            if n > 0 {
                doc.control("br", std::iter::empty::<&str>());
            }
            doc.text([roman(line)]);
        }

        let before = command.before();
        let body = command.prose();
        let effect = command
            .effect
            .map(|effect| format!("Effect: {}.", effect.label()));
        let deprecated = page.deprecated.map(Deprecated::note);
        let notes = command.notes().into_iter().chain(effect.as_deref());
        let notes: Vec<&str> = notes.chain(deprecated.as_deref()).collect();
        if !before.is_empty() || !body.is_empty() || !notes.is_empty() {
            doc.control("SH", ["DESCRIPTION"]);
            if !before.is_empty() {
                doc.text(prose(before));
            }
            if !body.is_empty() {
                if !before.is_empty() {
                    doc.control("PP", std::iter::empty::<&str>());
                }
                doc.text(prose(body));
            }
            for (index, note) in notes.into_iter().enumerate() {
                if index > 0 || !body.is_empty() || !before.is_empty() {
                    doc.control("PP", std::iter::empty::<&str>());
                }
                doc.text([roman(note)]);
            }
        }

        let subs: Vec<&Sub> = command.subcommands.iter().filter(|sub| !sub.hide).collect();
        if !subs.is_empty() {
            doc.control("SH", ["COMMANDS"]);
            for sub in subs {
                let mut tag = vec![bold(&sub.name)];
                for alias in &sub.aliases {
                    tag.push(roman(", "));
                    tag.push(bold(alias));
                }
                term(&mut doc, tag, &command.sub_about(sub));
            }
        }

        let grouped = command.grouped();
        if !grouped.arguments.is_empty() {
            doc.control("SH", ["ARGUMENTS"]);
            for item in grouped.arguments {
                item_tp(&mut doc, item);
            }
        }
        let builtins = command.builtins();
        if !grouped.options.is_empty() || !builtins.is_empty() {
            doc.control("SH", ["OPTIONS"]);
            for item in grouped.options {
                item_tp(&mut doc, item);
            }
            for (synopsis, blurb) in builtins {
                term(&mut doc, vec![bold(synopsis)], blurb);
            }
        }
        for (title, items) in grouped.headings {
            doc.control("SH", [heading_arg(title).as_str()]);
            if let Some(help) = command.heading_help(title) {
                doc.text(prose(help));
            }
            for item in items {
                item_tp(&mut doc, item);
            }
        }
        if !page.globals.is_empty() {
            doc.control("SH", ["GLOBAL OPTIONS"]);
            for item in &page.globals {
                item_tp(&mut doc, item);
            }
        }
        let env_vars: Vec<&EnvVar> = command.listed_env_vars().collect();
        let fields: Vec<&Item> = command.env_fields().collect();
        if !env_vars.is_empty() || !fields.is_empty() {
            doc.control("SH", ["ENVIRONMENT"]);
            for item in fields {
                let name = item.env.as_deref().unwrap_or_default();
                described_tp(&mut doc, vec![bold(name)], item);
            }
            for env in env_vars {
                env_tp(&mut doc, env);
            }
        }
        if !command.outputs.is_empty() {
            doc.control("SH", ["OUTPUT FORMATS"]);
            for output in &command.outputs {
                let mut what = output.help.clone();
                for more in [
                    output.default.then(|| "The default.".to_owned()),
                    Some(&output.framing)
                        .filter(|framing| !framing.is_empty())
                        .map(|framing| format!("Framing: {framing}.")),
                ]
                .into_iter()
                .flatten()
                {
                    append_sentence(&mut what, &more);
                }
                term(&mut doc, vec![bold(&output.name)], &what);
            }
        }
        if !command.exit_codes.is_empty() {
            doc.control("SH", ["EXIT STATUS"]);
            for exit in &command.exit_codes {
                term(&mut doc, vec![bold(exit.code.to_string())], &exit.help);
            }
        }
        if !command.examples.is_empty() {
            doc.control("SH", ["EXAMPLES"]);
            for example in &command.examples {
                doc.control("PP", std::iter::empty::<&str>());
                if !example.header.is_empty() {
                    doc.text(prose(&format!("{}:", example.header)));
                    doc.control("br", std::iter::empty::<&str>());
                }
                if !example.help.is_empty() {
                    doc.text(prose(&example.help));
                    doc.control("br", std::iter::empty::<&str>());
                }
                doc.text(example_line(&example.code, page));
            }
        }
        let after = command.after();
        // A .TP keeps following lines in that tagged paragraph until a paragraph macro.
        if !after.is_empty() {
            doc.control("PP", std::iter::empty::<&str>());
            doc.text(prose(after));
        }
        if let Some(version) = command.package_version.as_deref().filter(|v| !v.is_empty()) {
            doc.control("SH", ["VERSION"]);
            doc.text([roman(format!("v{version}"))]);
        }
        if let Some(author) = command.author.as_deref().filter(|a| !a.is_empty()) {
            doc.control("SH", ["AUTHORS"]);
            // One author a line; Cargo separates them with `:`.
            for (n, name) in author.split(':').map(str::trim).enumerate() {
                if n > 0 {
                    doc.control("br", std::iter::empty::<&str>());
                }
                doc.text(prose(name));
            }
        }
        doc.render()
    }
}

/// An argument of a request. An empty one still takes its place, and a
/// quote would end the quoting `roff` adds around spaces.
fn arg(text: &str) -> String {
    if text.is_empty() {
        "\"\"".to_owned()
    } else {
        printable(text)
            .replace(['\n', '\t'], " ")
            .replace('\\', "\\e")
            .replace('"', "\\(dq")
    }
}

/// A section title, with its marks painted and its text escaped as an argument.
fn heading_arg(title: &str) -> String {
    prose(&title.to_uppercase())
        .into_iter()
        .map(|inline| match inline {
            Inline::Roman(text) => arg(&text),
            Inline::Bold(text) => format!("\\fB{}\\fR", arg(&text)),
            Inline::Italic(text) => format!("\\fI{}\\fR", arg(&text)),
            Inline::LineBreak => " ".to_owned(),
        })
        .collect()
}

/// Text without the control characters a formatter refuses or a terminal
/// would act on: an escape or a bell in a default value. A tab is a space.
fn printable(text: &str) -> String {
    text.chars()
        .filter_map(|char| match char {
            '\n' => Some('\n'),
            '\t' => Some(' '),
            char if char.is_control() => None,
            char => Some(char),
        })
        .collect()
}

/// Text with its `` `code` `` spans in bold, backticks kept, its `**strong**`
/// ones in bold and its `*emphasized*` ones in italic, without their stars:
/// the font says what the stars did. A mark that opens no span is plain text.
fn prose(text: &str) -> Vec<Inline> {
    pieces(text)
        .into_iter()
        .map(|piece| match piece.mark {
            Some(Mark::Code) => bold(format!("`{}`", piece.text)),
            Some(Mark::Emphasis) => italic(piece.text),
            Some(Mark::Strong) => bold(piece.text),
            // Plain, and a mark this renderer does not know.
            _ => roman(piece.text),
        })
        .collect()
}

/// An example's line after `$ `, in a synopsis's fonts: the program, its
/// subcommands and flags in bold, a placeholder in italic, the rest roman.
fn example_line(line: &str, page: &Page<'_>) -> Vec<Inline> {
    let mut out = vec![roman("$ ")];
    out.extend(
        example_words(line, page)
            .into_iter()
            .map(|(word, text)| match word {
                Word::Program | Word::Command | Word::Flag => bold(text),
                Word::Placeholder => italic(text),
                // An operator, a comment, plain text, and a word this
                // renderer does not know.
                _ => roman(text),
            }),
    );
    out
}

fn roman(text: impl AsRef<str>) -> Inline {
    roff::roman(printable(text.as_ref()))
}

fn bold(text: impl AsRef<str>) -> Inline {
    roff::bold(printable(text.as_ref()))
}

fn italic(text: impl AsRef<str>) -> Inline {
    roff::italic(printable(text.as_ref()))
}

fn one_line(text: &str) -> String {
    text.replace('\n', " ")
}

fn term(doc: &mut Roff, tag: Vec<Inline>, body: &str) {
    doc.control("TP", std::iter::empty::<&str>());
    doc.text(tag);
    if !body.is_empty() {
        doc.text(prose(body));
    }
}

/// An environment variable the command documents, as one `.TP` entry.
fn env_tp(doc: &mut Roff, env: &EnvVar) {
    term(doc, vec![bold(&env.name)], &env.description());
    if let Some(choices) = env.listed_choices() {
        doc.control("sp", std::iter::empty::<&str>());
        doc.text([roman("Possible values:")]);
        // A bullet a value, indented past the tag's column, as clap's pages.
        doc.control("RS", ["14"]);
        for (name, help) in choices {
            doc.control("IP", ["\\(bu", "2"]);
            let mut line = vec![bold(name)];
            if !help.is_empty() {
                line.push(roman(": "));
                line.extend(prose(help));
            }
            doc.text(line);
        }
        doc.control("RE", std::iter::empty::<&str>());
    }
}

fn item_tp(doc: &mut Roff, item: &Item) {
    described_tp(doc, tag(item), item);
}

/// An item as one `.TP` entry under `tag`: its spellings, or for a field read
/// from a variable only, the variable.
fn described_tp(doc: &mut Roff, tag: Vec<Inline>, item: &Item) {
    term(doc, tag, &item.description());
    if let Some(choices) = item.listed_choices() {
        doc.control("sp", std::iter::empty::<&str>());
        let heading = if item.choices_open {
            "Suggested values:"
        } else {
            "Possible values:"
        };
        doc.text([roman(heading)]);
        // A bullet a value, indented past the tag's column, as clap's pages.
        doc.control("RS", ["14"]);
        for (name, help) in choices {
            doc.control("IP", ["\\(bu", "2"]);
            let mut line = vec![bold(name)];
            if !help.is_empty() {
                line.push(roman(": "));
                line.extend(prose(help));
            }
            doc.text(line);
        }
        doc.control("RE", std::iter::empty::<&str>());
    }
    if let Some(vocabulary) = &item.vocabulary {
        // Indented, so that the next flag is not read as one more keyword.
        doc.control("RS", std::iter::empty::<&str>());
        doc.text([roman("Vocabulary:")]);
        for child in vocabulary.items.iter().filter(|item| !item.hide) {
            item_tp(doc, child);
        }
        doc.control("RE", std::iter::empty::<&str>());
    }
}

fn tag(item: &Item) -> Vec<Inline> {
    let mut tag = vec![bold(item.names())];
    if !item.positional {
        let suffix = item.value_suffix();
        if !suffix.is_empty() {
            tag.push(italic(suffix));
        }
    }
    tag
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_leading_dot_is_not_a_request_and_hyphens_are_escaped() {
        let file = Item {
            long: Some("file".to_owned()),
            help: ".so evil".to_owned(),
            ..Item::default()
        };
        let command = Command {
            name: "tool".to_owned(),
            about: "A tool.".to_owned(),
            items: vec![file],
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(page.contains(".TH tool 1\n"), "{page}");
        assert!(
            page.contains("\\-\\-file") || page.contains("\\-file"),
            "{page}"
        );
        assert!(page.lines().all(|line| !line.starts_with(".so")), "{page}");
        assert!(page.contains("evil"), "{page}");
    }

    #[test]
    fn documented_environment_variables_get_a_section() {
        let command = Command {
            name: "tool".to_owned(),
            about: "A tool.".to_owned(),
            env_vars: vec![
                EnvVar {
                    name: "SHELL".to_owned(),
                    help: "Which shell to run.".to_owned(),
                    default_note: "bash".to_owned(),
                    ..EnvVar::default()
                },
                EnvVar {
                    name: "COLOR".to_owned(),
                    help: "When to paint.".to_owned(),
                    choices: vec!["always".to_owned(), "never".to_owned()],
                    choice_help: vec!["Force color".to_owned(), String::new()],
                    ..EnvVar::default()
                },
                EnvVar {
                    name: "OLD".to_owned(),
                    help: "Gone.".to_owned(),
                    deprecated: Some(Deprecated {
                        message: "use SHELL".to_owned(),
                        warn_at: None,
                        remove_at: None,
                    }),
                    hide: true,
                    ..EnvVar::default()
                },
            ],
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(page.contains(".SH ENVIRONMENT\n"), "{page}");
        assert!(page.contains("\\fBSHELL\\fR"), "{page}");
        assert!(
            page.contains("Which shell to run. [default: bash]"),
            "{page}"
        );
        assert!(page.contains("Possible values:"), "{page}");
        assert!(page.contains("\\fBalways\\fR: Force color"), "{page}");
        // Hidden: no entry.
        assert!(!page.contains("OLD"), "{page}");
    }

    #[test]
    fn a_field_read_from_a_variable_only_is_listed_under_it() {
        let command = Command {
            name: "tool".to_owned(),
            items: vec![
                Item {
                    long: Some("verbose".to_owned()),
                    help: "Talk more.".to_owned(),
                    ..Item::default()
                },
                Item {
                    env: Some("TOOL_HOME".to_owned()),
                    help: "Where state lives.".to_owned(),
                    no_flag: true,
                    ..Item::default()
                },
            ],
            env_vars: vec![EnvVar {
                name: "TOOL_PAGER".to_owned(),
                help: "What pages.".to_owned(),
                ..EnvVar::default()
            }],
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        let (options, environment) = page.split_once(".SH ENVIRONMENT\n").expect(&page);
        assert!(!options.contains("TOOL_HOME"), "{page}");
        let (field, documented) = (
            environment.find("TOOL_HOME"),
            environment.find("TOOL_PAGER"),
        );
        assert!(field.is_some() && field < documented, "{page}");
        assert!(environment.contains("Where state lives."), "{page}");
        assert!(!environment.contains("[env:"), "{page}");
    }

    #[test]
    fn external_commands_and_multicall_are_noted() {
        let command = Command {
            name: "tool".to_owned(),
            about: "A tool.".to_owned(),
            external_subcommands: true,
            multicall: true,
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(page.contains("is an external one"), "{page}");
        assert!(page.contains("it is that command."), "{page}");
    }

    #[test]
    fn a_multicall_program_s_commands_are_pages_of_their_own() {
        let list = Command {
            items: vec![Item {
                short: Some('l'),
                help: "Long.".to_owned(),
                ..Item::default()
            }],
            subcommands: vec![Sub {
                name: "dir".to_owned(),
                ..Sub::default()
            }],
            ..Command::default()
        };
        let command = Command {
            name: "busybox".to_owned(),
            multicall: true,
            subcommands: vec![Sub {
                name: "ls".to_owned(),
                aliases: vec!["list".to_owned()],
                hidden_aliases: vec!["l".to_owned()],
                command: list,
                ..Sub::default()
            }],
            ..Command::default()
        };
        let pages = Manual::default().render_pages(&command, "busybox").unwrap();
        let names: Vec<&str> = pages.iter().map(|(name, _)| name.as_str()).collect();
        assert_eq!(names, ["busybox.1", "ls.1", "ls-dir.1", "list.1"]);
        let ls = &pages[1].1;
        assert!(ls.contains(".TH ls 1\n.SH NAME\n\\fBls\\fR\n"), "{ls}");
        assert!(
            ls.contains("ls [OPTIONS] [COMMAND]\n.br\nbusybox ls [OPTIONS] [COMMAND]\n"),
            "{ls}"
        );
        assert!(pages[2].1.contains("ls dir\n.br\nbusybox ls dir\n"));
        assert_eq!(pages[3].1, ".so man1/ls.1\n");
        let section = Manual {
            section: "n".to_owned(),
            ..Manual::default()
        };
        let pages = section.render_pages(&command, "busybox").unwrap();
        assert_eq!(
            pages[3],
            ("list.n".to_owned(), ".so mann/ls.n\n".to_owned())
        );
    }

    #[test]
    fn an_alias_that_names_a_page_is_an_error() {
        let command = Command {
            multicall: true,
            subcommands: vec![
                Sub {
                    name: "ls".to_owned(),
                    ..Sub::default()
                },
                Sub {
                    name: "dir".to_owned(),
                    aliases: vec!["ls".to_owned()],
                    ..Sub::default()
                },
            ],
            ..Command::default()
        };
        let error = Manual::default().render_pages(&command, "busybox");
        assert_eq!(
            error.unwrap_err().to_string(),
            "two pages would be named ls"
        );
        // Markdown has no page for an alias.
        assert!(pages(&command, "busybox").is_ok());
    }

    #[test]
    fn an_empty_header_field_keeps_its_place_and_a_quote_is_escaped() {
        let flag = Item {
            long: Some("file".to_owned()),
            heading: Some("Say \"hi\"".to_owned()),
            ..Item::default()
        };
        let command = Command {
            items: vec![flag],
            ..Command::default()
        };
        let manual = Manual {
            source: "tool 1.0".to_owned(),
            manual: "User Commands".to_owned(),
            ..Manual::default()
        };
        let page = manual.render(&pages(&command, "tool").unwrap()[0]);
        assert!(
            page.contains(".TH tool 1 \"\" \"tool 1.0\" \"User Commands\"\n"),
            "{page}"
        );
        assert!(page.contains(".SH \"SAY \\(dqHI\\(dq\"\n"), "{page}");
    }

    #[test]
    fn the_header_ends_at_its_last_field_and_a_version_has_its_section() {
        let command = Command {
            name: "tool".to_owned(),
            package_version: Some("1.2.3".to_owned()),
            ..Command::default()
        };
        let manual = Manual {
            source: "tool 1.2.3".to_owned(),
            ..Manual::default()
        };
        let page = manual.render(&pages(&command, "tool").unwrap()[0]);
        // No manual name: `man` shows its default for it.
        assert!(page.contains(".TH tool 1 \"\" \"tool 1.2.3\"\n"), "{page}");
        assert!(page.ends_with(".SH VERSION\nv1.2.3\n"), "{page}");
    }

    #[test]
    fn authors_are_one_a_line() {
        let command = Command {
            name: "tool".to_owned(),
            author: Some("Ann <ann@example.com>:Bo".to_owned()),
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(
            page.ends_with(".SH AUTHORS\nAnn <ann@example.com>\n.br\nBo\n"),
            "{page}"
        );
    }

    #[test]
    fn a_date_is_the_utc_day_and_control_characters_are_dropped() {
        assert_eq!(Manual::date_of(0), "1970-01-01");
        assert_eq!(Manual::date_of(951_782_400), "2000-02-29");
        assert_eq!(Manual::date_of(951_868_799), "2000-02-29");
        assert_eq!(Manual::date_of(1_798_761_600), "2027-01-01");
        let flag = Item {
            long: Some("bell".to_owned()),
            help: "Ring\u{7} the\u{1b}[0m bell.\tLoudly.".to_owned(),
            ..Item::default()
        };
        let command = Command {
            items: vec![flag],
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(page.contains("Ring the[0m bell. Loudly.\n"), "{page}");
    }

    #[test]
    fn after_help_closes_the_tagged_paragraph() {
        let file = Item {
            long: Some("file".to_owned()),
            help: "A path.".to_owned(),
            ..Item::default()
        };
        let command = Command {
            name: "tool".to_owned(),
            about: "A tool.".to_owned(),
            after_help: "See also.".to_owned(),
            items: vec![file],
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(
            page.contains(".TP\n\\fB\\-\\-file\\fR\nA path.\n.PP\nSee also.\n"),
            "{page}"
        );
    }

    #[test]
    fn a_heading_title_with_marks_is_painted() {
        let flag = Item {
            long: Some("fast".to_owned()),
            help: "Go fast.".to_owned(),
            heading: Some("*Speed*".to_owned()),
            ..Item::default()
        };
        let command = Command {
            name: "tool".to_owned(),
            about: "A tool.".to_owned(),
            items: vec![flag],
            headings: vec![winnow_args_spec::Heading {
                title: "*Speed*".to_owned(),
                help: String::new(),
            }],
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(page.contains(".SH \\fISPEED\\fR\n"), "{page}");
    }

    #[test]
    fn before_help_opens_the_description_and_usage_lines_are_the_synopsis() {
        let command = Command {
            name: "tool".to_owned(),
            about: "A tool.".to_owned(),
            before_help: "A banner.".to_owned(),
            usage: "tool <SRC> <DST>\ntool --list".to_owned(),
            ..Command::default()
        };
        let page = Manual::default().render(&pages(&command, "tool").unwrap()[0]);
        assert!(
            page.contains(".SH SYNOPSIS\ntool <SRC> <DST>\n.br\ntool \\-\\-list\n"),
            "{page}"
        );
        assert!(
            page.contains(".SH DESCRIPTION\nA banner.\n.PP\nA tool.\n"),
            "{page}"
        );
    }

    /// A command that says all a page says beyond its lists.
    fn telling() -> Command {
        use winnow_args_spec::{
            Admonition, AdmonitionKind, Effect, Example, ExitCode, Heading, Output, Sub,
        };
        let wipe = Item {
            long: Some("wipe".to_owned()),
            help: "Start over.".to_owned(),
            heading: Some("Roots".to_owned()),
            admonitions: vec![
                Admonition {
                    kind: AdmonitionKind::Note,
                    text: "Kept for old scripts.".to_owned(),
                },
                Admonition {
                    kind: AdmonitionKind::Warning,
                    text: "Not for use.".to_owned(),
                },
                Admonition {
                    kind: AdmonitionKind::Note,
                    text: "Say --reset instead.".to_owned(),
                },
            ],
            effect: Some(Effect::Destructive),
            ..Item::default()
        };
        let sub = |name: &str, about: &str| Sub {
            name: name.to_owned(),
            aliases: Vec::new(),
            about: about.to_owned(),
            command: Command {
                name: name.to_owned(),
                about: about.to_owned(),
                ..Command::default()
            },
            ..Sub::default()
        };
        Command {
            name: "em".to_owned(),
            about: "A package manager.".to_owned(),
            items: vec![wipe],
            subcommands: vec![sub("emerge", "Merge."), sub("query", "Ask.")],
            default_subcommand: Some("emerge".to_owned()),
            effect: Some(Effect::Write),
            examples: vec![
                Example {
                    code: "em --wipe <ROOT> @world".to_owned(),
                    header: "Update".to_owned(),
                    help: "Rebuilds what changed.".to_owned(),
                },
                Example {
                    code: "em query".to_owned(),
                    ..Example::default()
                },
            ],
            headings: vec![Heading {
                title: "Roots".to_owned(),
                help: "Which tree is read.".to_owned(),
            }],
            outputs: vec![
                Output {
                    name: "pretty".to_owned(),
                    default: true,
                    help: "For people.".to_owned(),
                    ..Output::default()
                },
                Output {
                    name: "json".to_owned(),
                    framing: "json".to_owned(),
                    ..Output::default()
                },
            ],
            exit_codes: vec![ExitCode {
                code: 64,
                help: "No such root.".to_owned(),
            }],
            ..Command::default()
        }
    }

    #[test]
    fn marked_spans_are_bold_and_italic() {
        let mut command = telling();
        command.about = "Use `--force` to *really* do it, **now**; 2*3*4 and * stays.".to_owned();
        let pages = Manual::default().render_pages(&command, "em").unwrap();
        let root = &pages[0].1;
        assert!(
            root.contains(
                "Use \\fB`\\-\\-force`\\fR to \\fIreally\\fR do it, \\fBnow\\fR; 2*3*4 and * stays."
            ),
            "{root}"
        );
        // As help reads them: the first closer only, a quoted span skipped.
        let man = |text: &str| {
            let mut command = telling();
            command.about = text.to_owned();
            Manual::default().render_pages(&command, "em").unwrap()[0]
                .1
                .clone()
        };
        assert!(man("*.rs is *never* read").contains("*.rs is \\fInever\\fR read"));
        assert!(man("*a `b*` c*").contains("\\fIa `b*` c\\fR"));
        let plain = prose("no marks");
        assert_eq!(plain.len(), 1);
    }

    #[test]
    fn a_page_says_what_is_beyond_its_lists() {
        let pages = Manual::default().render_pages(&telling(), "em").unwrap();
        let root = &pages[0].1;
        for expected in [
            ".SH DESCRIPTION\nA package manager.\n.PP\nEffect: modifies state.\n",
            "\\fBemerge\\fR\nMerge. (default)\n",
            ".SH ROOTS\nWhich tree is read.\n.TP\n",
            "Note: Kept for old scripts. Warning: Not for use. Note: Say \\-\\-reset instead.",
            ".SH \"OUTPUT FORMATS\"\n.TP\n\\fBpretty\\fR\nFor people. The default.\n.TP\n\\fBjson\\fR\nFraming: json.\n",
            ".SH \"EXIT STATUS\"\n.TP\n\\fB64\\fR\nNo such root.\n",
            ".SH EXAMPLES\n.PP\nUpdate:\n.br\nRebuilds what changed.\n.br\n$ \\fBem\\fR \\fB\\-\\-wipe\\fR \\fI<ROOT>\\fR @world\n.PP\n$ \\fBem\\fR \\fBquery\\fR\n",
        ] {
            assert!(root.contains(expected), "{expected:?} in\n{root}");
        }
    }
}

#[cfg(test)]
mod choice_tests {
    use super::*;

    fn page(item: Item) -> String {
        let command = Command {
            name: "tool".to_owned(),
            items: vec![item],
            ..Command::default()
        };
        Manual::default().render(&pages(&command, "tool").unwrap()[0])
    }

    #[test]
    fn each_choice_that_says_something_is_on_a_line() {
        let page = page(Item {
            long: Some("sort".to_owned()),
            value_name: Some("KEY".to_owned()),
            help: "What to sort by.".to_owned(),
            choices: vec!["name".to_owned(), "size".to_owned()],
            choice_help: vec!["The file's name".to_owned(), String::new()],
            ..Item::default()
        });
        let list = ".sp\nPossible values:\n.RS 14\n.IP \\(bu 2\n\\fBname\\fR: The file\\*(Aqs name\n.IP \\(bu 2\n\\fBsize\\fR\n.RE\n";
        assert!(page.contains(list), "{page}");
    }

    #[test]
    fn open_choices_are_called_suggested() {
        let page = page(Item {
            long: Some("sort".to_owned()),
            choices: vec!["name".to_owned()],
            choice_help: vec!["The name".to_owned()],
            choices_open: true,
            ..Item::default()
        });
        assert!(page.contains("Suggested values:"), "{page}");
        assert!(!page.contains("Possible values:"), "{page}");
    }
}
