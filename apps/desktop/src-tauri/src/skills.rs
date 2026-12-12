//! Skill taxonomy and deterministic skill extraction.
//!
//! The taxonomy in `config/skills/taxonomy.json` is the single source of truth for
//! extracting skills from vacancies and resumes, for canonicalising user-entered
//! skills and for market analytics. Extraction is offline, deterministic and
//! explainable: every hit corresponds to a literal alias found in the text.

use std::{
    collections::{BTreeMap, HashMap},
    sync::OnceLock,
};

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

const TAXONOMY_JSON: &str = include_str!("../../../../config/skills/taxonomy.json");
const STRICT_CONTEXT_BYTES: usize = 160;

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct TaxonomyFile {
    schema_version: u8,
    kind: String,
    #[allow(dead_code)]
    notes: String,
    entries: Vec<RawEntry>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct RawEntry {
    name: String,
    cat: String,
    #[serde(default)]
    aliases: Vec<String>,
    #[serde(default)]
    ru: Vec<String>,
    #[serde(default)]
    esco: Vec<String>,
    #[serde(default)]
    strict: bool,
    #[serde(default)]
    strict_aliases: Vec<String>,
    #[serde(default = "default_true")]
    name_alias: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum SkillCategory {
    Language,
    Frontend,
    Backend,
    Mobile,
    Database,
    Data,
    Ai,
    Cloud,
    Devops,
    Security,
    Qa,
    Design,
    Product,
    Management,
    Marketing,
    Sales,
    Finance,
    Business,
    Soft,
    HumanLanguage,
}

impl SkillCategory {
    fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "language" => Self::Language,
            "frontend" => Self::Frontend,
            "backend" => Self::Backend,
            "mobile" => Self::Mobile,
            "database" => Self::Database,
            "data" => Self::Data,
            "ai" => Self::Ai,
            "cloud" => Self::Cloud,
            "devops" => Self::Devops,
            "security" => Self::Security,
            "qa" => Self::Qa,
            "design" => Self::Design,
            "product" => Self::Product,
            "management" => Self::Management,
            "marketing" => Self::Marketing,
            "sales" => Self::Sales,
            "finance" => Self::Finance,
            "business" => Self::Business,
            "soft" => Self::Soft,
            "human_language" => Self::HumanLanguage,
            _ => return None,
        })
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Language => "language",
            Self::Frontend => "frontend",
            Self::Backend => "backend",
            Self::Mobile => "mobile",
            Self::Database => "database",
            Self::Data => "data",
            Self::Ai => "ai",
            Self::Cloud => "cloud",
            Self::Devops => "devops",
            Self::Security => "security",
            Self::Qa => "qa",
            Self::Design => "design",
            Self::Product => "product",
            Self::Management => "management",
            Self::Marketing => "marketing",
            Self::Sales => "sales",
            Self::Finance => "finance",
            Self::Business => "business",
            Self::Soft => "soft",
            Self::HumanLanguage => "human_language",
        }
    }

    /// Soft skills and spoken languages never vouch for an ambiguous technical term.
    fn provides_context(self) -> bool {
        !matches!(self, Self::Soft | Self::HumanLanguage)
    }

    /// Hard skills are the ones a learning plan can meaningfully target.
    pub(crate) fn is_hard(self) -> bool {
        !matches!(self, Self::Soft | Self::HumanLanguage)
    }
}

#[derive(Debug, Clone)]
pub(crate) struct SkillDef {
    pub(crate) name: String,
    pub(crate) category: SkillCategory,
    /// Lowercased, non-strict aliases (including the name when allowed).
    pub(crate) search_aliases: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SkillHit {
    pub(crate) index: usize,
    pub(crate) count: u32,
    pub(crate) first_offset: usize,
}

pub(crate) struct Taxonomy {
    skills: Vec<SkillDef>,
    loose: AhoCorasick,
    loose_targets: Vec<usize>,
    strict: Option<AhoCorasick>,
    strict_targets: Vec<usize>,
    lookup: HashMap<String, usize>,
}

static TAXONOMY: OnceLock<Result<Taxonomy, String>> = OnceLock::new();

/// The embedded taxonomy. Panics only if the bundled JSON is invalid, which a unit
/// test guards against.
pub(crate) fn taxonomy() -> &'static Taxonomy {
    TAXONOMY
        .get_or_init(|| Taxonomy::load(TAXONOMY_JSON))
        .as_ref()
        .expect("bundled skill taxonomy must be valid")
}

