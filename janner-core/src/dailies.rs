//! Dailies: things rated once a day, 1 to 5 (gym, mood, productivity),
//! a set of your own. The Dailies view shows a day's, one row each.

use chrono::{DateTime, NaiveDate, Utc};

/// The best a daily can be rated; 1 is the least.
pub const MOST: u8 = 5;

/// One thing rated each day. Removing it archives it: its ratings stay.
#[derive(Clone, Debug, PartialEq)]
pub struct Daily {
    pub id: i64,
    pub name: String,
    /// Where it shows: the lowest first.
    pub position: i64,
    pub created_at: DateTime<Utc>,
    pub archived_at: Option<DateTime<Utc>>,
}

/// A daily's rating on a day; `rating: None` is none (for undo, a
/// rating that wasn't there).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rating {
    pub daily_id: i64,
    pub day: NaiveDate,
    pub rating: Option<u8>,
}

/// `●●●○○`: a rating out of five, as dots.
pub fn dots(rating: Option<u8>) -> String {
    let n = usize::from(rating.unwrap_or(0).min(MOST));
    "●".repeat(n) + &"○".repeat(usize::from(MOST) - n)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dots_fill_up_to_the_rating() {
        assert_eq!(dots(None), "○○○○○");
        assert_eq!(dots(Some(3)), "●●●○○");
        assert_eq!(dots(Some(5)), "●●●●●");
    }
}
