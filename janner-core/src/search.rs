//! Search (`/`): tasks whose title, project, description or notes hold
//! every word
//! typed, any case, as `janner find` matches (and its notes too). Open
//! tasks first, then closed; those matched by title or project before
//! those found only in a note, which shows a snippet of it.

use crate::planner::Planner;
use crate::task::{Project, Status, Task};

/// The most results listed.
pub const MAX_HITS: usize = 50;
/// Search's line above its results, the same in both apps: what to type,
/// or how many were found.
pub fn count_line(query: &str, found: usize) -> String {
    match (query.trim().is_empty(), found) {
        (true, _) => "words in a task's title, project, description or notes".to_string(),
        (false, 0) => "nothing found".to_string(),
        (false, 1) => "1 task".to_string(),
        (false, n) if n == MAX_HITS => format!("the first {n} tasks"),
        (false, n) => format!("{n} tasks"),
    }
}

/// About how much of a note shows around what matched.
const SNIPPET_CHARS: usize = 60;

/// A task found, its project, and the part of a note that matched when
/// its title and project didn't hold every word.
#[derive(Clone, Debug)]
pub struct Hit<'a> {
    pub task: &'a Task,
    pub project: Option<&'a Project>,
    pub note: Option<String>,
}

impl Planner {
    /// The tasks `query` finds, best first (see the module's doc); none
    /// for an empty query.
    pub fn search(&self, query: &str) -> Vec<Hit<'_>> {
        let words = query
            .split_whitespace()
            .map(str::to_lowercase)
            .collect::<Vec<_>>();
        if words.is_empty() {
            return Vec::new();
        }
        let mut hits = Vec::new();
        for task in self.tasks() {
            // A subtask's project is its task's.
            let project_id = match task.parent_id {
                Some(parent) => self.task(parent).and_then(|p| p.project_id),
                None => task.project_id,
            };
            let project = self.project(project_id);
            let head = format!(
                "{} {}",
                task.title.to_lowercase(),
                project.map_or(String::new(), |p| p.name.to_lowercase())
            );
            if words.iter().all(|w| head.contains(w.as_str())) {
                hits.push((
                    false,
                    Hit {
                        task,
                        project,
                        note: None,
                    },
                ));
                continue;
            }
            // Its description first, then its notes.
            let notes = task
                .description
                .as_deref()
                .into_iter()
                .chain(self.task_notes(task.id).map(|n| n.text.as_str()))
                .collect::<Vec<_>>();
            let all = format!("{head} {}", notes.join(" ").to_lowercase());
            if !words.iter().all(|w| all.contains(w.as_str())) {
                continue;
            }
            // The note holding a word the title and project don't.
            let missing = words.iter().find(|w| !head.contains(w.as_str()));
            let note = missing.and_then(|word| notes.iter().find_map(|n| snippet(n, word)));
            hits.push((
                true,
                Hit {
                    task,
                    project,
                    note,
                },
            ));
        }
        let rank = |status: Status| match status {
            Status::Doing => 0,
            Status::Todo => 1,
            Status::Done | Status::Dropped => 2,
        };
        hits.sort_by_key(|(in_note, hit)| (rank(hit.task.status), *in_note, -hit.task.id));
        hits.into_iter()
            .take(MAX_HITS)
            .map(|(_, hit)| hit)
            .collect()
    }
}

/// Some of `text` around the first `word` (lower case) in it, on one
/// line, `…` where it's cut.
fn snippet(text: &str, word: &str) -> Option<String> {
    let flat = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let lower = flat.to_lowercase();
    let at = lower.find(word)?;
    // Back to the start of a char, in `flat`'s terms (lower-casing keeps
    // byte lengths for most text; when it doesn't, start from the top).
    let at = if lower.len() == flat.len() { at } else { 0 };
    let chars = flat.chars().collect::<Vec<_>>();
    let at_char = flat[..at.min(flat.len())].chars().count();
    let from = at_char.saturating_sub(SNIPPET_CHARS / 3);
    let to = (from + SNIPPET_CHARS).min(chars.len());
    let mut out = chars[from..to].iter().collect::<String>();
    if from > 0 {
        out.insert(0, '…');
    }
    if to < chars.len() {
        out.push('…');
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_snippet_is_cut_around_the_word() {
        let text = "The first part of a long note goes on and on before the covariance pilot finally ran, and after it more words follow too.";
        let cut = snippet(text, "covariance").unwrap();
        assert!(cut.contains("covariance pilot"), "{cut}");
        assert!(cut.starts_with('…') && cut.ends_with('…'), "{cut}");
        assert_eq!(snippet("short", "short").as_deref(), Some("short"));
        assert_eq!(snippet("short", "nope"), None);
    }
}
