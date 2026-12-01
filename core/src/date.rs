//! Fuzzy genealogical dates, stored as a subset of EDTF. See `docs/format.md` ("Dates").

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// One calendar point where any part may be unknown.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DatePoint {
    /// Historical year: negative for BCE (`-27` is 27 BCE). There is no year 0.
    pub year: Option<i32>,
    pub month: Option<u8>,
    pub day: Option<u8>,
    pub approximate: bool,
    pub uncertain: bool,
}

/// A date as genealogists record it: exact, partial, approximate, before, after or between.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FuzzyDate {
    On(DatePoint),
    Before(DatePoint),
    After(DatePoint),
    Between(DatePoint, DatePoint),
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("invalid date {input:?}: {reason}")]
pub struct DateError {
    pub input: String,
    pub reason: &'static str,
}

impl DatePoint {
    pub fn ymd(year: i32, month: u8, day: u8) -> Self {
        Self {
            year: Some(year),
            month: Some(month),
            day: Some(day),
            ..Self::default()
        }
    }

    pub fn year(year: i32) -> Self {
        Self {
            year: Some(year),
            ..Self::default()
        }
    }

    fn is_empty(&self) -> bool {
        self.year.is_none() && self.month.is_none() && self.day.is_none()
    }

    /// `year × 10000 + month × 100 + day`, unknown parts as 0; `None` when the year is unknown.
    pub fn sort_key(&self) -> Option<i64> {
        let year = i64::from(self.year?);
        let sign = if year < 0 { -1 } else { 1 };
        let rest = i64::from(self.month.unwrap_or(0)) * 100 + i64::from(self.day.unwrap_or(0));
        Some(year * 10000 + sign * rest)
    }

    fn validate(&self, input: &str) -> Result<(), DateError> {
        let err = |reason| {
            Err(DateError {
                input: input.to_owned(),
                reason,
            })
        };
        if self.is_empty() {
            return err("no known part");
        }
        if self.year == Some(0) {
            return err("there is no year 0");
        }
        if let Some(m) = self.month
            && !(1..=12).contains(&m)
        {
            return err("month out of range");
        }
        if let Some(d) = self.day {
            let max = match self.month {
                Some(m) => days_in_month(self.year, m),
                None => 31,
            };
            if d == 0 || d > max {
                return err("day out of range");
            }
        }
        Ok(())
    }
}

fn days_in_month(year: Option<i32>, month: u8) -> u8 {
    match month {
        4 | 6 | 9 | 11 => 30,
        2 => match year {
            // Unknown year: allow 29 February. BCE leap years are not worth modelling.
            Some(y) if y > 0 && !(y % 4 == 0 && (y % 100 != 0 || y % 400 == 0)) => 28,
            _ => 29,
        },
        _ => 31,
    }
}

impl FuzzyDate {
    /// The point dates sort by: the date itself, or the first known end of a range.
    pub fn sort_point(&self) -> &DatePoint {
        match self {
            FuzzyDate::On(p) | FuzzyDate::Before(p) | FuzzyDate::After(p) => p,
            FuzzyDate::Between(a, b) => {
                if a.year.is_some() {
                    a
                } else {
                    b
                }
            }
        }
    }

    pub fn sort_key(&self) -> Option<i64> {
        self.sort_point().sort_key()
    }
}

// ---- EDTF text ------------------------------------------------------------------------------

impl fmt::Display for DatePoint {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.year {
            None => f.write_str("XXXX")?,
            Some(y) if y.unsigned_abs() > 9999 => {
                write!(f, "Y{}{}", if y < 0 { "-" } else { "" }, y.unsigned_abs())?
            }
            Some(y) if y < 0 => write!(f, "-{:04}", y.unsigned_abs())?,
            Some(y) => write!(f, "{y:04}")?,
        }
        match (self.month, self.day) {
            (None, None) => {}
            (Some(m), None) => write!(f, "-{m:02}")?,
            (None, Some(d)) => write!(f, "-XX-{d:02}")?,
            (Some(m), Some(d)) => write!(f, "-{m:02}-{d:02}")?,
        }
        match (self.approximate, self.uncertain) {
            (true, true) => f.write_str("%"),
            (true, false) => f.write_str("~"),
            (false, true) => f.write_str("?"),
            (false, false) => Ok(()),
        }
    }
}

impl fmt::Display for FuzzyDate {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            FuzzyDate::On(p) => write!(f, "{p}"),
            FuzzyDate::Before(p) => write!(f, "../{p}"),
            FuzzyDate::After(p) => write!(f, "{p}/.."),
            FuzzyDate::Between(a, b) => write!(f, "{a}/{b}"),
        }
    }
}