pub(crate) fn lookup_key(value: &str) -> String {
    value
        .nfkc()
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Taxonomy {
    fn load(json: &str) -> Result<Self, String> {
        let file: TaxonomyFile =
            serde_json::from_str(json).map_err(|error| format!("invalid taxonomy: {error}"))?;
        if file.schema_version != 1 || file.kind != "skill_taxonomy" {
            return Err("unsupported taxonomy schema".to_owned());
        }
        let mut skills = Vec::with_capacity(file.entries.len());
        let mut loose_patterns = Vec::new();
        let mut loose_targets = Vec::new();
        let mut strict_patterns = Vec::new();
        let mut strict_targets = Vec::new();
        let mut lookup = HashMap::new();
        let mut seen_loose: HashMap<String, usize> = HashMap::new();

        for (index, entry) in file.entries.into_iter().enumerate() {
            let category = SkillCategory::parse(&entry.cat)
                .ok_or_else(|| format!("unknown category {}", entry.cat))?;
            if entry.name.trim().is_empty() {
                return Err("empty skill name".to_owned());
            }
            let strict_name = entry.strict || entry.strict_aliases.iter().any(|a| a == &entry.name);
            let mut loose = Vec::new();
            if entry.name_alias && !strict_name {
                loose.push(lookup_key(&entry.name));
            }
            for alias in entry.aliases.iter().chain(entry.ru.iter()) {
                let key = lookup_key(alias);
                if !key.is_empty() {
                    loose.push(key);
                }
            }
            loose.sort();
            loose.dedup();
            for pattern in &loose {
                if let Some(previous) = seen_loose.insert(pattern.clone(), index) {
                    if previous != index {
                        return Err(format!("alias collision: {pattern}"));
                    }
                }
                loose_patterns.push(pattern.clone());
                loose_targets.push(index);
            }
            let mut strict = entry.strict_aliases.clone();
            if entry.strict {
                strict.push(entry.name.clone());
            }
            strict.sort();
            strict.dedup();
            for pattern in strict {
                strict_patterns.push(pattern);
                strict_targets.push(index);
            }

            lookup.insert(lookup_key(&entry.name), index);
            for key in loose.iter().cloned() {
                lookup.entry(key).or_insert(index);
            }
            for alias in &entry.strict_aliases {
                lookup.entry(lookup_key(alias)).or_insert(index);
            }
            for esco in &entry.esco {
                lookup.insert(lookup_key(esco), index);
            }
            skills.push(SkillDef {
                name: entry.name,
                category,
                search_aliases: loose,
            });
        }

        let loose = AhoCorasickBuilder::new()
            .match_kind(MatchKind::LeftmostLongest)
            .build(&loose_patterns)
            .map_err(|error| format!("loose automaton: {error}"))?;
        let strict = if strict_patterns.is_empty() {
            None
        } else {
            Some(
                AhoCorasickBuilder::new()
                    .match_kind(MatchKind::LeftmostLongest)
                    .build(&strict_patterns)
                    .map_err(|error| format!("strict automaton: {error}"))?,
            )
        };
        Ok(Self {
            skills,
            loose,
            loose_targets,
            strict,
            strict_targets,
            lookup,
        })
    }

    pub(crate) fn skills(&self) -> &[SkillDef] {
        &self.skills
    }

    pub(crate) fn get(&self, index: usize) -> Option<&SkillDef> {
        self.skills.get(index)
    }

    /// Maps a user-entered or legacy skill name to its taxonomy entry.
    pub(crate) fn canonicalize(&self, value: &str) -> Option<&SkillDef> {
        let key = lookup_key(value);
        if key.is_empty() {
            return None;
        }
        if let Some(index) = self.lookup.get(&key) {
            return self.skills.get(*index);
        }
        // "Python (computer programming)" style names and trailing qualifiers.
        let trimmed = key
            .split(" (")
            .next()
            .map(str::trim)
            .unwrap_or_default()
            .to_owned();
        self.lookup
            .get(&trimmed)
            .and_then(|index| self.skills.get(*index))
    }

    /// Canonical display name for a value, falling back to the trimmed input.
    pub(crate) fn canonical_name(&self, value: &str) -> String {
        self.canonicalize(value)
            .map(|skill| skill.name.clone())
            .unwrap_or_else(|| value.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    pub(crate) fn category_of(&self, value: &str) -> Option<SkillCategory> {
        self.canonicalize(value).map(|skill| skill.category)
    }

    /// Finds every skill mentioned in `text`. Results are ordered by first mention.
    pub(crate) fn extract(&self, text: &str) -> Vec<SkillHit> {
        if text.trim().is_empty() {
            return Vec::new();
        }
        let lower = text.to_lowercase();
        let mut hits: BTreeMap<usize, SkillHit> = BTreeMap::new();
        let mut context_positions = Vec::new();
        for found in self.loose.find_iter(&lower) {
            let (start, end) = (found.start(), found.end());
            if !loose_boundary(&lower, start, end) {
                continue;
            }
            let index = self.loose_targets[found.pattern().as_usize()];
            if self.skills[index].category.provides_context() {
                context_positions.push(start);
            }
            record(&mut hits, index, start);
        }
        if let Some(strict) = &self.strict {
            for found in strict.find_iter(text) {
                let (start, end) = (found.start(), found.end());
                let pattern_len = end - start;
                if !strict_boundary(text, start, end, pattern_len) {
                    continue;
                }
                let index = self.strict_targets[found.pattern().as_usize()];
                // The first pass is ordered. Avoid rescanning the whole résumé
                // for every short alias in dense technology lists.
                let nearby = context_positions.partition_point(|&position| {
                    position < start.saturating_sub(STRICT_CONTEXT_BYTES)
                });
                let has_context = context_positions
                    .get(nearby)
                    .is_some_and(|position| position.abs_diff(start) <= STRICT_CONTEXT_BYTES)
                    || hits.contains_key(&index);
                if has_context {
                    record(&mut hits, index, start);
                }
            }
        }
        let mut ordered = hits.into_values().collect::<Vec<_>>();
        ordered.sort_by_key(|hit| (hit.first_offset, hit.index));
        ordered
    }

    /// Distinct skill names found in `text`, in order of first mention.
    pub(crate) fn extract_names(&self, text: &str) -> Vec<String> {
        self.extract(text)
            .into_iter()
            .map(|hit| self.skills[hit.index].name.clone())
            .collect()
    }
}

fn record(hits: &mut BTreeMap<usize, SkillHit>, index: usize, offset: usize) {
    hits.entry(index)
        .and_modify(|hit| {
            hit.count = hit.count.saturating_add(1);
            hit.first_offset = hit.first_offset.min(offset);
        })
        .or_insert(SkillHit {
            index,
            count: 1,
            first_offset: offset,
        });
}

fn is_word(character: char) -> bool {
    character.is_alphanumeric() || character == '_'
}

fn previous_char(text: &str, start: usize) -> Option<char> {
    text[..start].chars().next_back()
}

fn next_chars(text: &str, end: usize) -> (Option<char>, Option<char>) {
    let mut rest = text[end..].chars();
    (rest.next(), rest.next())
}

fn loose_boundary(text: &str, start: usize, end: usize) -> bool {
    let pattern = &text[start..end];
    let first = pattern.chars().next();
    let last = pattern.chars().next_back();
    if first.is_some_and(is_word) && previous_char(text, start).is_some_and(is_word) {
        return false;
    }
    let (next, after_next) = next_chars(text, end);
    if last.is_some_and(is_word) {
        if last.is_some_and(is_cyrillic)
            && pattern.chars().count() >= 4
            && russian_inflection(text, end)
        {
            return true;
        }
        if next.is_some_and(|character| is_word(character) || character == '+' || character == '#')
        {
            return false;
        }
        // "node" inside "node.js" or a domain such as "react.dev" is not a standalone mention.
        if next == Some('.') && after_next.is_some_and(char::is_alphanumeric) {
            return false;
        }
    }
    true
}

fn is_cyrillic(character: char) -> bool {
    ('\u{0400}'..='\u{04ff}').contains(&character)
}

/// Russian nouns inflect ("питон" → "питоном"); accept a short Cyrillic ending.
fn russian_inflection(text: &str, end: usize) -> bool {
    let mut ending = 0;
    for character in text[end..].chars() {
        if is_cyrillic(character) {
            ending += 1;
            if ending > 3 {
                return false;
            }
        } else {
            return !is_word(character);
        }
    }
    true
}

fn strict_boundary(text: &str, start: usize, end: usize, pattern_len: usize) -> bool {
    let previous = previous_char(text, start);
    let (next, after_next) = next_chars(text, end);
    if previous.is_some_and(|character| is_word(character) || character == '-' || character == '.')
    {
        return false;
    }
    if next.is_some_and(|character| {
        is_word(character) || matches!(character, '+' | '#' | '-' | '&' | '\'')
    }) {
        return false;
    }
    if next == Some('.') && after_next.is_some_and(char::is_alphanumeric) {
        return false;
    }
    if pattern_len == 1 {
        // Single letters ("C", "R") only count inside an enumeration.
        let before_ok =
            previous.is_none_or(|c| c.is_whitespace() || matches!(c, '(' | ',' | '/' | ':'));
        let after_ok =
            next.is_none_or(|c| c.is_whitespace() || matches!(c, ')' | ',' | '/' | ';' | '.'));
        if !(before_ok && after_ok) {
            return false;
        }
        // Byte windows can split a Cyrillic character and lose both delimiters.
        let before = text[..start].trim_end();
        let after = text[end..].trim_start();
        if !(before.ends_with([',', '/', '(', ';'])
            || after.starts_with([',', '/', ';'])
            || [" and", " or", " и", " или"]
                .iter()
                .any(|word| before.ends_with(word))
            || ["and ", "or ", "и ", "или "]
                .iter()
                .any(|word| after.starts_with(word)))
        {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests {
    use super::{lookup_key, taxonomy, SkillCategory, Taxonomy, TAXONOMY_JSON};

    fn names(text: &str) -> Vec<String> {
        taxonomy().extract_names(text)
    }

    #[test]
    fn bundled_taxonomy_loads_without_collisions() {
        let loaded = Taxonomy::load(TAXONOMY_JSON).expect("taxonomy should load");
        assert!(loaded.skills().len() >= 250);
        assert!(loaded
            .skills()
            .iter()
            .any(|skill| skill.category == SkillCategory::HumanLanguage));
    }

    #[test]
    fn extracts_common_stack_and_respects_word_boundaries() {
        let found = names(
            "We use Python, Django and PostgreSQL on AWS. Experience with Kubernetes (k8s) and CI/CD is a plus.",
        );
        for expected in [
            "Python",
            "Django",
            "PostgreSQL",
            "AWS",
            "Kubernetes",
            "CI/CD",
        ] {
            assert!(
                found.contains(&expected.to_owned()),
                "missing {expected}: {found:?}"
            );
        }
        assert!(
            !names("Pythonista culture and javascriptless pages").contains(&"Python".to_owned())
        );
    }

    #[test]
    fn punctuation_heavy_names_are_matched_exactly() {
        let found = names("Strong C++ and C# skills, plus .NET Core and Node.js services.");
        for expected in ["C++", "C#", ".NET", "Node.js"] {
            assert!(
                found.contains(&expected.to_owned()),
                "missing {expected}: {found:?}"
            );
        }
        assert!(!found.contains(&"C".to_owned()));
    }

    #[test]
    fn ambiguous_terms_need_technical_context() {
        assert!(!names("Ready to go the extra mile? Let's go!").contains(&"Go".to_owned()));
        assert!(!names("You will react quickly and excel at customer work.")
            .contains(&"React".to_owned()));
        assert!(names("Backend services in Go and PostgreSQL").contains(&"Go".to_owned()));
        assert!(names("Frontend: React, TypeScript and Next.js").contains(&"React".to_owned()));
        assert!(names("Languages: Python, R, SQL").contains(&"R".to_owned()));
        assert!(names("Навыки: Python, R, языки").contains(&"R".to_owned()));
        assert!(names("Статистика: Python и R").contains(&"R".to_owned()));
        assert!(names("Skills: Python and R").contains(&"R".to_owned()));
        assert!(!names("Our R&D team uses Python").contains(&"R".to_owned()));
        assert!(
            !names("Report to C-level executives about Python adoption").contains(&"C".to_owned())
        );
    }

    #[test]
    fn russian_aliases_resolve_to_canonical_skills() {
        let found = names("Опыт работы с питоном, докер и кубернетес, английский язык B2");
        for expected in ["Python", "Docker", "Kubernetes", "English"] {
            assert!(
                found.contains(&expected.to_owned()),
                "missing {expected}: {found:?}"
            );
        }
    }

    #[test]
    fn canonicalize_handles_legacy_esco_and_user_spellings() {
        let tax = taxonomy();
        assert_eq!(
            tax.canonical_name("Python (computer programming)"),
            "Python"
        );
        assert_eq!(tax.canonical_name("  golang "), "Go");
        assert_eq!(tax.canonical_name("lead others"), "Leadership");
        assert_eq!(tax.canonical_name("Some Niche Tool"), "Some Niche Tool");
        assert_eq!(lookup_key("  Node.JS  "), "node.js");
    }

    #[test]
    fn counts_and_first_offsets_are_reported() {
        let hits = taxonomy().extract("SQL first. Then more SQL and Python.");
        let sql = hits
            .iter()
            .find(|hit| taxonomy().get(hit.index).map(|s| s.name.as_str()) == Some("SQL"))
            .expect("sql hit");
        assert_eq!(sql.count, 2);
        assert_eq!(sql.first_offset, 0);
    }
}
