//! Какие версии другого мода подходят. У Forge и NeoForge диапазоны записаны как в Maven (`[1.2,2)`), у Fabric — как в SemVer
//! (`>=1.2 <2`). Чего не поняли, то считаем подходящим: лучше не заметить спор модов, чем выдумать его.

use std::cmp::Ordering;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Range {
    Any,
    Maven(String),
    /// Подходит любое из условий.
    Fabric(Vec<String>),
}

impl Range {
    /// `None` — сравнить не удалось.
    pub fn allows(&self, version: Option<&str>) -> Option<bool> {
        match self {
            Self::Any => Some(true),
            Self::Maven(range) => maven(range, version?),
            Self::Fabric(any) => {
                let results: Vec<_> = any.iter().map(|all| fabric(all, version)).collect();
                if results.contains(&Some(true)) {
                    Some(true)
                } else if results.contains(&None) {
                    None
                } else {
                    Some(false)
                }
            }
        }
    }
}

// ---- Forge и NeoForge ----

fn maven(range: &str, version: &str) -> Option<bool> {
    let mut rest = range.trim();
    // Версия без скобок — только пожелание.
    if !rest.starts_with(['[', '(']) {
        return Some(true);
    }
    while !rest.is_empty() {
        let end = rest.find([']', ')'])?;
        let (from_included, to_included) = (rest.starts_with('['), rest[end..].starts_with(']'));
        let inside = rest.get(1..end)?;
        let (from, to) = inside.split_once(',').unwrap_or((inside, inside));
        let fits = |edge: &str, included: bool, wanted: Ordering| {
            let order = compare_maven(version, edge.trim());
            edge.trim().is_empty() || order == wanted || (included && order == Ordering::Equal)
        };
        if fits(from, from_included, Ordering::Greater) && fits(to, to_included, Ordering::Less) {
            return Some(true);
        }
        rest = rest[end + 1..].trim_start_matches([',', ' ']);
        if !rest.is_empty() && !rest.starts_with(['[', '(']) {
            return None;
        }
    }
    Some(false)
}

#[derive(Debug, PartialEq, Eq)]
enum Part {
    Text(String),
    Number(u64),
    /// Число после дефиса: `1.21-2` старше, чем `1.21`, но младше, чем `1.21.1`.
    Dashed(u64),
}

fn parts(version: &str) -> Vec<Part> {
    let mut parts = Vec::new();
    for (at, piece) in version.to_lowercase().split('-').enumerate() {
        let mut dashed = at > 0;
        let mut rest = piece;
        while let Some(first) = rest.chars().next() {
            if first == '.' {
                rest = &rest[1..];
                continue;
            }
            let digits = first.is_ascii_digit();
            let end = rest.find(|c: char| c == '.' || c.is_ascii_digit() != digits).unwrap_or(rest.len());
            let (part, tail) = rest.split_at(end);
            let part = match part.parse() {
                Ok(number) if dashed => Part::Dashed(number),
                Ok(number) => Part::Number(number),
                Err(_) => Part::Text(part.to_string()),
            };
            if !matches!(part, Part::Number(_)) {
                drop_zeros(&mut parts);
            }
            parts.push(part);
            (dashed, rest) = (false, tail);
        }
    }
    drop_zeros(&mut parts);
    parts
}

/// `1.0` и `1` — одна и та же версия.
fn drop_zeros(parts: &mut Vec<Part>) {
    while parts.last() == Some(&Part::Number(0)) {
        parts.pop();
    }
}

/// Порядок Maven: `alpha < beta < milestone < rc < snapshot < выпуск < sp < остальные слова < числа`.
fn compare_maven(a: &str, b: &str) -> Ordering {
    fn rank(part: Option<&Part>) -> (u8, u64, &str) {
        const WORDS: [&str; 7] = ["alpha", "beta", "milestone", "rc", "snapshot", "", "sp"];
        match part {
            None => (5, 0, ""),
            Some(Part::Dashed(number)) => (8, *number, ""),
            Some(Part::Number(number)) => (9, *number, ""),
            Some(Part::Text(text)) => {
                let word = match text.as_str() {
                    "a" => "alpha",
                    "b" => "beta",
                    "m" => "milestone",
                    "cr" => "rc",
                    "ga" | "final" | "release" => "",
                    other => other,
                };
                WORDS.iter().position(|known| *known == word).map_or((7, 0, word), |at| (at as u8, 0, ""))
            }
        }
    }
    let (a, b) = (parts(a), parts(b));
    let orders = (0..a.len().max(b.len())).map(|at| rank(a.get(at)).cmp(&rank(b.get(at))));
    orders.into_iter().find(|order| order.is_ne()).unwrap_or(Ordering::Equal)
}

// ---- Fabric ----

struct SemVer {
    numbers: Vec<u64>,
    /// `None` — выпуск, `Some("")` — самая ранняя из пробных (`1.2-`).
    trial: Option<String>,
}

/// Второе — сколько чисел стоит перед `x`: `1.2.x` → 2.
fn semver(text: &str) -> Option<(SemVer, Option<usize>)> {
    let text = text.split('+').next().unwrap_or_default();
    let (core, trial) = text.split_once('-').map_or((text, None), |(core, trial)| (core, Some(trial.to_string())));
    let (mut numbers, mut wild) = (Vec::new(), None);
    for part in core.split('.') {
        if matches!(part, "x" | "X" | "*") {
            wild = wild.or(Some(numbers.len()));
        } else if wild.is_some() {
            return None;
        } else {
            numbers.push(part.parse().ok()?);
        }
    }
    Some((SemVer { numbers, trial }, wild))
}

