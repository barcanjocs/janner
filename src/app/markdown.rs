//! Markdown as terminal lines, drawn as the desktop app's text view draws
//! it (GPUI Kit's `TextView`): the same parser and GitHub flavor, headings
//! bold rather than big, list markers stepped back in color (`•` `◦` `▪`,
//! `1.` then `A.` then `a.` as lists nest), a task's box in place of its
//! bullet with a done one muted, quotes behind a bar, code on a shaded
//! block, links underlined in the accent. A task's box says where it is
//! (`Tick`), to tick with a click.

use std::ops::Range;

use markdown::mdast::Node;
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::text::{truncate, wrap_text};
use crate::theme;

/// The desktop's bullets, a level each as lists nest.
const BULLETS: [&str; 5] = ["•", "◦", "▪", "‣", "⁃"];
/// Code's shading, inline and in blocks.
const CODE: Style = Style::new().bg(Color::DarkGray);
/// A link: the accent, underlined.
const LINK: Style = Style::new()
    .fg(theme::ACCENT)
    .add_modifier(Modifier::UNDERLINED);
/// Rules, and the bar beside a quote.
const RULE: Style = Style::new().fg(Color::DarkGray);

/// `text` as lines `width` wide.
pub(super) fn lines(text: &str, width: usize) -> Vec<Line<'static>> {
    rows(text, width)
        .into_iter()
        .map(|(line, _)| line)
        .collect()
}

/// A task's box on a row: where it's drawn, and its `[ ]` in the source,
/// to tick with a click as the desktop does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Tick {
    /// The columns the box takes, from the row's start.
    pub(super) columns: Range<u16>,
    /// Its `[ ]` or `[x]`, in bytes of the text.
    pub(super) marker: Range<usize>,
}

impl Tick {
    /// The box shifted right by a prefix `by` columns wide.
    pub(super) fn shifted(self, by: usize) -> Self {
        let by = by as u16;
        Self {
            columns: self.columns.start + by..self.columns.end + by,
            ..self
        }
    }
}

/// `text` with the box flipped at `marker`; `None` if `marker` isn't a box
/// there (the text changed since it was drawn).
pub(super) fn ticked(text: &str, marker: &Range<usize>) -> Option<String> {
    let flipped = match text.get(marker.clone())? {
        "[ ]" => "[x]",
        "[x]" | "[X]" => "[ ]",
        _ => return None,
    };
    Some(format!(
        "{}{flipped}{}",
        &text[..marker.start],
        &text[marker.end..]
    ))
}

