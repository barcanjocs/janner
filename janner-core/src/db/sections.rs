//! The db's side of sections (a project's parts) and of the order tasks
//! are put in by hand, and putting them back on undo.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{Change, Db, DbError, invalid, now, parse_stamp, parsed, stamp, task, upsert_task};
use crate::task::Section;

pub(super) const SECTION_COLUMNS: &str = "id, project_id, name, position, folded, created_at";

impl Db {
    /// Every section, by project and position.
    pub fn sections(&self) -> Result<Vec<Section>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {SECTION_COLUMNS} FROM sections ORDER BY project_id, position, id"
        ))?;
        let rows = stmt.query_map([], read_section)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// A new section, last in project `project`.
    pub fn add_section(&mut self, project: i64, name: &str) -> Result<(i64, Change), DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let name = name_or_err(name)?;
        if named(&tx, project, name)?.is_some() {
            return invalid(format!("There's a section {name} already."));
        }
        let id = insert(&tx, project, name, &mut change)?;
        tx.commit()?;
        Ok((id, change))
    }

    pub fn rename_section(&mut self, id: i64, name: &str) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let name = name_or_err(name)?;
        let mut section = section(&tx, id)?;
        if section.name == name {
            return Ok(change);
        }
        if named(&tx, section.project_id, name)?.is_some_and(|other| other.id != id) {
            return invalid(format!("There's a section {name} already."));
        }
        change.sections_before.push(section.clone());
        section.name = name.to_string();
        upsert_section(&tx, &section)?;
        tx.commit()?;
        Ok(change)
    }

    /// Deletes a section; its tasks stay in the project, in none.
    pub fn delete_section(&mut self, id: i64) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let deleted = section(&tx, id)?;
        let mut stmt = tx.prepare(&format!(
            "SELECT {} FROM tasks WHERE section_id = ?1 AND parent_id IS NULL ORDER BY id",
            super::TASK_COLUMNS
        ))?;
        change.tasks_before = stmt
            .query_map([id], super::read_task)?
            .collect::<Result<_, _>>()?;
        drop(stmt);
        // After the project's own tasks, in the order they had.
        let mut held = change.tasks_before.clone();
        held.sort_by_key(|t| (t.position, t.id));
        let base = super::next_position(&tx)?;
        for (i, mut task) in held.into_iter().enumerate() {
            task.position = base + i as i64;
            task.section_id = None;
            upsert_task(&tx, &task)?;
        }
        change.sections_before.push(deleted);
        tx.execute("DELETE FROM sections WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(change)
    }

    /// Swaps section `id` with the one before (`up`) or after it in its
    /// project; nothing at either end.
    pub fn move_section(&mut self, id: i64, up: bool) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let moved = section(&tx, id)?;
        let mut order = of_project(&tx, moved.project_id)?;
        let Some(at) = order.iter().position(|s| s.id == id) else {
            return Ok(change);
        };
        let other = match up {
            true => at.checked_sub(1),
            false => Some(at + 1).filter(|&i| i < order.len()),
        };
        let Some(other) = other else {
            return Ok(change);
        };
        change.sections_before.extend(order.iter().cloned());
        order.swap(at, other);
        // Renumbered, so ties (by hand) can't keep them in place.
        for (i, section) in order.iter_mut().enumerate() {
            section.position = i as i64 + 1;
            upsert_section(&tx, section)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Folds section `id` (its heading alone shows), or unfolds it.
    pub fn set_folded(&mut self, id: i64, folded: bool) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut section = section(&tx, id)?;
        if section.folded == folded {
            return Ok(change);
        }
        change.sections_before.push(section.clone());
        section.folded = folded;
        upsert_section(&tx, &section)?;
        tx.commit()?;
        Ok(change)
    }

    /// Puts tasks `ids` in that order, in section `section` (top-level
    /// tasks; subtasks keep theirs, none): positions 1, 2, … Only what
    /// changes is written.
    pub fn reorder_tasks(&mut self, ids: &[i64], section: Option<i64>) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        for (i, &id) in ids.iter().enumerate() {
            let mut placed = task(&tx, id)?;
            let in_section = match placed.parent_id {
                Some(_) => None,
                None => section,
            };
            let position = i as i64 + 1;
            if (placed.position, placed.section_id) == (position, in_section) {
                continue;
            }
            change.tasks_before.push(placed.clone());
            placed.position = position;
            placed.section_id = in_section;
            upsert_task(&tx, &placed)?;
        }
        tx.commit()?;
        Ok(change)
    }
}

