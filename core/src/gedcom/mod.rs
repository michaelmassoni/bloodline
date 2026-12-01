//! GEDCOM 5.5.1 and 7.0: reading lines into a node tree, dates, import and export.
//! The mapping is described in `docs/format.md` ("Mapping to and from GEDCOM").

pub mod export;
pub mod import;

use crate::date::{DatePoint, FuzzyDate};

/// One GEDCOM structure: `level [@xref@] TAG [value]` and its substructures.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Node {
    pub xref: Option<String>,
    pub tag: String,
    pub value: String,
    pub children: Vec<Node>,
}

impl Node {
    pub fn new(tag: &str, value: impl Into<String>) -> Self {
        Self {
            xref: None,
            tag: tag.to_owned(),
            value: value.into(),
            children: Vec::new(),
        }
    }

    pub fn child(&self, tag: &str) -> Option<&Node> {
        self.children.iter().find(|c| c.tag == tag)
    }

    pub fn children_with<'a>(&'a self, tag: &'a str) -> impl Iterator<Item = &'a Node> + 'a {
        self.children.iter().filter(move |c| c.tag == tag)
    }

    /// The value of the first child with `tag`, or "".
    pub fn value_of(&self, tag: &str) -> &str {
        self.child(tag).map_or("", |c| c.value.as_str())
    }

    /// The xref a pointer value refers to (`@I1@` → `I1`).
    pub fn pointer(&self) -> Option<&str> {
        let v = self.value.trim();
        (v.len() > 2 && v.starts_with('@') && v.ends_with('@') && !v.starts_with("@#"))
            .then(|| &v[1..v.len() - 1])
    }
}

/// Decodes a GEDCOM file's bytes: UTF-8 (with or without a BOM), or Latin-1 as a fallback for
/// old ANSEL/ANSI files (accented letters may then be wrong; the user is warned).
pub fn decode(bytes: &[u8]) -> (String, bool) {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    match std::str::from_utf8(bytes) {
        Ok(s) => (s.to_owned(), true),
        Err(_) => (bytes.iter().map(|&b| char::from(b)).collect(), false),
    }
}

/// Parses GEDCOM text into level-0 records. CONT and CONC are folded into their parent's value.
/// Malformed lines are skipped and counted.
pub fn parse(text: &str) -> (Vec<Node>, usize) {
    let mut roots: Vec<Node> = Vec::new();
    // The path of open nodes, as (level, node); closed into their parents as levels drop.
    let mut stack: Vec<(usize, Node)> = Vec::new();
    let mut skipped = 0;

    fn close_to(stack: &mut Vec<(usize, Node)>, roots: &mut Vec<Node>, level: usize) {
        while stack.last().is_some_and(|(l, _)| *l >= level) {
            let (_, node) = stack.pop().expect("non-empty");
            match stack.last_mut() {
                Some((_, parent)) => parent.children.push(node),
                None => roots.push(node),
            }
        }
    }

    for raw in text.lines() {
        let line = raw.trim_start().trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            continue;
        }
        let mut parts = line.splitn(2, ' ');
        let Some(level) = parts.next().and_then(|l| l.parse::<usize>().ok()) else {
            skipped += 1;
            continue;
        };
        let rest = parts.next().unwrap_or("");
        let (xref, rest) = if rest.starts_with('@') && !rest.starts_with("@#") {
            match rest[1..].find('@') {
                Some(end) => (
                    Some(rest[1..end + 1].to_owned()),
                    rest[end + 2..].trim_start(),
                ),
                None => (None, rest),
            }
        } else {
            (None, rest)
        };
        let (tag, value) = match rest.split_once(' ') {
            Some((t, v)) => (t, v),
            None => (rest, ""),
        };
        if tag.is_empty() {
            skipped += 1;
            continue;
        }
        // A leading "@@" escapes a literal "@".
        let value = value
            .strip_prefix("@@")
            .map_or(value.to_owned(), |v| format!("@{v}"));
        if tag == "CONT" || tag == "CONC" {
            if let Some((l, parent)) = stack.last_mut()
                && *l + 1 == level
            {
                if tag == "CONT" {
                    parent.value.push('\n');
                }
                parent.value.push_str(&value);
            } else {
                skipped += 1;
            }
            continue;
        }
        close_to(&mut stack, &mut roots, level);
        if level != stack.len() {
            skipped += 1; // a level that skips one: attach it to the nearest open node anyway
        }
        stack.push((
            level,
            Node {
                xref,
                tag: tag.to_owned(),
                value,
                children: Vec::new(),
            },
        ));
    }
    close_to(&mut stack, &mut roots, 0);
    (roots, skipped)
}

