//! What the modals share: their geometry, the wrapped text input and the
//! picker list. Copied from Jiary.

use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, HighlightSpacing, List, ListItem, Paragraph};

use crate::theme;

use super::text::wrap_text;

/// The palette's width; centered in the content area and shrunk to fit on
/// tiny terminals (see `centered_rect`).
const MODAL_WIDTH: u16 = 44;
/// The palette's height: count row, input, and the list.
pub(super) const PALETTE_HEIGHT: u16 = 14;

/// A picker `List` with the accent highlight symbol and style. The symbol
/// column is always reserved, so items don't shift right when one gets
/// selected.
pub(super) fn picker_list<'a>(items: Vec<ListItem<'a>>) -> List<'a> {
    List::new(items)
        .highlight_symbol(theme::picker_symbol())
        .highlight_style(theme::PICKER_HIGHLIGHT)
        .highlight_spacing(HighlightSpacing::Always)
}

/// A fixed-size rect centered in `area`, shrunk to fit when the area is
/// too small so tiny terminals don't break the layout.
fn centered_rect(width: u16, height: u16, area: Rect) -> Rect {
    let x = area.x.saturating_add(area.width.saturating_sub(width) / 2);
    let y = area
        .y
        .saturating_add(area.height.saturating_sub(height) / 2);
    Rect::new(x, y, width.min(area.width), height.min(area.height))
}

/// A centered modal of the given size: (modal rect, content area inside
/// the border with a one-column padding).
pub(super) fn modal_layout(content: Rect, width: u16, height: u16) -> (Rect, Rect) {
    let modal = centered_rect(width, height, content);
    let inner = Block::bordered().inner(modal);
    let padded = Rect::new(
        inner.x.saturating_add(1),
        inner.y,
        inner.width.saturating_sub(2),
        inner.height,
    );
    (modal, padded)
}

/// Layout of the palette: (modal rect, count row, input rows, list). The
/// modal grows by one row per input row beyond the first, so the list
/// keeps its room. Shared by the renderer and `cursor_position` so the
/// two can never disagree.
pub(super) fn palette_layout(content: Rect, input_rows: u16) -> (Rect, Rect, Rect, Rect) {
    picker_layout(content, MODAL_WIDTH, PALETTE_HEIGHT, input_rows)
}

/// Search's box: wider and taller than the palette's, for titles and
/// notes' snippets.
pub(super) const SEARCH_WIDTH: u16 = 76;
pub(super) const SEARCH_HEIGHT: u16 = 22;

/// `palette_layout` for a box `width` by `height` (plus extra input rows).
pub(super) fn picker_layout(
    content: Rect,
    width: u16,
    height: u16,
    input_rows: u16,
) -> (Rect, Rect, Rect, Rect) {
    let height = height + input_rows.saturating_sub(1);
    let (modal, inner) = modal_layout(content, width, height);
    let [count_area, input_area, list_area] = Layout::vertical([
        Constraint::Length(1),
        Constraint::Length(input_rows),
        Constraint::Min(0),
    ])
    .areas(inner);
    (modal, count_area, input_area, list_area)
}

/// Text width inside a modal on `content` (border plus padding on each
/// side), accounting for `centered_rect` shrinking narrow terminals.
pub(super) fn modal_inner_width(content: Rect) -> u16 {
    modal_inner_width_at(content, MODAL_WIDTH)
}

/// `modal_inner_width` for a box `width` wide.
pub(super) fn modal_inner_width_at(content: Rect, width: u16) -> u16 {
    width.min(content.width).saturating_sub(4)
}

/// What starts an input's first row.
const PROMPT: &str = "› ";

/// The columns an input's text gets in a box `width` wide, after the
/// prompt's indent; what `text_rows` wraps to.
pub(super) fn text_width(width: u16) -> usize {
    (width as usize).saturating_sub(PROMPT.chars().count())
}

/// One row of an input's text as it's shown.
pub(super) struct TextRow {
    /// Where it starts in the text, in chars.
    pub(super) start: usize,
    pub(super) text: String,
    /// It ends a line (at a line break or the text's end), rather than
    /// wrapping on into the next row.
    pub(super) line_end: bool,
}

impl TextRow {
    fn len(&self) -> usize {
        self.text.chars().count()
    }

    /// The last place the cursor can be on this row: a wrapped row's end
    /// is the next row's start, shown there.
    pub(super) fn last_col(&self) -> usize {
        match self.line_end {
            true => self.len(),
            false => self.len().saturating_sub(1),
        }
    }
}

/// `value` wrapped to `width`, each line (between line breaks) on rows of
/// its own. The rows and the line breaks between them make up the text.
pub(super) fn text_rows(value: &str, width: usize) -> Vec<TextRow> {
    let mut rows = Vec::new();
    let mut start = 0;
    for line in value.split('\n') {
        let wrapped = wrap_text(line, width);
        let last = wrapped.len() - 1;
        for (i, text) in wrapped.into_iter().enumerate() {
            let len = text.chars().count();
            rows.push(TextRow {
                start,
                text,
                line_end: i == last,
            });
            start += len;
        }
        // The line break.
        start += 1;
    }
    rows
}

/// The row and column `cursor` (in chars) is at: on a wrapped row's end,
/// the start of the next.
pub(super) fn cursor_place(rows: &[TextRow], cursor: usize) -> (usize, usize) {
    for (i, row) in rows.iter().enumerate() {
        let end = row.start + row.len();
        if cursor < end || (cursor == end && row.line_end) {
            return (i, cursor.saturating_sub(row.start));
        }
    }
    let last = rows.len() - 1;
    (last, rows[last].len())
}