/// Project `project`'s section named `name` (any case), made last in it
/// when there's none.
pub(super) fn section_for(
    conn: &Connection,
    project: i64,
    name: &str,
    change: &mut Change,
) -> Result<i64, DbError> {
    let name = name_or_err(name)?;
    match named(conn, project, name)? {
        Some(found) => Ok(found.id),
        None => insert(conn, project, name, change),
    }
}

/// Project `project`'s sections, in order.
pub(super) fn of_project(conn: &Connection, project: i64) -> Result<Vec<Section>, DbError> {
    let mut stmt = conn.prepare(&format!(
        "SELECT {SECTION_COLUMNS} FROM sections WHERE project_id = ?1 ORDER BY position, id"
    ))?;
    let rows = stmt.query_map([project], read_section)?;
    Ok(rows.collect::<Result<_, _>>()?)
}

/// Undo's part, before the tasks: the sections that were there, back.
pub(super) fn restore(conn: &Connection, change: &Change) -> Result<(), DbError> {
    for section in change
        .sections_before
        .iter()
        .filter(|s| !change.created_sections.contains(&s.id))
    {
        upsert_section(conn, section)?;
    }
    Ok(())
}

/// Undo's part, after the tasks: the sections the change made, gone.
pub(super) fn remove_created(conn: &Connection, change: &Change) -> Result<(), DbError> {
    for id in &change.created_sections {
        conn.execute("DELETE FROM sections WHERE id = ?1", [id])?;
    }
    Ok(())
}

fn insert(
    conn: &Connection,
    project: i64,
    name: &str,
    change: &mut Change,
) -> Result<i64, DbError> {
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM sections WHERE project_id = ?1",
        [project],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO sections (project_id, name, position, created_at) VALUES (?1, ?2, ?3, ?4)",
        params![project, name, position, stamp(now())],
    )?;
    let id = conn.last_insert_rowid();
    change.created_sections.push(id);
    Ok(id)
}

fn name_or_err(name: &str) -> Result<&str, DbError> {
    match name.trim() {
        "" => invalid("A section needs a name."),
        name if name.contains('/') => invalid("A section's name can't have a /."),
        name => Ok(name),
    }
}

fn named(conn: &Connection, project: i64, name: &str) -> Result<Option<Section>, DbError> {
    Ok(conn
        .query_row(
            &format!(
                "SELECT {SECTION_COLUMNS} FROM sections
                 WHERE project_id = ?1 AND name = ?2 COLLATE NOCASE"
            ),
            params![project, name],
            read_section,
        )
        .optional()?)
}

fn section(conn: &Connection, id: i64) -> Result<Section, DbError> {
    conn.query_row(
        &format!("SELECT {SECTION_COLUMNS} FROM sections WHERE id = ?1"),
        [id],
        read_section,
    )
    .optional()?
    .map_or_else(|| invalid(format!("There's no section #{id}.")), Ok)
}

fn upsert_section(conn: &Connection, section: &Section) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO sections (id, project_id, name, position, folded, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)
         ON CONFLICT(id) DO UPDATE SET
            project_id = excluded.project_id, name = excluded.name,
            position = excluded.position, folded = excluded.folded,
            created_at = excluded.created_at",
        params![
            section.id,
            section.project_id,
            section.name,
            section.position,
            section.folded,
            stamp(section.created_at),
        ],
    )?;
    Ok(())
}

pub(super) fn read_section(row: &Row) -> rusqlite::Result<Section> {
    Ok(Section {
        id: row.get(0)?,
        project_id: row.get(1)?,
        name: row.get(2)?,
        position: row.get(3)?,
        folded: row.get(4)?,
        created_at: parsed(row, 5, parse_stamp)?,
    })
}