impl FromStr for DatePoint {
    type Err = DateError;

    fn from_str(input: &str) -> Result<Self, DateError> {
        let err = |reason| DateError {
            input: input.to_owned(),
            reason,
        };
        let mut s = input;
        let mut point = DatePoint::default();
        match s.chars().last() {
            Some('~') => point.approximate = true,
            Some('?') => point.uncertain = true,
            Some('%') => {
                point.approximate = true;
                point.uncertain = true;
            }
            _ => {}
        }
        if point.approximate || point.uncertain {
            s = &s[..s.len() - 1];
        }

        // Year: `XXXX`, `[-]YYYY` (exactly four digits) or `Y[-]digits` (more than four).
        let (year, rest) = if let Some(r) = s.strip_prefix("XXXX") {
            (None, r)
        } else if let Some(r) = s.strip_prefix('Y') {
            let neg = r.starts_with('-');
            let r = r.trim_start_matches('-');
            let len = r.find(|c: char| !c.is_ascii_digit()).unwrap_or(r.len());
            if len <= 4 {
                return Err(err("Y-years need more than four digits"));
            }
            let y: i32 = r[..len].parse().map_err(|_| err("year too large"))?;
            (Some(if neg { -y } else { y }), &r[len..])
        } else {
            let neg = s.starts_with('-');
            let r = s.trim_start_matches('-');
            let digits = r.get(..4).ok_or_else(|| err("year needs four digits"))?;
            if !digits.bytes().all(|b| b.is_ascii_digit()) {
                return Err(err("year needs four digits"));
            }
            let y: i32 = digits.parse().map_err(|_| err("bad year"))?;
            (Some(if neg { -y } else { y }), &r[4..])
        };
        point.year = year;

        let mut parts = rest.split('-');
        if parts.next() != Some("") {
            return Err(err("unexpected text after year"));
        }
        let parse2 = |p: &str| -> Result<Option<u8>, DateError> {
            match p {
                "XX" => Ok(None),
                p if p.len() == 2 && p.bytes().all(|b| b.is_ascii_digit()) => {
                    Ok(Some(p.parse().map_err(|_| err("bad number"))?))
                }
                _ => Err(err("month and day need two digits")),
            }
        };
        if let Some(m) = parts.next() {
            point.month = parse2(m)?;
            if let Some(d) = parts.next() {
                point.day =
                    Some(parse2(d)?.ok_or_else(|| err("unknown day is written by omitting it"))?);
            } else if point.month.is_none() {
                return Err(err("unknown month is written by omitting it"));
            }
        }
        if parts.next().is_some() {
            return Err(err("too many parts"));
        }
        point.validate(input)?;
        Ok(point)
    }
}

impl FromStr for FuzzyDate {
    type Err = DateError;

    fn from_str(s: &str) -> Result<Self, DateError> {
        if let Some(p) = s.strip_prefix("../") {
            return Ok(FuzzyDate::Before(p.parse()?));
        }
        if let Some(p) = s.strip_suffix("/..") {
            return Ok(FuzzyDate::After(p.parse()?));
        }
        if let Some((a, b)) = s.split_once('/') {
            return Ok(FuzzyDate::Between(a.parse()?, b.parse()?));
        }
        Ok(FuzzyDate::On(s.parse()?))
    }
}

impl Serialize for FuzzyDate {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for FuzzyDate {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        s.parse().map_err(serde::de::Error::custom)
    }
}

// ---- FamilyScript ---------------------------------------------------------------------------

