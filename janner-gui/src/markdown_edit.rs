//! Help while writing a note's Markdown (the note box, overlays.rs),
//! worked out on the text alone so the box only applies the change:
//!
//! - a new line under a list item starts the next one (`- `, `* `,
//!   `2. `, `- [ ] `), and under an empty one ends the list;
//! - `*` pairs: typed after a space it closes (`*|*`), again inside an
//!   empty pair it doubles (`**|**`), typed at a word's end before a
//!   closing `*` it steps over it; Backspace in an empty pair takes both;
//!   a `* ` bullet keeps no stray closing `*`.

use std::ops::Range;

/// A change to make after an edit: `range` (bytes) becomes `text`, then
/// the cursor at `cursor`.
#[derive(Debug, PartialEq, Eq)]
pub struct Fix {
    pub range: Range<usize>,
    pub text: String,
    pub cursor: usize,
}

/// What to change now that `before` became `after`, the cursor at
/// `cursor` (bytes); none for most edits.
pub fn fix(before: &str, after: &str, cursor: usize) -> Option<Fix> {
    if cursor > after.len() || !after.is_char_boundary(cursor) {
        return None;
    }
    // One character typed just before the cursor.
    let typed = cursor > 0
        && after.len() == before.len() + 1
        && before.get(..cursor - 1) == after.get(..cursor - 1)
        && before.get(cursor - 1..) == after.get(cursor..);
    if typed {
        return match &after[cursor - 1..cursor] {
            "\n" => next_item(after, cursor),
            "*" => star(after, cursor),
            " " => star_bullet(after, cursor),
            _ => None,
        };
    }
    // One character deleted at the cursor (Backspace).
    let deleted = before.len() == after.len() + 1
        && before.get(..cursor) == after.get(..cursor)
        && before.get(cursor + 1..) == after.get(cursor..);
    if deleted && before.get(cursor..cursor + 1) == Some("*") {
        return empty_pair(after, cursor);
    }
    None
}

/// Whether the character before byte `at` is a space or the line's
/// start (or the text's).
fn open_before(text: &str, at: usize) -> bool {
    text[..at]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace)
}

/// Whether the character at byte `at` is a space or the line's end (or
/// the text's).
fn open_after(text: &str, at: usize) -> bool {
    text[at..].chars().next().is_none_or(char::is_whitespace)
}

/// A `*` just typed (it's at `cursor - 1`).
fn star(text: &str, cursor: usize) -> Option<Fix> {
    let star = cursor - 1;
    let next_is_star = text[cursor..].starts_with('*');
    // Inside a pair just opened, `*|*` (or `**|**` taken further): it
    // doubles.
    let in_empty_pair = next_is_star
        && text[..star].ends_with('*')
        && open_before(text, text[..star].trim_end_matches('*').len());
    if in_empty_pair {
        return Some(Fix {
            range: cursor..cursor,
            text: "*".to_string(),
            cursor,
        });
    }
    // At a word's end, before a closing `*`: it steps over it.
    if next_is_star && !open_before(text, star) {
        return Some(Fix {
            range: cursor..cursor + 1,
            text: String::new(),
            cursor,
        });
    }
    // After a space, before one: it opens a pair.
    if open_before(text, star) && open_after(text, cursor) {
        return Some(Fix {
            range: cursor..cursor,
            text: "*".to_string(),
            cursor,
        });
    }
    None
}

/// Backspace in an empty pair (`*|*`): the closing `*` goes too.
fn empty_pair(text: &str, cursor: usize) -> Option<Fix> {
    let opener = text[..cursor].trim_end_matches('*');
    let closer_follows = text[cursor..].starts_with('*');
    (closer_follows && open_before(text, opener.len())).then(|| Fix {
        range: cursor..cursor + 1,
        text: String::new(),
        cursor,
    })
}

