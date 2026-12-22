//! Правила совместимости (`rules`) из манифестов.
//!
//! Семантика Mojang: правила проходятся по порядку, побеждает ПОСЛЕДНЕЕ подошедшее;
//! если правила есть, но ни одно не подошло — запрещено; если правил нет — разрешено.

use std::cmp::Ordering;
use std::collections::{HashMap, HashSet};

use regex::Regex;
use serde::Deserialize;

use crate::platform::Platform;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Allow,
    Disallow,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Rule {
    pub action: RuleAction,
    pub os: Option<OsRule>,
    /// `{"has_custom_resolution": true}`. Хранится картой, а не структурой с полями:
    /// если Mojang добавит новую feature, мы её не потеряем (неизвестная = «выключена»).
    #[serde(default)]
    pub features: HashMap<String, bool>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OsRule {
    pub name: Option<String>,
    pub arch: Option<String>,
    /// Старый формат: регулярное выражение (`"^10\\."`).
    pub version: Option<String>,
    /// Новый формат: диапазон `[min, max)`.
    pub version_range: Option<VersionRange>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct VersionRange {
    pub min: Option<String>,
    pub max: Option<String>,
}

/// В каком окружении проверяем правила.
pub struct RuleContext<'a> {
    pub platform: &'a Platform,
    /// Включённые features (`has_custom_resolution`, `is_demo_user`, ...).
    pub features: &'a HashSet<String>,
}

/// Подходит ли набор правил. Прямой наследник `is_compatible` из прототипа.
pub fn rules_allow(rules: &[Rule], ctx: &RuleContext) -> bool {
    if rules.is_empty() {
        return true;
    }
    let mut allowed = false;
    for rule in rules {
        if rule.matches(ctx) {
            allowed = rule.action == RuleAction::Allow;
        }
    }
    allowed
}

impl Rule {
    pub fn matches(&self, ctx: &RuleContext) -> bool {
        let os_ok = self.os.as_ref().is_none_or(|os| os.matches(ctx.platform));
        let features_ok = self
            .features
            .iter()
            .all(|(name, required)| ctx.features.contains(name) == *required);
        os_ok && features_ok
    }
}

impl OsRule {
    pub fn matches(&self, platform: &Platform) -> bool {
        if self.name.as_ref().is_some_and(|name| *name != platform.os) {
            return false;
        }
        if self.arch.as_ref().is_some_and(|arch| *arch != platform.arch) {
            return false;
        }
        if let Some(pattern) = &self.version {
            let Some(current) = platform.os_version.as_deref() else {
                return false;
            };
            match Regex::new(pattern) {
                Ok(re) if re.is_match(current) => {}
                Ok(_) => return false,
                Err(err) => {
                    tracing::warn!(%pattern, %err, "invalid os.version regex in rule, treating as non-matching");
                    return false;
                }
            }
        }
        if let Some(range) = &self.version_range {
            if !range.contains(platform.os_version.as_deref()) {
                return false;
            }
        }
        true
    }
}

impl VersionRange {
    /// `min <= current < max`. Если версию ОС определить не удалось, диапазон не подходит.
    pub fn contains(&self, current: Option<&str>) -> bool {
        if self.min.is_none() && self.max.is_none() {
            return true;
        }
        let Some(current) = current else {
            return false;
        };
        if let Some(min) = self.min.as_deref() {
            match compare_versions(current, min) {
                Some(Ordering::Less) | None => return false,
                _ => {}
            }
        }
        if let Some(max) = self.max.as_deref() {
            match compare_versions(current, max) {
                Some(Ordering::Less) => {}
                _ => return false,
            }
        }
        true
    }
}

fn parse_version(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|part| part.parse::<u32>().ok()).collect()
}

fn compare_versions(left: &str, right: &str) -> Option<Ordering> {
    let left = parse_version(left)?;
    let right = parse_version(right)?;
    for i in 0..left.len().max(right.len()) {
        let l = left.get(i).copied().unwrap_or(0);
        let r = right.get(i).copied().unwrap_or(0);
        match l.cmp(&r) {
            Ordering::Equal => continue,
            other => return Some(other),
        }
    }
    Some(Ordering::Equal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rules(json: &str) -> Vec<Rule> {
        serde_json::from_str(json).unwrap()
    }

    fn windows10() -> Platform {
        Platform::new("windows", "x86_64", Some("10.0.19045".into()))
    }

    fn check(json: &str, platform: &Platform, features: &[&str]) -> bool {
        let features: HashSet<String> = features.iter().map(|s| s.to_string()).collect();
        rules_allow(&rules(json), &RuleContext { platform, features: &features })
    }

    #[test]
    fn empty_rules_allow() {
        assert!(check("[]", &windows10(), &[]));
    }

    #[test]
    fn allow_for_one_os_only() {
        let r = r#"[{"action":"allow","os":{"name":"osx"}}]"#;
        assert!(!check(r, &windows10(), &[]));
        assert!(check(r, &Platform::new("osx", "arm64", None), &[]));
    }

    #[test]
    fn last_matching_rule_wins() {
        let r = r#"[{"action":"allow"},{"action":"disallow","os":{"name":"osx"}}]"#;
        assert!(check(r, &windows10(), &[]));
        assert!(!check(r, &Platform::new("osx", "x86_64", None), &[]));
    }

    #[test]
    fn arch_rule_does_not_match_x86_64() {
        let r = r#"[{"action":"allow","os":{"arch":"x86"}}]"#;
        assert!(!check(r, &windows10(), &[]));
        assert!(check(r, &Platform::new("windows", "x86", None), &[]));
    }

    #[test]
    fn features_must_match_and_unknown_feature_is_off() {
        let r = r#"[{"action":"allow","features":{"has_custom_resolution":true}}]"#;
        assert!(!check(r, &windows10(), &[]));
        assert!(check(r, &windows10(), &["has_custom_resolution"]));

        // новая, неизвестная нам feature: правило не должно сработать «случайно»
        let unknown = r#"[{"action":"allow","features":{"is_brand_new_thing":true}}]"#;
        assert!(!check(unknown, &windows10(), &["has_custom_resolution"]));
    }

    #[test]
    fn legacy_os_version_regex() {
        let r = r#"[{"action":"allow","os":{"name":"windows","version":"^10\\."}}]"#;
        assert!(check(r, &windows10(), &[]));
        assert!(!check(r, &Platform::new("windows", "x86_64", Some("6.1.7601".into())), &[]));
        assert!(!check(r, &Platform::new("windows", "x86_64", None), &[]));
    }

    #[test]
    fn version_range_is_min_inclusive_max_exclusive() {
        let r = r#"[{"action":"allow","os":{"versionRange":{"min":"10.0","max":"10.0.22000"}}}]"#;
        assert!(check(r, &windows10(), &[]));
        assert!(!check(r, &Platform::new("windows", "x86_64", Some("10.0.22000".into())), &[]));
        assert!(!check(r, &Platform::new("windows", "x86_64", Some("6.3".into())), &[]));
    }
}