impl FuzzyDate {
    /// Parses a FamilyScript date: `[B]YYYY..YMMDD`, zero-padded unknowns, an optional `~`, `>`
    /// (before) or `<` (after) suffix, or two dates joined by `-` for a range.
    pub fn from_familyscript(input: &str) -> Result<Self, DateError> {
        let err = |reason| DateError {
            input: input.to_owned(),
            reason,
        };
        let s = input.trim();
        if let Some((a, b)) = s.split_once('-') {
            let a = Self::from_familyscript(a)?;
            let b = Self::from_familyscript(b)?;
            return match (a, b) {
                (FuzzyDate::On(a), FuzzyDate::On(b)) => Ok(FuzzyDate::Between(a, b)),
                _ => Err(err("range ends cannot be before/after dates")),
            };
        }
        let (body, suffix) = match s.chars().last() {
            Some(c @ ('~' | '>' | '<')) => (&s[..s.len() - 1], Some(c)),
            _ => (s, None),
        };
        let (bce, digits) = match body.strip_prefix('B') {
            Some(d) => (true, d),
            None => (false, body),
        };
        if !(8..=13).contains(&digits.len()) || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(err("expected YYYYMMDD with a 4 to 9 digit year"));
        }
        let split = digits.len() - 4;
        let year: i32 = digits[..split].parse().map_err(|_| err("bad year"))?;
        let month: u8 = digits[split..split + 2]
            .parse()
            .map_err(|_| err("bad month"))?;
        let day: u8 = digits[split + 2..].parse().map_err(|_| err("bad day"))?;
        let point = DatePoint {
            year: (year != 0).then_some(if bce { -year } else { year }),
            month: (month != 0).then_some(month),
            day: (day != 0).then_some(day),
            approximate: suffix == Some('~'),
            uncertain: false,
        };
        point.validate(input)?;
        Ok(match suffix {
            Some('>') => FuzzyDate::Before(point),
            Some('<') => FuzzyDate::After(point),
            _ => FuzzyDate::On(point),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rt(s: &str) {
        let d: FuzzyDate = s.parse().unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(d.to_string(), s, "round trip");
    }

    #[test]
    fn edtf_round_trips() {
        for s in [
            "1968-07-14",
            "1968-07",
            "1968",
            "XXXX-11-06",
            "1968-XX-14",
            "1968~",
            "1968-07~",
            "1968?",
            "1968%",
            "../1968",
            "1968/..",
            "1960/1965-03",
            "-0027-03-30",
            "Y12345",
            "Y-12345",
            "2000-02-29",
        ] {
            rt(s);
        }
    }

    #[test]
    fn edtf_rejects_bad_dates() {
        for s in [
            "",
            "68",
            "1968-7",
            "1968-13",
            "1968-02-30",
            "1900-02-29",
            "0000",
            "XXXX",
            "1968-XX",
            "1968-07-XX",
            "Y123",
            "1968-07-14-01",
            "abcd",
            "1968x",
        ] {
            assert!(s.parse::<FuzzyDate>().is_err(), "{s:?} should be rejected");
        }
    }

    #[test]
    fn sort_keys() {
        let key = |s: &str| s.parse::<FuzzyDate>().unwrap().sort_key();
        assert_eq!(key("1968-07-14"), Some(19680714));
        assert_eq!(key("1953"), Some(19530000));
        assert_eq!(key("XXXX-11-06"), None);
        assert_eq!(key("../1968"), Some(19680000));
        assert!(key("-0027-03-30") < key("0001"));
        assert!(key("-0027") < key("-0026"));
    }

    #[test]
    fn familyscript_dates() {
        let fs = |s: &str| FuzzyDate::from_familyscript(s).unwrap().to_string();
        assert_eq!(fs("19680714"), "1968-07-14");
        assert_eq!(fs("19530000"), "1953");
        assert_eq!(fs("00001106"), "XXXX-11-06");
        assert_eq!(fs("19680014"), "1968-XX-14");
        assert_eq!(fs("B00270330"), "-0027-03-30");
        assert_eq!(fs("20050400~"), "2005-04~");
        assert_eq!(fs("19530000>"), "../1953");
        assert_eq!(fs("19530000<"), "1953/..");
        assert_eq!(fs("20030428-20040115"), "2003-04-28/2004-01-15");
        assert_eq!(fs("123450101"), "Y12345-01-01");
        for bad in ["", "1968", "00000000", "19681301", "1968071", "x19680714"] {
            assert!(FuzzyDate::from_familyscript(bad).is_err(), "{bad:?}");
        }
    }
}

// ---- Human-readable text (English) ----------------------------------------------------------

const MONTHS: [&str; 12] = [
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

fn month_from_word(word: &str) -> Option<u8> {
    let w = word.trim_end_matches('.').to_lowercase();
    if w.len() < 3 {
        return None;
    }
    MONTHS
        .iter()
        .position(|m| m.to_lowercase().starts_with(&w) || (w == "sept" && m.starts_with("Sep")))
        .map(|i| i as u8 + 1)
}

impl DatePoint {
    /// English text: "14 July 1968", "July 1968", "1968", "6 November", "44 BCE".
    pub fn to_human(&self) -> String {
        let year = self.year.map(|y| {
            if y < 0 {
                format!("{} BCE", -y)
            } else {
                y.to_string()
            }
        });
        let month = self.month.map(|m| MONTHS[m as usize - 1]);
        let mut parts: Vec<String> = Vec::new();
        match (self.day, month) {
            (Some(d), Some(m)) => parts.push(format!("{d} {m}")),
            (Some(d), None) => parts.push(format!("{d} (month unknown)")),
            (None, Some(m)) => parts.push(m.to_owned()),
            (None, None) => {}
        }
        if let Some(y) = year {
            parts.push(y);
        }
        let mut s = parts.join(" ");
        if self.approximate {
            s = format!("about {s}");
        }
        if self.uncertain {
            s.push('?');
        }
        s
    }

    /// Parses one date in common English forms. Day-first for numeric dates (`14/7/1968`).
    fn parse_human(input: &str) -> Option<DatePoint> {
        let mut s = input.trim().to_lowercase();
        let mut point = DatePoint::default();
        if let Some(rest) = s.strip_suffix('?') {
            point.uncertain = true;
            s = rest.trim().to_owned();
        }
        for prefix in [
            "about ", "abt. ", "abt ", "approx. ", "approx ", "circa ", "ca. ", "ca ", "c. ", "c ",
            "~",
        ] {
            if let Some(rest) = s.strip_prefix(prefix) {
                point.approximate = true;
                s = rest.trim().to_owned();
                break;
            }
        }
        if let Some(rest) = s.strip_suffix('~') {
            point.approximate = true;
            s = rest.trim().to_owned();
        }
        let mut bce = false;
        for suffix in [" bce", " bc", "bce", "bc"] {
            if let Some(rest) = s.strip_suffix(suffix) {
                bce = true;
                s = rest.trim().to_owned();
                break;
            }
        }
        if let Ok(edtf) = s.parse::<DatePoint>() {
            return Some(DatePoint {
                approximate: point.approximate || edtf.approximate,
                uncertain: point.uncertain || edtf.uncertain,
                year: edtf.year.map(|y| if bce { -y } else { y }),
                ..edtf
            });
        }

        let tokens: Vec<&str> = s
            .split(|c: char| c.is_whitespace() || c == ',' || c == '/' || c == '.' || c == '-')
            .filter(|t| !t.is_empty())
            .collect();
        let num = |t: &str| -> Option<u32> {
            t.trim_end_matches(|c: char| c.is_ascii_alphabetic())
                .parse()
                .ok()
                .filter(|_| t.chars().next().is_some_and(|c| c.is_ascii_digit()))
        };
        let (mut day, mut month, mut year) = (None, None, None);
        let mut numbers = Vec::new();
        for t in &tokens {
            if let Some(m) = month_from_word(t) {
                if month.is_some() {
                    return None;
                }
                month = Some(m);
            } else if *t == "of" || *t == "the" {
                continue;
            } else {
                numbers.push(num(t)?);
            }
        }
        match (month.is_some(), numbers.as_slice()) {
            (true, [y]) if *y > 31 => year = Some(*y),
            (true, [d]) => day = Some(*d),
            (true, [d, y]) if *d <= 31 => {
                day = Some(*d);
                year = Some(*y);
            }
            (true, []) => {}
            (false, [y]) => year = Some(*y),
            (false, [m, y]) if *m <= 12 => {
                month = Some(*m as u8);
                year = Some(*y);
            }
            (false, [d, m, y]) if *m <= 12 => {
                day = Some(*d);
                month = Some(*m as u8);
                year = Some(*y);
            }
            _ => return None,
        }
        point.day = day.map(|d| d as u8);
        point.month = month;
        point.year = match year {
            Some(y) => Some(
                i32::try_from(y)
                    .ok()?
                    .checked_mul(if bce { -1 } else { 1 })?,
            ),
            None => None,
        };
        point.validate(input).ok()?;
        Some(point)
    }
}

impl FuzzyDate {
    /// English text: "14 July 1968", "about 1920", "before 1953", "between 1960 and 1965".
    pub fn to_human(&self) -> String {
        match self {
            FuzzyDate::On(p) => p.to_human(),
            FuzzyDate::Before(p) => format!("before {}", p.to_human()),
            FuzzyDate::After(p) => format!("after {}", p.to_human()),
            FuzzyDate::Between(a, b) => format!("between {} and {}", a.to_human(), b.to_human()),
        }
    }

    /// Parses what someone types into a date field: EDTF, or English such as "14 Jul 1968",
    /// "July 14, 1968", "14/7/1968" (day first), "abt 1920", "before 1953", "after 1900",
    /// "between 1960 and 1965", "1960-1965", "6 November" (no year) or "44 BC".
    pub fn parse_human(input: &str) -> Option<FuzzyDate> {
        let s = input.trim();
        if s.is_empty() {
            return None;
        }
        if let Ok(d) = s.parse::<FuzzyDate>() {
            return Some(d);
        }
        let lower = s.to_lowercase();
        for prefix in ["before ", "bef. ", "bef "] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                return DatePoint::parse_human(rest).map(FuzzyDate::Before);
            }
        }
        for prefix in ["after ", "aft. ", "aft "] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                return DatePoint::parse_human(rest).map(FuzzyDate::After);
            }
        }
        for prefix in ["between ", "bet. ", "bet ", "from "] {
            if let Some(rest) = lower.strip_prefix(prefix) {
                for sep in [" and ", " to ", " - ", "-"] {
                    if let Some((a, b)) = rest.split_once(sep) {
                        return Some(FuzzyDate::Between(
                            DatePoint::parse_human(a)?,
                            DatePoint::parse_human(b)?,
                        ));
                    }
                }
            }
        }
        // "1960-1965" or "1960 to 1965": a range of two plain years.
        for sep in [" to ", "–", "-"] {
            if let Some((a, b)) = lower.split_once(sep)
                && [a, b].iter().all(|x| {
                    let x = x.trim();
                    x.len() >= 3 && x.bytes().all(|c| c.is_ascii_digit())
                })
            {
                return Some(FuzzyDate::Between(
                    DatePoint::parse_human(a)?,
                    DatePoint::parse_human(b)?,
                ));
            }
        }
        DatePoint::parse_human(&lower).map(FuzzyDate::On)
    }
}

