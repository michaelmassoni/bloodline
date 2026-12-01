//! The family calendar: upcoming birthdays and anniversaries, like Family Echo's.

use crate::date::FuzzyDate;
use crate::model::{Id, PartnershipKind, Person, Tree};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Birthday,
    /// A wedding anniversary.
    Anniversary,
    /// The anniversary of a current partnership's start, for couples who aren't married.
    Together,
    /// The anniversary of a death.
    Remembrance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CalendarEvent {
    pub kind: EventKind,
    /// The next date it falls on, on or after `today`.
    pub date: (i32, u8, u8),
    /// Days from `today` (0 = today).
    pub days_away: i64,
    pub people: Vec<Id>,
    /// Who: "Mary Smith", or "Mary Smith and John Smith".
    pub title: String,
    /// What: "Birthday · turns 34", "25th anniversary", "Would have been 90".
    pub detail: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CalendarOptions {
    /// Also show the birthdays and death anniversaries of people who have died.
    pub include_deceased: bool,
}

fn leap(y: i32) -> bool {
    y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)
}

/// Days since 1970-01-01 (proleptic Gregorian), for counting days between dates.
fn day_number(y: i32, m: u8, d: u8) -> i64 {
    let (y, m) = if m <= 2 {
        (i64::from(y) - 1, i64::from(m) + 9)
    } else {
        (i64::from(y), i64::from(m) - 3)
    };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * m + 2) / 5 + i64::from(d) - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The next occurrence of month/day on or after `today`. 29 February falls on 28 February
/// in other years.
fn next_occurrence(today: (i32, u8, u8), month: u8, day: u8) -> (i32, u8, u8) {
    let on = |y: i32| {
        if month == 2 && day == 29 && !leap(y) {
            (y, 2, 28)
        } else {
            (y, month, day)
        }
    };
    let this = on(today.0);
    if (this.1, this.2) >= (today.1, today.2) {
        this
    } else {
        on(today.0 + 1)
    }
}

/// The month, day and (if known) year of an exact-day date.
fn month_day(date: &Option<FuzzyDate>) -> Option<(u8, u8, Option<i32>)> {
    match date {
        Some(FuzzyDate::On(p)) if !p.approximate => Some((p.month?, p.day?, p.year)),
        _ => None,
    }
}

fn ordinal(n: i32) -> String {
    let suffix = match (n % 10, n % 100) {
        (_, 11..=13) => "th",
        (1, _) => "st",
        (2, _) => "nd",
        (3, _) => "rd",
        _ => "th",
    };
    format!("{n}{suffix}")
}

/// Upcoming events over the next year, soonest first.
pub fn upcoming(tree: &Tree, today: (i32, u8, u8), opts: CalendarOptions) -> Vec<CalendarEvent> {
    let today_n = day_number(today.0, today.1, today.2);
    let mut events = Vec::new();
    let mut push = |kind, (m, d): (u8, u8), people: Vec<Id>, title: String, detail: String| {
        let date = next_occurrence(today, m, d);
        events.push(CalendarEvent {
            kind,
            date,
            days_away: day_number(date.0, date.1, date.2) - today_n,
            people,
            title,
            detail,
        });
    };

    for (id, p) in tree.living_people() {
        let dead = p.is_deceased();
        if dead && !opts.include_deceased {
            continue;
        }
        if let Some((m, d, year)) = month_day(&p.birth.date) {
            let next_year = next_occurrence(today, m, d).0;
            let detail = match (year, dead) {
                (Some(y), false) if next_year > y => format!("Birthday · turns {}", next_year - y),
                (Some(y), true) if next_year > y => format!("Would have been {}", next_year - y),
                _ => "Birthday".to_owned(),
            };
            push(
                EventKind::Birthday,
                (m, d),
                vec![*id],
                p.display_name(),
                detail,
            );
        }
        if dead && let Some((m, d, year)) = month_day(&p.death.date) {
            let next_year = next_occurrence(today, m, d).0;
            let detail = match year {
                Some(y) if next_year > y => format!("Died {} years ago", next_year - y),
                _ => "Died on this day".to_owned(),
            };
            push(
                EventKind::Remembrance,
                (m, d),
                vec![*id],
                p.display_name(),
                detail,
            );
        }
    }

    let alive = |id: &Id| tree.person(*id).is_some_and(|p| !p.is_deceased());
    for p in tree
        .partnerships
        .values()
        .filter(|p| !p.meta.deleted && p.current)
    {
        if !p.people.iter().all(alive) {
            continue;
        }
        let names: Vec<String> = p
            .people
            .iter()
            .filter_map(|id| tree.person(*id).map(Person::display_name))
            .collect();
        let title = names.join(" and ");
        let married = matches!(
            p.kind,
            Some(
                PartnershipKind::Married | PartnershipKind::Remarried | PartnershipKind::Reconciled
            )
        ) || !p.events.marriage.is_empty();
        let (event, kind) = if married && month_day(&p.events.marriage.date).is_some() {
            (&p.events.marriage, EventKind::Anniversary)
        } else {
            (&p.events.start, EventKind::Together)
        };
        if let Some((m, d, year)) = month_day(&event.date) {
            let next_year = next_occurrence(today, m, d).0;
            let detail = match (kind, year) {
                (EventKind::Anniversary, Some(y)) if next_year > y => {
                    format!("{} anniversary", ordinal(next_year - y))
                }
                (EventKind::Anniversary, _) => "Wedding anniversary".to_owned(),
                (_, Some(y)) if next_year > y => format!("Together {} years", next_year - y),
                _ => "Anniversary".to_owned(),
            };
            push(kind, (m, d), p.people.clone(), title, detail);
        }
    }

    events.sort_by(|a, b| (a.days_away, &a.title).cmp(&(b.days_away, &b.title)));
    events
}