/// Which GEDCOM version to write.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Version {
    V551,
    V7,
}

/// Writes nodes as GEDCOM lines (CRLF-free, "\n"). Multi-line values use CONT; in 5.5.1,
/// lines longer than 248 characters are split with CONC.
pub fn write(nodes: &[Node], version: Version) -> String {
    fn emit(out: &mut String, node: &Node, level: usize, version: Version) {
        let mut lines = node.value.split('\n');
        let first = lines.next().unwrap_or("");
        let escape = |s: &str| {
            if s.starts_with('@') && node.pointer().is_none() {
                format!("@{s}")
            } else {
                s.to_owned()
            }
        };
        let head = match &node.xref {
            Some(x) => format!("{level} @{x}@ {}", node.tag),
            None => format!("{level} {}", node.tag),
        };
        let push = |out: &mut String, prefix: &str, text: &str| {
            let text = escape(text);
            if version == Version::V551 && text.chars().count() > 248 {
                let chars: Vec<char> = text.chars().collect();
                let mut chunks = chars.chunks(240);
                let first: String = chunks.next().unwrap_or_default().iter().collect();
                out.push_str(&format!("{prefix} {first}\n"));
                for c in chunks {
                    let s: String = c.iter().collect();
                    out.push_str(&format!("{} CONC {s}\n", level + 1));
                }
            } else if text.is_empty() {
                out.push_str(&format!("{prefix}\n"));
            } else {
                out.push_str(&format!("{prefix} {text}\n"));
            }
        };
        push(out, &head, first);
        for more in lines {
            push(out, &format!("{} CONT", level + 1), more);
        }
        for c in &node.children {
            emit(out, c, level + 1, version);
        }
    }
    let mut out = String::new();
    for n in nodes {
        emit(&mut out, n, 0, version);
    }
    out
}

// ---- Dates ----------------------------------------------------------------------------------

const MONTHS: [&str; 12] = [
    "JAN", "FEB", "MAR", "APR", "MAY", "JUN", "JUL", "AUG", "SEP", "OCT", "NOV", "DEC",
];

fn parse_point(s: &str) -> Option<DatePoint> {
    let mut words: Vec<&str> = s.split_whitespace().collect();
    let mut bce = false;
    if let Some(last) = words.last()
        && matches!(
            last.to_uppercase().as_str(),
            "BCE" | "B.C." | "BC" | "(B.C.)"
        )
    {
        bce = true;
        words.pop();
    }
    let mut point = DatePoint::default();
    let year_word = words.pop()?;
    // Dual years such as 1648/49 keep the first year.
    let year: i32 = year_word.split('/').next()?.parse().ok()?;
    point.year = Some(if bce { -year } else { year });
    if let Some(m) = words.pop() {
        point.month = Some(MONTHS.iter().position(|x| x.eq_ignore_ascii_case(m))? as u8 + 1);
        if let Some(d) = words.pop() {
            point.day = Some(d.parse().ok()?);
        }
    }
    if !words.is_empty() || point.year == Some(0) {
        return None;
    }
    // Reuse the EDTF validation for day ranges.
    point.to_string().parse::<DatePoint>().ok()
}