impl SemVer {
    fn number(&self, at: usize) -> u64 {
        self.numbers.get(at).copied().unwrap_or(0)
    }

    fn same(&self, other: &Self, count: usize) -> bool {
        (0..count).all(|at| self.number(at) == other.number(at))
    }

    fn compare(&self, other: &Self) -> Ordering {
        let count = self.numbers.len().max(other.numbers.len());
        let numbers = (0..count).map(|at| self.number(at).cmp(&other.number(at))).find(|order| order.is_ne());
        numbers.unwrap_or_else(|| match (&self.trial, &other.trial) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            (Some(_), None) => Ordering::Less,
            (Some(a), Some(b)) => compare_trials(a, b),
        })
    }
}

fn compare_trials(a: &str, b: &str) -> Ordering {
    let split = |text: &str| -> Vec<String> { text.split('.').filter(|part| !part.is_empty()).map(str::to_string).collect() };
    let (a, b) = (split(a), split(b));
    let one = |(a, b): (&String, &String)| match (a.parse::<u64>(), b.parse::<u64>()) {
        (Ok(a), Ok(b)) => a.cmp(&b),
        (Ok(_), Err(_)) => Ordering::Less,
        (Err(_), Ok(_)) => Ordering::Greater,
        _ => a.cmp(b),
    };
    a.iter().zip(&b).map(one).find(|order| order.is_ne()).unwrap_or(a.len().cmp(&b.len()))
}

fn fabric(all: &str, version: Option<&str>) -> Option<bool> {
    let mut fits = true;
    for condition in all.split_whitespace().filter(|condition| *condition != "*") {
        let sign = [">=", "<=", ">", "<", "=", "~", "^"].into_iter().find(|sign| condition.starts_with(sign)).unwrap_or_default();
        let ((version, _), (edge, wild)) = (semver(version?)?, semver(&condition[sign.len()..])?);
        let order = version.compare(&edge);
        fits &= match (sign, wild) {
            ("" | "=", Some(count)) => version.same(&edge, count),
            (_, Some(_)) => return None,
            (">=", _) => order.is_ge(),
            ("<=", _) => order.is_le(),
            (">", _) => order.is_gt(),
            ("<", _) => order.is_lt(),
            ("~", _) => order.is_ge() && version.same(&edge, 2),
            ("^", _) => order.is_ge() && version.same(&edge, 1),
            _ => order.is_eq(),
        };
    }
    Some(fits)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven_ranges() {
        for (range, version, fits) in [
            ("[0.8.15+mc1.21.1]", "0.8.13+mc1.21.1", false),
            ("[0.8.15+mc1.21.1]", "0.8.15+mc1.21.1", true),
            ("[0.8.12,)", "0.8.13+mc1.21.1", true),
            ("(,1.8.13)", "1.8.14-beta.1+mc1.21.1", false),
            ("(1.6.15,)", "1.8.0", true),
            ("(1.6.15,)", "1.6.15", false),
            ("[1,2)", "1.10", true),
            ("[1.0,2)", "2.0", false),
            ("[2,)", "2.0-beta", false),
            ("[1],[3,4]", "3.5", true),
            ("[1],[3,4]", "2", false),
            ("[0,)", "0.0NONE", true),
            ("[0.0.0-NOT-COMPATIBLE]", "1.2", false),
            ("[1.0,)", "1.0.0", true),
            ("[1.21-2.4.11,)", "1.21.1-2.6.22", true),
            ("[1.21-2.4.11,)", "1.21-2.3", false),
            ("[1.0.5,)", "1.0.10", true),
            ("[1,1.0.1)", "1.0.0-3", true),
            ("1.5", "1.0", true),
            ("", "1.0", true),
        ] {
            assert_eq!(maven(range, version), Some(fits), "{range} {version}");
        }
        assert_eq!((maven("[1,2", "1"), Range::Maven("[1,)".into()).allows(None)), (None, None));
    }

    #[test]
    fn fabric_ranges() {
        for (range, version, fits) in [
            ("0.8.x", "0.8.15+mc1.21.1", true),
            ("0.8.x", "0.9.0", false),
            ("=0.8.15+mc1.21.1", "0.8.13+mc1.21.1", false),
            ("0.9.4+mc26.4", "0.9.4+mc26.4", true),
            (">=0.9.3-", "0.9.3-beta.1", true),
            ("<=1.3.2", "1.3.3", false),
            (">=1.2 <2", "1.10.0", true),
            (">=1.2 <2", "2.0.0", false),
            ("<2", "2.0.0-rc.1", true),
            (">1.0.0-beta.2", "1.0.0-beta.10", true),
            ("~1.2.3", "1.2.9", true),
            ("~1.2.3", "1.3.0", false),
            ("^1.2.3", "1.9.0", true),
            ("^1.2.3", "2.0.0", false),
            ("*", "что угодно", true),
        ] {
            assert_eq!(fabric(range, Some(version)), Some(fits), "{range} {version}");
        }
        let any = Range::Fabric(vec!["1.x".into(), "3.x".into()]);
        assert_eq!((any.allows(Some("3.1")), any.allows(Some("2.1")), any.allows(Some("v3")), any.allows(None)), (Some(true), Some(false), None, None));
    }
}