/// A text input wrapped to fit its modal: an accent `›` prompt on the
/// first row, the value word-wrapped after it with later rows indented to
/// line up, a dimmed placeholder while empty, and the cursor where it is
/// in the text (after the last character unless said otherwise).
pub(super) struct WrappedInput {
    lines: Vec<Line<'static>>,
    /// Cursor (column, row), relative to the input area.
    cursor: (u16, u16),
}

impl WrappedInput {
    /// Wraps `value` after the prompt within `width` columns. When that
    /// takes more than `max_rows` rows, only the last ones are kept: the
    /// cursor is always on the last row, so it stays visible.
    pub(super) fn new(value: &str, placeholder: &str, width: u16, max_rows: u16) -> Self {
        Self::with_cursor(value, placeholder, width, max_rows, value.chars().count())
    }

    /// As `new`, the cursor `cursor` chars into `value`. The rows kept
    /// when it's too tall are those up to the cursor's.
    pub(super) fn with_cursor(
        value: &str,
        placeholder: &str,
        width: u16,
        max_rows: u16,
        cursor: usize,
    ) -> Self {
        let indent = PROMPT.chars().count();
        let rows = text_rows(value, text_width(width));
        let (cursor_row, col) = cursor_place(&rows, cursor);
        let cursor_col = indent + col;

        let mut lines = rows
            .into_iter()
            .map(|row| row.text)
            .enumerate()
            .map(|(i, row)| match i {
                0 if value.is_empty() => Line::from(vec![
                    Span::styled(PROMPT, theme::PROMPT),
                    Span::styled(placeholder.to_string(), theme::PLACEHOLDER),
                ]),
                0 => Line::from(vec![Span::styled(PROMPT, theme::PROMPT), Span::raw(row)]),
                _ => Line::from(format!("{}{row}", " ".repeat(indent))),
            })
            .collect::<Vec<_>>();
        let hidden = lines
            .len()
            .saturating_sub(max_rows as usize)
            .min(cursor_row);
        lines.drain(..hidden);
        lines.truncate(max_rows as usize);

        Self {
            lines,
            cursor: (cursor_col as u16, (cursor_row - hidden) as u16),
        }
    }

    pub(super) fn height(&self) -> u16 {
        self.lines.len() as u16
    }

    pub(super) fn paragraph(&self) -> Paragraph<'static> {
        Paragraph::new(self.lines.clone())
    }

    /// Absolute cursor position when drawn at `area`, kept inside it on
    /// terminals too narrow for the modal.
    pub(super) fn cursor_in(&self, area: Rect) -> (u16, u16) {
        let (col, row) = self.cursor;
        (area.x + col.min(area.width.saturating_sub(1)), area.y + row)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cursor_is_where_it_is_in_the_wrapped_text() {
        // "› " then 8 columns of text a row.
        let input = WrappedInput::with_cursor("alpha beta gamma", "", 10, 6, 0);
        assert_eq!(input.cursor, (2, 0));
        let input = WrappedInput::with_cursor("alpha beta gamma", "", 10, 6, 8);
        assert_eq!(input.cursor, (4, 1));
        // On a row's end, the start of the next.
        let input = WrappedInput::with_cursor("alpha beta gamma", "", 10, 6, 6);
        assert_eq!(input.cursor, (2, 1));
        assert_eq!(
            WrappedInput::new("alpha beta gamma", "", 10, 6).cursor,
            (7, 2)
        );
        // Line breaks start rows of their own; the cursor just before
        // one is at its row's end, just after it at the next row's start.
        let input = WrappedInput::with_cursor("ab\ncd", "", 10, 6, 2);
        assert_eq!(input.cursor, (4, 0));
        let input = WrappedInput::with_cursor("ab\ncd", "", 10, 6, 3);
        assert_eq!(input.cursor, (2, 1));
        assert_eq!(WrappedInput::new("ab\n\ncd", "", 10, 6).cursor, (4, 2));
        assert_eq!(WrappedInput::new("ab\n", "", 10, 6).cursor, (2, 1));
        // Too tall, the rows up to the cursor's are kept.
        let input = WrappedInput::with_cursor("alpha beta gamma", "", 10, 1, 0);
        assert_eq!((input.height(), input.cursor), (1, (2, 0)));
    }

    #[test]
    fn rows_cover_the_text_line_by_line() {
        let rows = text_rows("alpha beta\n\ngamma", 6);
        let shown = rows
            .iter()
            .map(|r| (r.start, r.text.as_str(), r.line_end))
            .collect::<Vec<_>>();
        assert_eq!(
            shown,
            [
                (0, "alpha ", false),
                (6, "beta", true),
                (11, "", true),
                (12, "gamma", true)
            ]
        );
        // A wrapped row's last place is before its end, which is the
        // next row's start; a line's is after its last char.
        assert_eq!((rows[0].last_col(), rows[1].last_col()), (5, 4));
        assert_eq!(cursor_place(&rows, 6), (1, 0));
        assert_eq!(cursor_place(&rows, 10), (1, 4));
        assert_eq!(cursor_place(&rows, 11), (2, 0));
        assert_eq!(cursor_place(&rows, 17), (3, 5));
    }
}