/// A line, and the box on it if a task starts there.
pub(super) type Row = (Line<'static>, Option<Tick>);

/// `text` as lines `width` wide, each with its task's box.
pub(super) fn rows(text: &str, width: usize) -> Vec<Row> {
    let width = width.max(1);
    // The parser panics on a few inputs; the desktop shows those as typed.
    let parsed =
        std::panic::catch_unwind(|| markdown::to_mdast(text, &markdown::ParseOptions::gfm()));
    match parsed {
        Ok(Ok(root)) => {
            let mut out = Vec::new();
            blocks(text, children(&root), width, Style::new(), 0, &mut out);
            out
        }
        _ => text
            .lines()
            .flat_map(|line| wrap_text(line, width))
            .map(|row| (Line::from(row.trim_end().to_string()), None))
            .collect(),
    }
}

fn children(node: &Node) -> &[Node] {
    node.children().map(Vec::as_slice).unwrap_or(&[])
}

fn plain(lines: impl IntoIterator<Item = Line<'static>>) -> impl Iterator<Item = Row> {
    lines.into_iter().map(|line| (line, None))
}

/// `prefix` before `row`, its box moved along.
fn prefixed(prefix: Span<'static>, (line, tick): Row) -> Row {
    let width = prefix.content.chars().count();
    let mut spans = vec![prefix];
    spans.extend(line.spans);
    (Line::from(spans), tick.map(|t| t.shifted(width)))
}

/// Where a task item's `[ ]` is in `src`: the first `[` on its first line.
fn marker(src: &str, item: &markdown::mdast::ListItem) -> Option<Range<usize>> {
    let start = item.position.as_ref()?.start.offset;
    let line = src.get(start..)?.lines().next()?;
    let at = start + line.find('[')?;
    let marker = at..at + 3;
    matches!(src.get(marker.clone())?, "[ ]" | "[x]" | "[X]").then_some(marker)
}

/// Blocks one under another, a blank line between (none after a
/// heading, which sits close over its section).
fn blocks(src: &str, nodes: &[Node], width: usize, base: Style, depth: usize, out: &mut Vec<Row>) {
    let mut after_heading = true;
    for node in nodes {
        let mut rows = Vec::new();
        block(src, node, width, base, depth, &mut rows);
        if rows.is_empty() {
            continue;
        }
        if !after_heading {
            out.push((Line::default(), None));
        }
        after_heading = matches!(node, Node::Heading(_));
        out.extend(rows);
    }
}

fn block(src: &str, node: &Node, width: usize, base: Style, depth: usize, out: &mut Vec<Row>) {
    match node {
        Node::Paragraph(p) => out.extend(plain(paragraph(&p.children, width, base))),
        Node::Heading(h) => {
            let mut style = base.add_modifier(Modifier::BOLD);
            if h.depth >= 6 {
                style = style.fg(theme::MUTED);
            }
            out.extend(plain(paragraph(&h.children, width, style)));
        }
        Node::ThematicBreak(_) => {
            out.push((Line::from(Span::styled("─".repeat(width), RULE)), None))
        }
        Node::Blockquote(q) => {
            let mut inner = Vec::new();
            blocks(
                src,
                &q.children,
                width.saturating_sub(2),
                base.fg(theme::MUTED),
                depth,
                &mut inner,
            );
            out.extend(
                inner
                    .into_iter()
                    .map(|row| prefixed(Span::styled("│ ", RULE), row)),
            );
        }
        Node::List(list) => {
            let items = list
                .children
                .iter()
                .filter(|n| matches!(n, Node::ListItem(_)));
            let count = items.clone().count();
            let start = list.start;
            let marker_text = |ix: usize| match list.ordered {
                true => ordinal(ix, start, depth),
                false => BULLETS[depth.min(BULLETS.len() - 1)].to_string(),
            };
            // Markers right-aligned in a column as wide as the widest.
            let column = (0..count)
                .map(|ix| marker_text(ix).chars().count())
                .max()
                .unwrap_or(1)
                + 1;
            for (ix, item) in items.enumerate() {
                let Node::ListItem(item) = item else { continue };
                let (lead, body_style) = match item.checked {
                    Some(true) => (
                        Span::styled("[x] ", Style::new().fg(theme::ACCENT)),
                        base.fg(theme::MUTED),
                    ),
                    Some(false) => (Span::styled("[ ] ", theme::DETAIL), base),
                    None => (
                        Span::styled(
                            format!("{:>w$} ", marker_text(ix), w = column - 1),
                            theme::DETAIL,
                        ),
                        base,
                    ),
                };
                let tick = item
                    .checked
                    .and_then(|_| marker(src, item))
                    .map(|marker| Tick {
                        columns: 0..3,
                        marker,
                    });
                let lead_width = lead.content.chars().count();
                let indent = " ".repeat(lead_width);
                let mut body = Vec::new();
                // Items sit close; a loose list's paragraphs keep their gaps.
                for (child_ix, child) in item.children.iter().enumerate() {
                    if child_ix > 0 && item.spread && !matches!(child, Node::List(_)) {
                        body.push((Line::default(), None));
                    }
                    block(
                        src,
                        child,
                        width.saturating_sub(lead_width),
                        body_style,
                        depth + 1,
                        &mut body,
                    );
                }
                if body.is_empty() {
                    body.push((Line::default(), None));
                }
                if ix > 0 && list.spread {
                    out.push((Line::default(), None));
                }
                for (row, line) in body.into_iter().enumerate() {
                    match row {
                        0 => {
                            let (line, _) = prefixed(lead.clone(), line);
                            out.push((line, tick.clone()));
                        }
                        _ => out.push(prefixed(Span::raw(indent.clone()), line)),
                    }
                }
            }
        }
        Node::Code(code) => {
            // A shaded block, a column in from either side, its language
            // quietly in the top-right corner.
            let room = width.saturating_sub(2).max(1);
            let pad = |row: String| {
                let fill = room.saturating_sub(row.chars().count());
                let line = Line::from(Span::styled(format!(" {row}{} ", " ".repeat(fill)), CODE));
                (line, None)
            };
            if let Some(lang) = code.lang.as_deref().filter(|l| !l.is_empty()) {
                let lang = truncate(lang, room);
                let fill = room.saturating_sub(lang.chars().count());
                let line = Line::from(vec![
                    Span::styled(format!(" {}", " ".repeat(fill)), CODE),
                    Span::styled(format!("{lang} "), CODE.fg(theme::MUTED)),
                ]);
                out.push((line, None));
            }
            for line in code.value.lines() {
                let chars = line.chars().collect::<Vec<_>>();
                if chars.is_empty() {
                    out.push(pad(String::new()));
                }
                for chunk in chars.chunks(room) {
                    out.push(pad(chunk.iter().collect()));
                }
            }
        }
        Node::Math(math) => out.extend(plain(
            math.value
                .lines()
                .map(|l| Line::from(Span::styled(l.to_string(), CODE))),
        )),
        Node::Html(html) => out.extend(plain(
            html.value
                .lines()
                .flat_map(|line| wrap_text(line, width))
                .map(|row| Line::from(Span::styled(row.trim_end().to_string(), base))),
        )),
        Node::Table(_) => {
            let mut lines = Vec::new();
            table(node, width, base, &mut lines);
            out.extend(plain(lines));
        }
        // Link definitions and front matter draw nothing.
        Node::Definition(_) | Node::Toml(_) | Node::Yaml(_) => {}
        other => blocks(src, children(other), width, base, depth, out),
    }
}

/// An ordered item's number: `1.` at the top, `A.` then `a.` nested (a
/// list counting from 0 keeps its numbers).
fn ordinal(ix: usize, start: Option<u32>, depth: usize) -> String {
    let n = start.unwrap_or(1) as usize + ix;
    if depth == 0 || start == Some(0) {
        return format!("{n}.");
    }
    let first = if depth == 1 { b'A' } else { b'a' };
    let mut rest = n;
    let mut letters = Vec::new();
    while rest > 0 {
        rest -= 1;
        letters.push((first + (rest % 26) as u8) as char);
        rest /= 26;
    }
    letters.iter().rev().collect::<String>() + "."
}

/// Inline text, styled and wrapped to `width`; a hard break starts a row.
fn paragraph(nodes: &[Node], width: usize, base: Style) -> Vec<Line<'static>> {
    let mut runs = vec![Vec::new()];
    for node in nodes {
        inline(node, base, &mut runs);
    }
    runs.into_iter().flat_map(|run| wrap(&run, width)).collect()
}

