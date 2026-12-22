//! The db's side of areas (the parts of life projects belong to), and
//! putting them back on undo.

use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{Change, Db, DbError, invalid, now, parse_stamp, parsed, stamp};
use crate::task::Area;

pub(super) const AREA_COLUMNS: &str = "id, name, position, created_at, description";

impl Db {
    /// Every area, in order.
    pub fn areas(&self) -> Result<Vec<Area>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {AREA_COLUMNS} FROM areas ORDER BY position, id"
        ))?;
        let rows = stmt.query_map([], read_area)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// A new area, last; not when there's one by that name.
    pub fn add_area(&mut self, name: &str) -> Result<(i64, Change), DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let name = name_or_err(name)?;
        if let Some(found) = named(&tx, name)? {
            return invalid(format!("There's an area {} already.", found.name));
        }
        let id = area_for(&tx, name, &mut change)?;
        tx.commit()?;
        Ok((id, change))
    }

    /// Area `id`'s description, replaced; empty deletes it.
    pub fn set_area_description(&mut self, id: i64, text: &str) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut described = area(&tx, id)?;
        let text = Some(text.trim())
            .filter(|t| !t.is_empty())
            .map(str::to_string);
        if described.description == text {
            return Ok(change);
        }
        change.areas_before.push(described.clone());
        described.description = text;
        upsert_area(&tx, &described)?;
        tx.commit()?;
        Ok(change)
    }

    pub fn rename_area(&mut self, id: i64, name: &str) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let name = name_or_err(name)?;
        let mut area = area(&tx, id)?;
        if area.name == name {
            return Ok(change);
        }
        if named(&tx, name)?.is_some_and(|other| other.id != id) {
            return invalid(format!("There's an area {name} already."));
        }
        change.areas_before.push(area.clone());
        area.name = name.to_string();
        upsert_area(&tx, &area)?;
        tx.commit()?;
        Ok(change)
    }

    /// Deletes an area; its projects stay, in none.
    pub fn delete_area(&mut self, id: i64) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let deleted = area(&tx, id)?;
        let mut stmt = tx.prepare(&format!(
            "SELECT {} FROM projects WHERE area_id = ?1 ORDER BY id",
            super::PROJECT_COLUMNS
        ))?;
        change.projects_before = stmt
            .query_map([id], super::read_project)?
            .collect::<Result<_, _>>()?;
        drop(stmt);
        // Its notes go with it.
        change.notes_before = super::notes_on(&tx, "area_id", id)?;
        change.areas_before.push(deleted);
        tx.execute("DELETE FROM areas WHERE id = ?1", [id])?;
        tx.commit()?;
        Ok(change)
    }

    /// Puts the areas in `order`: positions 1, 2, …
    pub fn order_areas(&mut self, order: &[i64]) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        for (i, &id) in order.iter().enumerate() {
            let mut placed = area(&tx, id)?;
            if placed.position == i as i64 + 1 {
                continue;
            }
            change.areas_before.push(placed.clone());
            placed.position = i as i64 + 1;
            upsert_area(&tx, &placed)?;
        }
        tx.commit()?;
        Ok(change)
    }

    /// Swaps area `id` with the one before (`up`) or after it.
    pub fn move_area(&mut self, id: i64, up: bool) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut order = {
            let mut stmt = tx.prepare(&format!(
                "SELECT {AREA_COLUMNS} FROM areas ORDER BY position, id"
            ))?;
            stmt.query_map([], read_area)?
                .collect::<Result<Vec<_>, _>>()?
        };
        let Some(at) = order.iter().position(|a| a.id == id) else {
            return invalid(format!("There's no area #{id}."));
        };
        let other = match up {
            true => at.checked_sub(1),
            false => Some(at + 1).filter(|&i| i < order.len()),
        };
        let Some(other) = other else {
            return Ok(change);
        };
        change.areas_before.extend(order.iter().cloned());
        order.swap(at, other);
        for (i, area) in order.iter_mut().enumerate() {
            area.position = i as i64 + 1;
            upsert_area(&tx, area)?;
        }
        tx.commit()?;
        Ok(change)
    }
}

/// The area named `name` (any case), made last when there's none.
pub(super) fn area_for(conn: &Connection, name: &str, change: &mut Change) -> Result<i64, DbError> {
    let name = name_or_err(name)?;
    if let Some(found) = named(conn, name)? {
        return Ok(found.id);
    }
    let position: i64 = conn.query_row(
        "SELECT COALESCE(MAX(position), 0) + 1 FROM areas",
        [],
        |row| row.get(0),
    )?;
    conn.execute(
        "INSERT INTO areas (name, position, created_at) VALUES (?1, ?2, ?3)",
        params![name, position, stamp(now())],
    )?;
    let id = conn.last_insert_rowid();
    change.created_areas.push(id);
    Ok(id)
}

/// Undo's part, before the projects: the areas that were there, back.
pub(super) fn restore(conn: &Connection, change: &Change) -> Result<(), DbError> {
    for area in change
        .areas_before
        .iter()
        .filter(|a| !change.created_areas.contains(&a.id))
    {
        upsert_area(conn, area)?;
    }
    Ok(())
}

/// Undo's part, after the projects: the areas the change made, gone.
pub(super) fn remove_created(conn: &Connection, change: &Change) -> Result<(), DbError> {
    for id in &change.created_areas {
        conn.execute("DELETE FROM areas WHERE id = ?1", [id])?;
    }
    Ok(())
}

fn name_or_err(name: &str) -> Result<&str, DbError> {
    match name.trim() {
        "" => invalid("An area needs a name."),
        name => Ok(name),
    }
}

fn named(conn: &Connection, name: &str) -> Result<Option<Area>, DbError> {
    Ok(conn
        .query_row(
            &format!("SELECT {AREA_COLUMNS} FROM areas WHERE name = ?1 COLLATE NOCASE"),
            [name],
            read_area,
        )
        .optional()?)
}

pub(super) fn area(conn: &Connection, id: i64) -> Result<Area, DbError> {
    conn.query_row(
        &format!("SELECT {AREA_COLUMNS} FROM areas WHERE id = ?1"),
        [id],
        read_area,
    )
    .optional()?
    .map_or_else(|| invalid(format!("There's no area #{id}.")), Ok)
}

fn upsert_area(conn: &Connection, area: &Area) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO areas (id, name, position, created_at, description)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, position = excluded.position,
            created_at = excluded.created_at, description = excluded.description",
        params![
            area.id,
            area.name,
            area.position,
            stamp(area.created_at),
            area.description
        ],
    )?;
    Ok(())
}

pub(super) fn read_area(row: &Row) -> rusqlite::Result<Area> {
    Ok(Area {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
        created_at: parsed(row, 3, parse_stamp)?,
        description: row.get(4)?,
    })
}