pub const MONTH_NAMES: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::edit::{Clock, Editor, IdSource, Relative};
    use crate::model::Timestamp;

    fn family() -> (Editor, Id, Id, Id) {
        let (mut e, me) = Editor::new_tree(
            "T",
            IdSource::Sequential(0),
            Clock::Stepping(Timestamp::from_millis(0)),
        );
        let set = |e: &mut Editor, id: Id, name: &str, birth: &str| {
            let mut p = e.tree().people[&id].clone();
            p.name.given = name.into();
            p.birth.date = Some(birth.parse().unwrap());
            e.update_person(id, p).unwrap();
        };
        set(&mut e, me, "Ann", "1990-12-05");
        let wife = e
            .add_relative(me, Relative::Partner { current: true }, None)
            .unwrap();
        set(&mut e, wife, "Bea", "XXXX-02-29");
        let (pid, mut p) = e
            .tree()
            .partnership_between(me, wife)
            .map(|(id, p)| (id, p.clone()))
            .unwrap();
        p.kind = Some(PartnershipKind::Married);
        p.events.marriage.date = Some("2015-06-20".parse().unwrap());
        e.update_partnership(pid, p).unwrap();
        let gran = e.add_relative(me, Relative::Parent, None).unwrap();
        set(&mut e, gran, "Cy", "1930-01-10");
        let mut p = e.tree().people[&gran].clone();
        p.death.date = Some("2010-03-03".parse().unwrap());
        e.update_person(gran, p).unwrap();
        (e, me, wife, gran)
    }

    #[test]
    fn upcoming_events_in_order() {
        let (e, me, wife, _) = family();
        let ev = upcoming(e.tree(), (2026, 12, 1), CalendarOptions::default());
        type Row = (String, (i32, u8, u8), i64, String);
        let summary: Vec<Row> = ev
            .iter()
            .map(|e| (e.title.clone(), e.date, e.days_away, e.detail.clone()))
            .collect();
        assert_eq!(
            summary,
            [
                ("Ann".into(), (2026, 12, 5), 4, "Birthday · turns 36".into()),
                ("Bea".into(), (2027, 2, 28), 89, "Birthday".into()),
                (
                    "Ann and Bea".into(),
                    (2027, 6, 20),
                    201,
                    "12th anniversary".into()
                ),
            ]
        );
        assert_eq!(ev[2].people.len(), 2);
        assert!(ev[2].people.contains(&me) && ev[2].people.contains(&wife));
    }

    #[test]
    fn deceased_only_when_asked() {
        let (e, _, _, gran) = family();
        let opts = CalendarOptions {
            include_deceased: true,
        };
        let ev = upcoming(e.tree(), (2026, 12, 1), opts);
        let cy: Vec<(EventKind, String)> = ev
            .iter()
            .filter(|e| e.people == [gran])
            .map(|e| (e.kind, e.detail.clone()))
            .collect();
        assert_eq!(
            cy,
            [
                (EventKind::Birthday, "Would have been 97".into()),
                (EventKind::Remembrance, "Died 17 years ago".into()),
            ]
        );
    }

    #[test]
    fn today_counts_and_leap_years() {
        let (e, _, _, _) = family();
        let ev = upcoming(e.tree(), (2026, 12, 5), CalendarOptions::default());
        assert_eq!((ev[0].title.as_str(), ev[0].days_away), ("Ann", 0));
        let ev = upcoming(e.tree(), (2027, 12, 1), CalendarOptions::default());
        let bea = ev.iter().find(|e| e.title == "Bea").unwrap();
        assert_eq!(bea.date, (2028, 2, 29), "leap year");
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(day_number(2000, 3, 1) - day_number(2000, 2, 28), 2);
    }
}