/// `node`'s characters, each with its style, onto the last run.
fn inline(node: &Node, style: Style, runs: &mut Vec<Vec<(char, Style)>>) {
    let push = |runs: &mut Vec<Vec<(char, Style)>>, text: &str, style: Style| {
        // Soft breaks join their lines, as in the desktop.
        let run = runs.last_mut().expect("a run");
        run.extend(
            text.chars()
                .map(|c| (if c == '\n' { ' ' } else { c }, style)),
        );
    };
    match node {
        Node::Text(t) => push(runs, &t.value, style),
        Node::Strong(_) => each(node, style.add_modifier(Modifier::BOLD), runs),
        Node::Emphasis(_) => each(node, style.add_modifier(Modifier::ITALIC), runs),
        Node::Delete(_) => each(node, style.add_modifier(Modifier::CROSSED_OUT), runs),
        Node::InlineCode(c) => push(runs, &c.value, style.patch(CODE)),
        Node::InlineMath(m) => push(runs, &m.value, style.patch(CODE)),
        Node::Link(_) | Node::LinkReference(_) => each(node, style.patch(LINK), runs),
        Node::Image(i) => push(runs, &i.alt, style.fg(theme::MUTED)),
        Node::ImageReference(i) => push(runs, &i.alt, style.fg(theme::MUTED)),
        Node::Html(h) => push(runs, &h.value, style),
        Node::FootnoteReference(f) => push(runs, &format!("[{}]", f.identifier), style.patch(LINK)),
        Node::Break(_) => runs.push(Vec::new()),
        other => each(other, style, runs),
    }
}