/// Under a list item, the next one's marker; under an empty one, the
/// list ended (its marker gone, the new line too).
fn next_item(text: &str, cursor: usize) -> Option<Fix> {
    let end = cursor - 1;
    let start = text[..end].rfind('\n').map_or(0, |i| i + 1);
    let line = &text[start..end];
    let indent_len = line.len() - line.trim_start_matches([' ', '\t']).len();
    let (indent, rest) = line.split_at(indent_len);
    let (marker, rest) = marker(rest)?;
    let (task, content) = match rest
        .strip_prefix("[ ] ")
        .or_else(|| rest.strip_prefix("[x] "))
        .or_else(|| rest.strip_prefix("[X] "))
    {
        Some(content) => (true, content),
        None if matches!(rest, "[ ]" | "[x]" | "[X]") => (true, ""),
        None => (false, rest),
    };
    if content.trim().is_empty() {
        // Enter on an empty item: no more list.
        return Some(Fix {
            range: start..cursor,
            text: String::new(),
            cursor: start,
        });
    }
    let mut next = match marker {
        Marker::Bullet(c) => format!("{indent}{c} "),
        Marker::Number(n) => format!("{indent}{}. ", n + 1),
    };
    if task {
        next.push_str("[ ] ");
    }
    let at = cursor + next.len();
    Some(Fix {
        range: cursor..cursor,
        text: next,
        cursor: at,
    })
}

enum Marker {
    Bullet(char),
    Number(u64),
}

/// A list item's marker at the start of `text`, and what follows it.
fn marker(text: &str) -> Option<(Marker, &str)> {
    for bullet in ['-', '*', '+'] {
        if let Some(rest) = text.strip_prefix(bullet).and_then(|r| r.strip_prefix(' ')) {
            return Some((Marker::Bullet(bullet), rest));
        }
    }
    let digits = text.chars().take_while(char::is_ascii_digit).count();
    let rest = text[digits..].strip_prefix(". ")?;
    Some((Marker::Number(text[..digits].parse().ok()?), rest))
}

/// `* ` typed to start a bullet: the pair it opened (`*|*`) reads `* |*`;
/// the closing one goes.
fn star_bullet(text: &str, cursor: usize) -> Option<Fix> {
    let start = text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let end = text[cursor..].find('\n').map_or(text.len(), |i| cursor + i);
    let (head, tail) = (&text[start..cursor], &text[cursor..end]);
    (head.trim_start() == "* " && tail == "*").then(|| Fix {
        range: cursor..cursor + 1,
        text: String::new(),
        cursor,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Types `typed` at `|` in `text`, applying any fix, as the box does:
    /// the text after, `|` where the cursor is.
    fn type_in(text: &str, typed: &str) -> String {
        let mut at = text.find('|').unwrap();
        let mut now = text.replace('|', "");
        for c in typed.chars() {
            let before = now.clone();
            match c {
                '\u{8}' => {
                    let prev = now[..at].chars().next_back().unwrap();
                    at -= prev.len_utf8();
                    now.remove(at);
                }
                c => {
                    now.insert(at, c);
                    at += c.len_utf8();
                }
            }
            if let Some(fix) = fix(&before, &now, at) {
                now.replace_range(fix.range, &fix.text);
                at = fix.cursor;
            }
        }
        format!("{}|{}", &now[..at], &now[at..])
    }

    #[test]
    fn a_new_line_in_a_list_starts_the_next_item() {
        assert_eq!(type_in("- milk|", "\n"), "- milk\n- |");
        assert_eq!(type_in("intro\n  * eggs|", "\n"), "intro\n  * eggs\n  * |");
        assert_eq!(type_in("1. one\n2. two|", "\n"), "1. one\n2. two\n3. |");
        assert_eq!(type_in("- [x] done|", "\n"), "- [x] done\n- [ ] |");
        // Not in a list, or mid-word: just the line break.
        assert_eq!(type_in("plain|", "\n"), "plain\n|");
        assert_eq!(type_in("-dash|", "\n"), "-dash\n|");
        // Under an empty item, the list ends.
        assert_eq!(type_in("- milk\n- |", "\n"), "- milk\n|");
        assert_eq!(type_in("- [ ] |", "\n"), "|");
    }

    #[test]
    fn stars_pair_double_and_step_over() {
        assert_eq!(type_in("|", "*"), "*|*");
        assert_eq!(type_in("|", "**"), "**|**");
        assert_eq!(type_in("a |", "*it*"), "a *it*|");
        assert_eq!(type_in("a |", "**bold**"), "a **bold**|");
        assert_eq!(type_in("|", "**b** and *i*"), "**b** and *i*|");
        // Inside a word, a star is just a star.
        assert_eq!(type_in("2|", "*3"), "2*3|");
        // Backspace in an empty pair takes both.
        assert_eq!(type_in("|", "*\u{8}"), "|");
        assert_eq!(type_in("|", "**\u{8}\u{8}"), "|");
    }

    #[test]
    fn a_star_bullet_starts_a_list() {
        assert_eq!(type_in("|", "* milk"), "* milk|");
        assert_eq!(type_in("|", "* milk\n"), "* milk\n* |");
    }
}
