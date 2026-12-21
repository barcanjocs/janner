//! The db's side of the dailies (dailies.rs): the items, their ratings,
//! and putting them back on undo.

use chrono::{DateTime, NaiveDate, Utc};
use rusqlite::{Connection, OptionalExtension, Row, params};

use super::{Change, Db, DbError, invalid, optional, parse_stamp, parsed, stamp};
use crate::dailies::{Daily, MOST, Rating};

pub(super) const DAILY_COLUMNS: &str = "id, name, position, created_at, archived_at";

impl Db {
    /// Every daily, archived ones too, in order.
    pub fn dailies(&self) -> Result<Vec<Daily>, DbError> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT {DAILY_COLUMNS} FROM dailies ORDER BY position, id"
        ))?;
        let rows = stmt.query_map([], read_daily)?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every rating, by day.
    pub fn daily_ratings(&self) -> Result<Vec<Rating>, DbError> {
        let mut stmt = self
            .conn
            .prepare("SELECT daily_id, day, rating FROM daily_ratings ORDER BY day, daily_id")?;
        let rows = stmt.query_map([], |row| {
            Ok(Rating {
                daily_id: row.get(0)?,
                day: parsed(row, 1, |s| s.parse().ok())?,
                rating: Some(row.get(2)?),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// A new daily, last in order.
    pub fn add_daily(&mut self, name: &str, now: DateTime<Utc>) -> Result<(i64, Change), DbError> {
        let name = name_or_err(name)?;
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let position: i64 = tx.query_row(
            "SELECT COALESCE(MAX(position), 0) + 1 FROM dailies",
            [],
            |row| row.get(0),
        )?;
        tx.execute(
            "INSERT INTO dailies (name, position, created_at) VALUES (?1, ?2, ?3)",
            params![name, position, stamp(now)],
        )?;
        let id = tx.last_insert_rowid();
        change.created_dailies.push(id);
        tx.commit()?;
        Ok((id, change))
    }

    pub fn rename_daily(&mut self, id: i64, name: &str) -> Result<Change, DbError> {
        let name = name_or_err(name)?;
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut daily = daily(&tx, id)?;
        if daily.name == name {
            return Ok(change);
        }
        change.dailies_before.push(daily.clone());
        daily.name = name.to_string();
        upsert_daily(&tx, &daily)?;
        tx.commit()?;
        Ok(change)
    }

    /// Takes daily `id` off the list; its ratings are kept.
    pub fn archive_daily(&mut self, id: i64, now: DateTime<Utc>) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut daily = daily(&tx, id)?;
        change.dailies_before.push(daily.clone());
        daily.archived_at = Some(now);
        upsert_daily(&tx, &daily)?;
        tx.commit()?;
        Ok(change)
    }

    /// Swaps daily `id` with the one before (`up`) or after it among
    /// those listed; nothing at either end.
    pub fn move_daily(&mut self, id: i64, up: bool) -> Result<Change, DbError> {
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        let mut moved = daily(&tx, id)?;
        let neighbour = tx
            .query_row(
                &format!(
                    "SELECT {DAILY_COLUMNS} FROM dailies WHERE archived_at IS NULL AND id != ?1
                     AND (position, id) {} (?2, ?1)
                     ORDER BY position {}, id {} LIMIT 1",
                    if up { "<" } else { ">" },
                    if up { "DESC" } else { "ASC" },
                    if up { "DESC" } else { "ASC" },
                ),
                params![id, moved.position],
                read_daily,
            )
            .optional()?;
        let Some(mut other) = neighbour else {
            return Ok(change);
        };
        change.dailies_before.extend([moved.clone(), other.clone()]);
        match moved.position == other.position {
            // Tied (never by these steps, but by hand): step past it.
            true => moved.position = other.position + if up { -1 } else { 1 },
            false => (moved.position, other.position) = (other.position, moved.position),
        }
        upsert_daily(&tx, &moved)?;
        upsert_daily(&tx, &other)?;
        tx.commit()?;
        Ok(change)
    }

    /// Rates daily `id` on `day`, 1 to 5; `None` clears it.
    pub fn rate_daily(
        &mut self,
        id: i64,
        day: NaiveDate,
        rating: Option<u8>,
    ) -> Result<Change, DbError> {
        if rating.is_some_and(|r| r > MOST) {
            return invalid(format!("A daily is rated 1 to {MOST}, or 0 for not done."));
        }
        let tx = self.conn.transaction()?;
        let mut change = Change::default();
        daily(&tx, id)?;
        let before = Rating {
            daily_id: id,
            day,
            rating: tx
                .query_row(
                    "SELECT rating FROM daily_ratings WHERE daily_id = ?1 AND day = ?2",
                    params![id, day.to_string()],
                    |row| row.get(0),
                )
                .optional()?,
        };
        if before.rating == rating {
            return Ok(change);
        }
        change.ratings_before.push(before);
        put_rating(&tx, &Rating { rating, ..before })?;
        tx.commit()?;
        Ok(change)
    }
}

/// Undo's part for the dailies: what was there back, what was made gone.
pub(super) fn undo(conn: &Connection, change: &Change) -> Result<(), DbError> {
    for daily in change
        .dailies_before
        .iter()
        .filter(|d| !change.created_dailies.contains(&d.id))
    {
        upsert_daily(conn, daily)?;
    }
    for rating in &change.ratings_before {
        put_rating(conn, rating)?;
    }
    for id in &change.created_dailies {
        conn.execute("DELETE FROM daily_ratings WHERE daily_id = ?1", [id])?;
        conn.execute("DELETE FROM dailies WHERE id = ?1", [id])?;
    }
    Ok(())
}

fn name_or_err(name: &str) -> Result<&str, DbError> {
    match name.trim() {
        "" => invalid("A daily needs a name."),
        name => Ok(name),
    }
}

fn daily(conn: &Connection, id: i64) -> Result<Daily, DbError> {
    conn.query_row(
        &format!("SELECT {DAILY_COLUMNS} FROM dailies WHERE id = ?1"),
        [id],
        read_daily,
    )
    .optional()?
    .map_or_else(|| invalid(format!("There's no daily #{id}.")), Ok)
}

fn upsert_daily(conn: &Connection, daily: &Daily) -> Result<(), DbError> {
    conn.execute(
        "INSERT INTO dailies (id, name, position, created_at, archived_at)
         VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT(id) DO UPDATE SET
            name = excluded.name, position = excluded.position,
            created_at = excluded.created_at, archived_at = excluded.archived_at",
        params![
            daily.id,
            daily.name,
            daily.position,
            stamp(daily.created_at),
            daily.archived_at.map(stamp),
        ],
    )?;
    Ok(())
}

/// Sets a rating, or with `rating: None` removes it.
fn put_rating(conn: &Connection, rating: &Rating) -> Result<(), DbError> {
    let day = rating.day.to_string();
    match rating.rating {
        Some(value) => conn.execute(
            "INSERT INTO daily_ratings (daily_id, day, rating) VALUES (?1, ?2, ?3)
             ON CONFLICT(daily_id, day) DO UPDATE SET rating = excluded.rating",
            params![rating.daily_id, day, value],
        )?,
        None => conn.execute(
            "DELETE FROM daily_ratings WHERE daily_id = ?1 AND day = ?2",
            params![rating.daily_id, day],
        )?,
    };
    Ok(())
}

pub(super) fn read_daily(row: &Row) -> rusqlite::Result<Daily> {
    Ok(Daily {
        id: row.get(0)?,
        name: row.get(1)?,
        position: row.get(2)?,
        created_at: parsed(row, 3, parse_stamp)?,
        archived_at: optional(row, 4, parse_stamp)?,
    })
}