fn each(node: &Node, style: Style, runs: &mut Vec<Vec<(char, Style)>>) {
    for child in children(node) {
        inline(child, style, runs);
    }
}

/// A run wrapped as plain text is, then each row cut back into spans.
fn wrap(run: &[(char, Style)], width: usize) -> Vec<Line<'static>> {
    let text = run.iter().map(|(c, _)| *c).collect::<String>();
    let mut rows = wrap_text(&text, width);
    // wrap_text leaves an empty row after a full one, for a cursor.
    if rows.len() > 1 && rows.last().is_some_and(String::is_empty) {
        rows.pop();
    }
    let mut at = 0;
    rows.into_iter()
        .map(|row| {
            let len = row.chars().count();
            let keep = row.trim_end().chars().count();
            let cells = &run[at..at + keep];
            at += len;
            spans(cells)
        })
        .collect()
}

/// Neighboring characters of one style as one span.
fn spans(cells: &[(char, Style)]) -> Line<'static> {
    let mut spans: Vec<Span<'static>> = Vec::new();
    for &(c, style) in cells {
        match spans.last_mut() {
            Some(last) if last.style == style => last.content.to_mut().push(c),
            _ => spans.push(Span::styled(c.to_string(), style)),
        }
    }
    Line::from(spans)
}