/// Converts a GEDCOM date value. Returns the date (if it can be represented) and any phrase.
pub fn parse_date(value: &str) -> (Option<FuzzyDate>, String) {
    let mut s = value.trim().to_owned();
    let mut phrase = String::new();
    if let Some(open) = s.find('(') {
        phrase = s[open + 1..].trim_end_matches(')').trim().to_owned();
        s = s[..open].trim().to_owned();
    }
    if s.is_empty() {
        return (None, phrase);
    }
    if let Some(rest) = s.strip_prefix("@#DGREGORIAN@") {
        s = rest.trim().to_owned();
    } else if s.starts_with("@#")
        || s.starts_with("JULIAN")
        || s.starts_with("HEBREW")
        || s.starts_with("FRENCH_R")
    {
        // Other calendars are kept as text.
        return (None, value.trim().to_owned());
    }
    if let Some(rest) = s.strip_prefix("GREGORIAN ") {
        s = rest.trim().to_owned();
    }
    let upper = s.to_uppercase();
    let words: Vec<&str> = upper.split_whitespace().collect();
    let joined = |w: &[&str]| w.join(" ");
    let approx = |p: Option<DatePoint>| {
        p.map(|mut p| {
            p.approximate = true;
            p
        })
    };
    let date = match words.first().copied() {
        Some("ABT" | "CAL" | "EST" | "ABOUT") => {
            approx(parse_point(&joined(&words[1..]))).map(FuzzyDate::On)
        }
        Some("INT") => parse_point(&joined(&words[1..])).map(FuzzyDate::On),
        Some("BEF") => parse_point(&joined(&words[1..])).map(FuzzyDate::Before),
        Some("AFT") => parse_point(&joined(&words[1..])).map(FuzzyDate::After),
        Some("BET") => words.iter().position(|w| *w == "AND").and_then(|i| {
            Some(FuzzyDate::Between(
                parse_point(&joined(&words[1..i]))?,
                parse_point(&joined(&words[i + 1..]))?,
            ))
        }),
        Some("FROM") => match words.iter().position(|w| *w == "TO") {
            Some(i) => parse_point(&joined(&words[1..i]))
                .zip(parse_point(&joined(&words[i + 1..])))
                .map(|(a, b)| FuzzyDate::Between(a, b)),
            None => parse_point(&joined(&words[1..])).map(FuzzyDate::After),
        },
        Some("TO") => parse_point(&joined(&words[1..])).map(FuzzyDate::Before),
        _ => parse_point(&upper).map(FuzzyDate::On),
    };
    match date {
        Some(d) => (Some(d), phrase),
        None if phrase.is_empty() => (None, value.trim().to_owned()),
        None => (None, phrase),
    }
}

fn write_point(p: &DatePoint, version: Version) -> Option<String> {
    let year = p.year?;
    if p.day.is_some() && p.month.is_none() {
        return None;
    }
    let mut parts = Vec::new();
    if let Some(d) = p.day {
        parts.push(d.to_string());
    }
    if let Some(m) = p.month {
        parts.push(MONTHS[m as usize - 1].to_owned());
    }
    if year < 0 {
        parts.push(format!("{}", -year));
        parts.push(
            if version == Version::V7 {
                "BCE"
            } else {
                "B.C."
            }
            .to_owned(),
        );
    } else {
        parts.push(year.to_string());
    }
    Some(parts.join(" "))
}

