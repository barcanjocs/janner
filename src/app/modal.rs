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
    let height = PALETTE_HEIGHT + input_rows.saturating_sub(1);
    let (modal, inner) = modal_layout(content, MODAL_WIDTH, height);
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
    MODAL_WIDTH.min(content.width).saturating_sub(4)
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
        const PROMPT: &str = "› ";
        let indent = PROMPT.chars().count();
        let rows = wrap_text(value, (width as usize).saturating_sub(indent));
        let last = rows.len() - 1;
        // The rows concatenate back to the text: the cursor is on the
        // row it falls in, at the start of the next when on a boundary.
        let (mut cursor_row, mut cursor_col, mut start) = (last, 0, 0);
        for (i, row) in rows.iter().enumerate() {
            let len = row.chars().count();
            if cursor < start + len || i == last {
                (cursor_row, cursor_col) = (i, indent + cursor.saturating_sub(start).min(len));
                break;
            }
            start += len;
        }

        let mut lines = rows
            .into_iter()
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
        // Too tall, the rows up to the cursor's are kept.
        let input = WrappedInput::with_cursor("alpha beta gamma", "", 10, 1, 0);
        assert_eq!((input.height(), input.cursor), (1, (2, 0)));
    }
}