/// A table: its columns as wide as their widest cell (the widest cut
/// down when they don't all fit), the header bold over a rule.
fn table(node: &Node, width: usize, base: Style, out: &mut Vec<Line<'static>>) {
    let rows = children(node)
        .iter()
        .map(|row| {
            children(row)
                .iter()
                .map(|cell| {
                    let mut runs = vec![Vec::new()];
                    each(cell, base, &mut runs);
                    runs.concat()
                })
                .collect::<Vec<_>>()
        })
        .collect::<Vec<_>>();
    let columns = rows.iter().map(Vec::len).max().unwrap_or(0);
    if columns == 0 {
        return;
    }
    let mut widths = (0..columns)
        .map(|c| {
            rows.iter()
                .filter_map(|r| r.get(c))
                .map(Vec::len)
                .max()
                .unwrap_or(0)
        })
        .collect::<Vec<_>>();
    let room = width.saturating_sub(2 * (columns - 1));
    while widths.iter().sum::<usize>() > room {
        let Some(widest) = widths.iter_mut().max().filter(|w| **w > 1) else {
            break;
        };
        *widest -= 1;
    }
    let row_line = |row: &[Vec<(char, Style)>], header: bool| {
        let mut cells = Vec::new();
        for (c, &w) in widths.iter().enumerate() {
            if c > 0 {
                cells.extend([(' ', base), (' ', base)]);
            }
            let cell = row.get(c).map(Vec::as_slice).unwrap_or(&[]);
            let mut cut = cell.iter().take(w).copied().collect::<Vec<_>>();
            if cell.len() > w && w > 0 {
                let style = cut.last().map(|(_, s)| *s).unwrap_or(base);
                *cut.last_mut().expect("a cell") = ('…', style);
            }
            if header {
                cut.iter_mut()
                    .for_each(|(_, s)| *s = s.add_modifier(Modifier::BOLD));
            }
            let fill = w - cut.len();
            cells.extend(cut);
            cells.extend(std::iter::repeat_n((' ', base), fill));
        }
        let keep = cells
            .iter()
            .rposition(|(c, _)| *c != ' ')
            .map_or(0, |i| i + 1);
        spans(&cells[..keep])
    };
    for (r, row) in rows.iter().enumerate() {
        out.push(row_line(row, r == 0));
        if r == 0 {
            let total = widths.iter().sum::<usize>() + 2 * (columns - 1);
            out.push(Line::from(Span::styled("─".repeat(total), RULE)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn plain(text: &str, width: usize) -> Vec<String> {
        lines(text, width)
            .into_iter()
            .map(|line| line.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    #[test]
    fn soft_breaks_join_and_paragraphs_part() {
        assert_eq!(plain("one\ntwo\n\nthree", 40), ["one two", "", "three"]);
    }

    #[test]
    fn a_heading_sits_close_over_its_section() {
        assert_eq!(
            plain("intro\n\n## Plan\n\nstep", 40),
            ["intro", "", "Plan", "step"]
        );
    }

    #[test]
    fn lists_nest_with_the_desktops_markers() {
        let text = "- a\n  - b\n    - c\n\n1. one\n   1. sub";
        assert_eq!(
            plain(text, 40),
            ["• a", "  ◦ b", "    ▪ c", "", "1. one", "   A. sub"]
        );
    }

    #[test]
    fn a_task_shows_its_box_not_a_bullet() {
        assert_eq!(
            plain("- [ ] open\n- [x] done", 40),
            ["[ ] open", "[x] done"]
        );
        let done = &lines("- [x] done", 40)[0].spans[1];
        assert_eq!(done.style.fg, Some(theme::MUTED));
    }

    #[test]
    fn wrapped_rows_keep_their_styles_and_hang_under_the_marker() {
        let rows = lines("- some **bold words** here", 12);
        let text = rows
            .iter()
            .map(|l| {
                l.spans
                    .iter()
                    .map(|s| s.content.as_ref())
                    .collect::<String>()
            })
            .collect::<Vec<_>>();
        assert_eq!(text, ["• some bold", "  words here"]);
        let bold = rows[1].spans.iter().find(|s| s.content == "words").unwrap();
        assert!(bold.style.add_modifier.contains(Modifier::BOLD));
    }

    #[test]
    fn quotes_code_and_rules() {
        assert_eq!(plain("> said", 20), ["│ said"]);
        assert_eq!(plain("---", 3), ["───"]);
        assert_eq!(plain("```rs\nfn x\n```", 10), ["       rs ", " fn x     "]);
    }

    #[test]
    fn a_box_knows_where_it_is_and_ticks() {
        let text = "> - [ ] open\n>   - [X] done";
        let rows = rows(text, 40);
        let ticks = rows.iter().map(|(_, t)| t.clone()).collect::<Vec<_>>();
        assert_eq!(
            ticks,
            [
                Some(Tick {
                    columns: 2..5,
                    marker: 4..7
                }),
                Some(Tick {
                    columns: 6..9,
                    marker: 19..22
                }),
            ]
        );
        assert_eq!(
            ticked(text, &(4..7)).unwrap(),
            "> - [x] open\n>   - [X] done"
        );
        assert_eq!(
            ticked(text, &(19..22)).unwrap(),
            "> - [ ] open\n>   - [ ] done"
        );
        assert_eq!(ticked(text, &(0..3)), None);
    }

    #[test]
    fn tables_line_up() {
        let text = "| a | bb |\n|---|---|\n| ccc | d |";
        assert_eq!(plain(text, 40), ["a    bb", "───────", "ccc  d"]);
    }
}