/// Writes a date as a GEDCOM date value. Returns the DATE value and, for dates GEDCOM can't
/// express (a birthday with no year), a phrase.
pub fn write_date(date: &FuzzyDate, version: Version) -> (String, Option<String>) {
    let point = |p: &DatePoint| write_point(p, version);
    let value = match date {
        FuzzyDate::On(p) => point(p).map(|s| if p.approximate { format!("ABT {s}") } else { s }),
        FuzzyDate::Before(p) => point(p).map(|s| format!("BEF {s}")),
        FuzzyDate::After(p) => point(p).map(|s| format!("AFT {s}")),
        FuzzyDate::Between(a, b) => match (point(a), point(b)) {
            (Some(a), Some(b)) => Some(format!("BET {a} AND {b}")),
            _ => None,
        },
    };
    match value {
        Some(v) => (v, None),
        None => (String::new(), Some(date.to_human())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lines_with_cont_and_conc() {
        let text = "0 HEAD\n1 GEDC\n2 VERS 5.5.1\n0 @I1@ INDI\n1 NAME Ann /Lee/\n1 NOTE First\n2 CONT second\n2 CONC  line\n1 EMAIL a@@b.c\n0 TRLR\n";
        let (roots, skipped) = parse(text);
        assert_eq!(skipped, 0);
        assert_eq!(roots.len(), 3);
        let indi = &roots[1];
        assert_eq!(indi.xref.as_deref(), Some("I1"));
        assert_eq!(indi.value_of("NAME"), "Ann /Lee/");
        assert_eq!(indi.value_of("NOTE"), "First\nsecond line");
        assert_eq!(roots[0].child("GEDC").unwrap().value_of("VERS"), "5.5.1");
    }

    #[test]
    fn writes_and_reparses() {
        let mut indi = Node::new("INDI", "");
        indi.xref = Some("I1".into());
        indi.children
            .push(Node::new("NOTE", format!("{}\nsecond", "x".repeat(600))));
        for v in [Version::V551, Version::V7] {
            let text = write(std::slice::from_ref(&indi), v);
            let (roots, _) = parse(&text);
            assert_eq!(roots[0], indi);
            assert_eq!(text.contains("CONC"), v == Version::V551);
        }
    }

    #[test]
    fn dates() {
        let d = |s: &str| {
            let (d, p) = parse_date(s);
            (d.map(|d| d.to_string()), p)
        };
        assert_eq!(d("3 NOV 1998"), (Some("1998-11-03".into()), "".into()));
        assert_eq!(d("AUG 1950"), (Some("1950-08".into()), "".into()));
        assert_eq!(d("1950"), (Some("1950".into()), "".into()));
        assert_eq!(d("ABT 1920"), (Some("1920~".into()), "".into()));
        assert_eq!(d("EST 1920"), (Some("1920~".into()), "".into()));
        assert_eq!(d("BEF 1953"), (Some("../1953".into()), "".into()));
        assert_eq!(
            d("AFT 1 JAN 1900"),
            (Some("1900-01-01/..".into()), "".into())
        );
        assert_eq!(
            d("BET 1960 AND MAR 1965"),
            (Some("1960/1965-03".into()), "".into())
        );
        assert_eq!(
            d("FROM 1960 TO 1965"),
            (Some("1960/1965".into()), "".into())
        );
        assert_eq!(d("44 BCE"), (Some("-0044".into()), "".into()));
        assert_eq!(d("15 MAR 44 B.C."), (Some("-0044-03-15".into()), "".into()));
        assert_eq!(d("1648/49"), (Some("1648".into()), "".into()));
        assert_eq!(
            d("INT 1900 (about the turn of the century)"),
            (Some("1900".into()), "about the turn of the century".into())
        );
        assert_eq!(d("(Easter)"), (None, "Easter".into()));
        assert_eq!(
            d("@#DJULIAN@ 1 JAN 1700"),
            (None, "@#DJULIAN@ 1 JAN 1700".into())
        );
        assert_eq!(d("sometime"), (None, "sometime".into()));
    }

    #[test]
    fn date_round_trips() {
        for s in [
            "1998-11-03",
            "1950-08",
            "1950",
            "1920~",
            "../1953",
            "1900-01-01/..",
            "1960/1965-03",
            "-0044-03-15",
        ] {
            let f: FuzzyDate = s.parse().unwrap();
            for v in [Version::V551, Version::V7] {
                let (value, phrase) = write_date(&f, v);
                assert_eq!(phrase, None);
                assert_eq!(parse_date(&value).0, Some(f), "{s} via {value}");
            }
        }
        let birthday: FuzzyDate = "XXXX-11-06".parse().unwrap();
        assert_eq!(
            write_date(&birthday, Version::V7),
            (String::new(), Some("6 November".into()))
        );
    }
}