#[cfg(test)]
mod human_tests {
    use super::*;

    #[test]
    fn parses_what_people_type() {
        let p = |s: &str| FuzzyDate::parse_human(s).map(|d| d.to_string());
        for (input, want) in [
            ("14 Jul 1968", "1968-07-14"),
            ("14 july 1968", "1968-07-14"),
            ("July 14, 1968", "1968-07-14"),
            ("14th July 1968", "1968-07-14"),
            ("14/7/1968", "1968-07-14"),
            ("14.07.1968", "1968-07-14"),
            ("7/1968", "1968-07"),
            ("July 1968", "1968-07"),
            ("sept 1968", "1968-09"),
            ("1968", "1968"),
            ("1968-07-14", "1968-07-14"),
            ("6 November", "XXXX-11-06"),
            ("Nov 6", "XXXX-11-06"),
            ("abt 1920", "1920~"),
            ("about July 1920", "1920-07~"),
            ("c. 1920", "1920~"),
            ("circa 1920", "1920~"),
            ("1920?", "1920?"),
            ("before 1953", "../1953"),
            ("bef. 1953", "../1953"),
            ("after 1 Jan 1900", "1900-01-01/.."),
            ("between 1960 and 1965", "1960/1965"),
            ("1960-1965", "1960/1965"),
            ("1960 to 1965", "1960/1965"),
            ("44 BC", "-0044"),
            ("15 March 44 BCE", "-0044-03-15"),
        ] {
            assert_eq!(p(input).as_deref(), Some(want), "{input:?}");
        }
        for bad in [
            "",
            "yesterday",
            "31 Feb 1968",
            "14 13 1968",
            "July August 1968",
            "x1968",
        ] {
            assert_eq!(p(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn human_text() {
        let h = |s: &str| s.parse::<FuzzyDate>().unwrap().to_human();
        assert_eq!(h("1968-07-14"), "14 July 1968");
        assert_eq!(h("1968-07"), "July 1968");
        assert_eq!(h("XXXX-11-06"), "6 November");
        assert_eq!(h("1920~"), "about 1920");
        assert_eq!(h("../1953"), "before 1953");
        assert_eq!(h("1960/1965-03"), "between 1960 and March 1965");
        assert_eq!(h("-0044-03-15"), "15 March 44 BCE");
        assert_eq!(h("1920?"), "1920?");
    }

    #[test]
    fn human_round_trips() {
        for s in [
            "1968-07-14",
            "1968-07",
            "XXXX-11-06",
            "1920~",
            "../1953",
            "1953/..",
            "1960/1965",
            "-0044-03-15",
            "1920?",
        ] {
            let d: FuzzyDate = s.parse().unwrap();
            assert_eq!(FuzzyDate::parse_human(&d.to_human()), Some(d), "{s}");
        }
    }
}
