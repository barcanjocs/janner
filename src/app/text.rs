//! Plain text helpers: wrapping, plurals and cutting short. Days are
//! janner_core's `days`.

/// Splits `text` into rows of at most `width` chars, breaking after the last
/// space that fits, or mid-word when a word is longer than a row. Every char
/// is kept, so the rows concatenate back to `text`. A trailing empty row is
/// added when the last one is full, so the cursor after it has a place to go.
/// Copied from Jiary.
pub(super) fn wrap_text(text: &str, width: usize) -> Vec<String> {
    let width = width.max(1);
    let chars = text.chars().collect::<Vec<_>>();
    let mut rows = Vec::new();
    let mut start = 0;
    while chars.len() - start > width {
        let window = &chars[start..start + width];
        let fits_exactly = chars[start + width] == ' ';
        let end = match window.iter().rposition(|&c| c == ' ') {
            Some(space) if !fits_exactly => start + space + 1,
            _ => start + width,
        };
        rows.push(chars[start..end].iter().collect());
        start = end;
    }
    let last = chars[start..].iter().collect::<String>();
    let full = chars.len() - start == width;
    rows.push(last);
    if full {
        rows.push(String::new());
    }
    rows
}

/// "1 command", "3 commands".
pub(super) fn plural(count: usize, noun: &str) -> String {
    format!("{count} {noun}{}", if count == 1 { "" } else { "s" })
}

/// Cuts `text` to `width` chars, with `…` in the last one when it's cut.
pub(super) fn truncate(text: &str, width: usize) -> String {
    match text.chars().count() <= width {
        true => text.to_string(),
        false if width == 0 => String::new(),
        false => {
            let mut cut = text.chars().take(width - 1).collect::<String>();
            cut.push('…');
            cut
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncation() {
        assert_eq!(truncate("release notes", 20), "release notes");
        assert_eq!(truncate("release notes", 8), "release…");
        assert_eq!(truncate("abc", 0), "");
    }
}
