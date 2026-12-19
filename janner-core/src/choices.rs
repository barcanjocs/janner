//! What a picker offers for what's typed: the projects a task can move
//! to, and the tasks a dragged-out slot can be for. Fuzzy, best first.

use fuzzy_matcher::FuzzyMatcher;
use fuzzy_matcher::skim::SkimMatcherV2;

use crate::planner::Planner;
use crate::views::Views;

/// Where a task can go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProjectChoice {
    Inbox,
    Project(i64),
    /// A project by the name typed, made when picked.
    New(String),
}

/// What a slot can be for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SlotChoice {
    Task(i64),
    /// A task to make, as typed (quick add's line).
    New(String),
}

impl Planner {
    /// The projects for what's typed, best first, each with what to call
    /// it: with nothing typed, the Inbox then every open project by name;
    /// else those matching, and a new project by that name when none has
    /// it.
    pub fn project_choices(&self, query: &str) -> Vec<(ProjectChoice, String)> {
        let all = std::iter::once((ProjectChoice::Inbox, "Inbox".to_string())).chain(
            self.projects()
                .iter()
                .filter(|p| p.archived_at.is_none())
                .map(|p| (ProjectChoice::Project(p.id), p.name.clone())),
        );
        let query = query.trim();
        if query.is_empty() {
            return all.collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored = all
            .filter_map(|(choice, name)| {
                matcher
                    .fuzzy_match(&name, query)
                    .map(|score| (score, choice, name))
            })
            .collect::<Vec<_>>();
        scored.sort_by_key(|(score, ..)| std::cmp::Reverse(*score));
        let mut choices = scored
            .into_iter()
            .map(|(_, choice, name)| (choice, name))
            .collect::<Vec<_>>();
        let taken = self
            .projects()
            .iter()
            .any(|p| p.name.eq_ignore_ascii_case(query))
            || query.eq_ignore_ascii_case("inbox");
        if !taken {
            choices.push((
                ProjectChoice::New(query.to_string()),
                format!("New project: {query}"),
            ));
        }
        choices
    }
}

impl Views<'_> {
    /// The tasks a slot can be for, for what's typed: every open task
    /// shown, `selected` first, then as the views order them; typed, those
    /// matching best first, and a new task by what's typed last.
    pub fn slot_choices(&self, query: &str, selected: Option<i64>) -> Vec<(SlotChoice, String)> {
        let planner = self.planner;
        let mut tasks = planner
            .tasks()
            .iter()
            .filter(|t| !t.status.is_closed() && self.shown(t))
            .collect::<Vec<_>>();
        tasks.sort_by_key(|t| {
            (
                Some(t.id) != selected,
                planner.soonest(t).is_none(),
                planner.soonest(t),
                t.id,
            )
        });
        let query = query.trim();
        if query.is_empty() {
            return tasks
                .into_iter()
                .map(|t| (SlotChoice::Task(t.id), t.title.clone()))
                .collect();
        }
        let matcher = SkimMatcherV2::default();
        let mut scored = tasks
            .into_iter()
            .filter_map(|t| matcher.fuzzy_match(&t.title, query).map(|score| (score, t)))
            .collect::<Vec<_>>();
        scored.sort_by_key(|(score, _)| std::cmp::Reverse(*score));
        let mut choices = scored
            .into_iter()
            .map(|(_, t)| (SlotChoice::Task(t.id), t.title.clone()))
            .collect::<Vec<_>>();
        choices.push((
            SlotChoice::New(query.to_string()),
            format!("New task: {query}"),
        ));
        choices
    }
}
