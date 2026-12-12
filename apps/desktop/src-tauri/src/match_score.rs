use std::collections::BTreeSet;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use unicode_normalization::UnicodeNormalization;

use crate::{
    geo,
    ipc::IpcError,
    search::{
        canonical_role_concepts,
        dto::{JobDetail, JobId, JobStatus, RemoteMode, Seniority},
    },
    skills::{taxonomy, SkillCategory},
    user::UserProfile,
};

const MAX_MATCH_BATCH_SIZE: usize = 200;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MatchBatchRequest {
    pub(crate) job_ids: Vec<JobId>,
}

impl MatchBatchRequest {
    pub(crate) fn validate(&self) -> Result<(), IpcError> {
        if self.job_ids.is_empty() || self.job_ids.len() > MAX_MATCH_BATCH_SIZE {
            return Err(IpcError::InvalidQuery);
        }
        let mut ids = BTreeSet::new();
        for job_id in &self.job_ids {
            if !ids.insert(job_id.as_i64()?) {
                return Err(IpcError::InvalidQuery);
            }
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MatchComponentName {
    Skills,
    Role,
    Seniority,
    Location,
    Salary,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MatchReasonCode {
    SkillsOverlap,
    SkillsMissing,
    RoleAligned,
    RoleMismatch,
    SeniorityAligned,
    SeniorityMismatch,
    LocationAligned,
    LocationMismatch,
    SalaryMeets,
    SalaryBelow,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MatchReason {
    pub(crate) component: MatchComponentName,
    pub(crate) code: MatchReasonCode,
    pub(crate) values: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MatchComponents {
    pub(crate) skills: Option<u8>,
    pub(crate) role: Option<u8>,
    pub(crate) seniority: Option<u8>,
    pub(crate) location: Option<u8>,
    pub(crate) salary: Option<u8>,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MatchBreakdown {
    /// None means no comparable factors. A measured mismatch can be Some(0).
    pub(crate) score: Option<u8>,
    pub(crate) components: MatchComponents,
    pub(crate) strengths: Vec<MatchReason>,
    pub(crate) gaps: Vec<MatchReason>,
    #[serde(default)]
    pub(crate) skills: SkillAlignment,
    #[serde(default)]
    pub(crate) constraints: Vec<MatchConstraint>,
    #[serde(default)]
    pub(crate) confidence: MatchConfidence,
}

/// Which of the vacancy's skills the candidate has, split into hard and soft skills.
#[derive(Debug, Clone, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SkillAlignment {
    pub(crate) matched: Vec<String>,
    pub(crate) missing: Vec<String>,
    pub(crate) matched_soft: Vec<String>,
    pub(crate) missing_soft: Vec<String>,
}

#[derive(Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConstraintKind {
    WorkMode,
    Location,
    RemoteRegion,
    Salary,
    SalaryUnknown,
    Seniority,
    Experience,
    Language,
    Closed,
    PossiblyOutdated,
}

#[derive(
    Debug, Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub(crate) enum ConstraintSeverity {
    Blocker,
    Warning,
    Info,
}

/// A condition that limits the match regardless of the score.
#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MatchConstraint {
    pub(crate) kind: ConstraintKind,
    pub(crate) severity: ConstraintSeverity,
    pub(crate) values: Vec<String>,
}

/// How much evidence the score rests on.
#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MatchConfidence {
    #[default]
    Low,
    Medium,
    High,
}

#[derive(Debug, Clone, Deserialize, Serialize, PartialEq, Eq, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct JobMatch {
    pub(crate) job_id: JobId,
    pub(crate) breakdown: MatchBreakdown,
}

pub(crate) fn compute_match(
    profile: &UserProfile,
    job: &JobDetail,
) -> Result<MatchBreakdown, IpcError> {
    let alignment = align_skills(profile, job);
    let skills = score_skills(profile, job, &alignment);
    let role = score_role(profile, job)?;
    let seniority = score_seniority(profile, job);
    let mut location_info = geo::parse_location(&job.location_text);
    if let Some(country) = job
        .country
        .as_deref()
        .filter(|country| !country.trim().is_empty())
    {
        location_info.country = Some(
            geo::country_from_name(country)
                .unwrap_or(country)
                .to_owned(),
        );
    }
    let location = score_location(profile, job, &location_info);
    let salary = score_salary(profile, job);
    let components = MatchComponents {
        skills: skills.as_ref().map(|component| component.score),
        role: role.as_ref().map(|component| component.score),
        seniority: seniority.as_ref().map(|component| component.score),
        location: location.as_ref().map(|component| component.score),
        salary: salary.as_ref().map(|component| component.score),
    };
    let scored = [
        (skills, 40_u32),
        (role, 20_u32),
        (seniority, 15_u32),
        (location, 15_u32),
        (salary, 10_u32),
    ];
    let total_weight = scored
        .iter()
        .filter_map(|(component, weight)| component.as_ref().map(|_| *weight))
        .sum::<u32>();
    let weighted_score = scored
        .iter()
        .filter_map(|(component, weight)| {
            component
                .as_ref()
                .map(|component| u32::from(component.score) * *weight)
        })
        .sum::<u32>();
    let score = (weighted_score + total_weight / 2)
        .checked_div(total_weight)
        .map(u8::try_from)
        .transpose()
        .map_err(|_| IpcError::Internal)?;
    let mut strengths = Vec::new();
    let mut gaps = Vec::new();
    for (component, _) in scored {
        let Some(component) = component else {
            continue;
        };
        // Being close to a minimum is not the same as meeting it.
        let threshold = match component.strength.component {
            MatchComponentName::Salary | MatchComponentName::Seniority => 100,
            _ => 70,
        };
        if component.score >= threshold {
            strengths.push(component.strength);
        } else {
            gaps.push(component.gap);
        }
    }
    let known = [
        components.skills,
        components.role,
        components.seniority,
        components.location,
        components.salary,
    ]
    .iter()
    .filter(|value| value.is_some())
    .count();
    let confidence = match (known, components.skills.is_some()) {
        (4.., true) => MatchConfidence::High,
        (3.., _) | (2, true) => MatchConfidence::Medium,
        _ => MatchConfidence::Low,
    };
    Ok(MatchBreakdown {
        score,
        components,
        strengths,
        gaps,
        constraints: constraints(profile, job, &alignment, &location_info),
        skills: alignment,
        confidence,
    })
}

fn canonical(value: &str) -> String {
    normalize(&taxonomy().canonical_name(value))
}

fn is_soft(value: &str) -> bool {
    taxonomy().category_of(value).is_some_and(|category| {
        matches!(category, SkillCategory::Soft | SkillCategory::HumanLanguage)
    })
}

/// Compares skills through the taxonomy so "Python", "питон" and the legacy
/// "Python (computer programming)" are the same skill.
pub(crate) fn align_skills(profile: &UserProfile, job: &JobDetail) -> SkillAlignment {
    let owned = profile
        .skills
        .iter()
        .map(|skill| canonical(skill))
        .filter(|skill| !skill.is_empty())
        .collect::<BTreeSet<_>>();
    let mut alignment = SkillAlignment::default();
    // An unfilled profile is not a list of missing skills. The vacancy still
    // provides its own skills independently of any personal assessment.
    if owned.is_empty() {
        return alignment;
    }
    let mut seen = BTreeSet::new();
    for skill in &job.skills {
        let display = taxonomy().canonical_name(skill);
        if display.trim().is_empty() || !seen.insert(normalize(&display)) {
            continue;
        }
        let has = owned.contains(&normalize(&display));
        match (is_soft(skill), has) {
            (false, true) => alignment.matched.push(display),
            (false, false) => alignment.missing.push(display),
            (true, true) => alignment.matched_soft.push(display),
            (true, false) => alignment.missing_soft.push(display),
        }
    }
    alignment
}

fn expected_years(seniority: Seniority) -> f64 {
    match seniority {
        Seniority::Intern | Seniority::Junior => 0.0,
        Seniority::Middle => 2.0,
        Seniority::Senior | Seniority::Manager => 5.0,
        Seniority::Lead => 6.0,
        Seniority::Staff => 8.0,
        Seniority::Principal | Seniority::Director => 10.0,
        Seniority::Executive => 12.0,
    }
}

fn constraints(
    profile: &UserProfile,
    job: &JobDetail,
    alignment: &SkillAlignment,
    location: &geo::ParsedLocation,
) -> Vec<MatchConstraint> {
    let mut found = Vec::new();
    let mut push = |kind, severity, values: Vec<String>| {
        found.push(MatchConstraint {
            kind,
            severity,
            values,
        });
    };
    if let Some(lifecycle) = &job.lifecycle {
        match lifecycle.status {
            JobStatus::Closed => push(
                ConstraintKind::Closed,
                ConstraintSeverity::Blocker,
                lifecycle.closed_at.clone().into_iter().collect(),
            ),
            JobStatus::Stale => push(
                ConstraintKind::PossiblyOutdated,
                ConstraintSeverity::Warning,
                job.posted_at.clone().into_iter().collect(),
            ),
            JobStatus::Active => {}
        }
    }
    if let Some(mode) = job.remote_mode {
        if !profile.remote_modes.is_empty() && !profile.remote_modes.contains(&mode) {
            let severity =
                if mode == RemoteMode::Onsite && profile.remote_modes == [RemoteMode::Remote] {
                    ConstraintSeverity::Blocker
                } else {
                    ConstraintSeverity::Warning
                };
            push(
                ConstraintKind::WorkMode,
                severity,
                vec![mode.as_str().to_owned()],
            );
        }
    }
    let profile_country = profile.country.as_deref().and_then(geo::country_from_name);
    if let (Some(mine), Some(theirs)) = (profile_country, location.country.clone()) {
        if mine != theirs {
            if job.remote_mode == Some(RemoteMode::Remote)
                || (job.remote_mode.is_none() && location.remote)
            {
                push(
                    ConstraintKind::RemoteRegion,
                    ConstraintSeverity::Warning,
                    vec![theirs],
                );
            } else {
                push(
                    ConstraintKind::Location,
                    ConstraintSeverity::Blocker,
                    vec![theirs, job.location_text.clone()],
                );
            }
        }
    }
    match (profile.salary_min_usd_year, listed_salary(job)) {
        (Some(expected), Some(actual)) if actual < expected => push(
            ConstraintKind::Salary,
            if actual < expected * 0.8 {
                ConstraintSeverity::Warning
            } else {
                ConstraintSeverity::Info
            },
            vec![format!("{actual:.0}"), format!("{expected:.0}")],
        ),
        (Some(_), None) => push(
            ConstraintKind::SalaryUnknown,
            ConstraintSeverity::Info,
            Vec::new(),
        ),
        _ => {}
    }
    if let (Some(mine), Some(theirs)) = (profile.seniority, job.seniority) {
        let gap = i16::from(seniority_rank(theirs)) - i16::from(seniority_rank(mine));
        if gap >= 2 {
            push(
                ConstraintKind::Seniority,
                ConstraintSeverity::Warning,
                vec![mine.as_str().to_owned(), theirs.as_str().to_owned()],
            );
        }
    }
    if let (Some(years), Some(theirs)) = (profile.years_experience, job.seniority) {
        let expected = expected_years(theirs);
        if years + 1.0 < expected {
            push(
                ConstraintKind::Experience,
                ConstraintSeverity::Warning,
                vec![years.to_string(), expected.to_string()],
            );
        }
    }
    let profile_languages = profile
        .skills
        .iter()
        .filter(|skill| taxonomy().category_of(skill) == Some(SkillCategory::HumanLanguage))
        .count();
    if profile_languages > 0 {
        for language in alignment
            .missing_soft
            .iter()
            .filter(|skill| taxonomy().category_of(skill) == Some(SkillCategory::HumanLanguage))
        {
            push(
                ConstraintKind::Language,
                ConstraintSeverity::Warning,
                vec![language.clone()],
            );
        }
    }
    found.sort_by_key(|constraint| constraint.severity);
    // The desktop IPC schema allows at most 20 constraints per job.
    found.truncate(20);
    found
}

struct ScoredComponent {
    score: u8,
    strength: MatchReason,
    gap: MatchReason,
}

fn score_skills(
    profile: &UserProfile,
    job: &JobDetail,
    alignment: &SkillAlignment,
) -> Option<ScoredComponent> {
    if profile.skills.is_empty() || job.skills.is_empty() {
        return None;
    }
    let hard_total = alignment.matched.len() + alignment.missing.len();
    let soft_total = alignment.matched_soft.len() + alignment.missing_soft.len();
    // Hard skills decide the score; soft skills only nudge it.
    let score = match (hard_total, soft_total) {
        (0, 0) => return None,
        (0, _) => percentage(alignment.matched_soft.len(), soft_total),
        (_, 0) => percentage(alignment.matched.len(), hard_total),
        _ => {
            let hard = f64::from(percentage(alignment.matched.len(), hard_total));
            let soft = f64::from(percentage(alignment.matched_soft.len(), soft_total));
            (hard * 0.85 + soft * 0.15).round() as u8
        }
    };
    let mut matched = alignment.matched.clone();
    matched.extend(alignment.matched_soft.iter().cloned());
    let mut missing = alignment.missing.clone();
    missing.extend(alignment.missing_soft.iter().cloned());
    Some(ScoredComponent {
        score,
        strength: reason(
            MatchComponentName::Skills,
            MatchReasonCode::SkillsOverlap,
            matched,
        ),
        gap: reason(
            MatchComponentName::Skills,
            MatchReasonCode::SkillsMissing,
            missing,
        ),
    })
}

fn score_role(profile: &UserProfile, job: &JobDetail) -> Result<Option<ScoredComponent>, IpcError> {
    if profile.preferred_roles.is_empty() {
        return Ok(None);
    }
    let title = filtered_role_concepts(&job.title)?;
    if title.is_empty() {
        return Ok(None);
    }
    let mut best_score = 0;
    let mut best_role = None;
    for preferred_role in &profile.preferred_roles {
        let role = filtered_role_concepts(preferred_role)?;
        if role.is_empty() {
            continue;
        }
        let overlap = role.intersection(&title).count();
        let current = percentage(overlap, role.len());
        if best_role.is_none() || current > best_score {
            best_score = current;
            best_role = Some(preferred_role.clone());
        }
    }
    let Some(best_role) = best_role else {
        return Ok(None);
    };
    Ok(Some(ScoredComponent {
        score: best_score,
        strength: reason(
            MatchComponentName::Role,
            MatchReasonCode::RoleAligned,
            vec![best_role.clone(), job.title.clone()],
        ),
        gap: reason(
            MatchComponentName::Role,
            MatchReasonCode::RoleMismatch,
            vec![best_role, job.title.clone()],
        ),
    }))
}

fn score_seniority(profile: &UserProfile, job: &JobDetail) -> Option<ScoredComponent> {
    let expected = profile.seniority?;
    let actual = job.seniority?;
    let distance = seniority_rank(expected).abs_diff(seniority_rank(actual));
    let score = match distance {
        0 => 100,
        1 => 70,
        2 => 35,
        _ => 0,
    };
    let values = vec![expected.as_str().to_owned(), actual.as_str().to_owned()];
    Some(ScoredComponent {
        score,
        strength: reason(
            MatchComponentName::Seniority,
            MatchReasonCode::SeniorityAligned,
            values.clone(),
        ),
        gap: reason(
            MatchComponentName::Seniority,
            MatchReasonCode::SeniorityMismatch,
            values,
        ),
    })
}

fn score_location(
    profile: &UserProfile,
    job: &JobDetail,
    location: &geo::ParsedLocation,
) -> Option<ScoredComponent> {
    let mode_score = if profile.remote_modes.is_empty() {
        None
    } else {
        job.remote_mode
            .map(|mode| u8::from(profile.remote_modes.contains(&mode)) * 100)
    };
    let country_match = profile
        .country
        .as_deref()
        .and_then(geo::country_from_name)
        .zip(location.country.as_deref())
        .map(|(mine, theirs)| mine == theirs);
    let city_match = profile
        .city
        .as_deref()
        .zip(location.city.as_deref())
        .map(|(mine, theirs)| normalize(mine) == normalize(theirs));
    // "US" must not match "Russia", nor "York" match "New York".
    // A generic region without a recognizable city/country is unknown.
    let geography_score = if country_match == Some(false) {
        Some(0)
    } else {
        // A country- or state-level posting does not establish that a
        // particular city the candidate listed is eligible.
        let agreed = if profile.city.is_some() {
            city_match
        } else {
            country_match
        };
        agreed.map(|matches| u8::from(matches) * 100)
    };
    let score = if job.remote_mode == Some(RemoteMode::Remote) && mode_score == Some(100) {
        100
    } else {
        average_known(mode_score, geography_score)?
    };
    let mut values = Vec::new();
    if let Some(mode) = job.remote_mode {
        values.push(mode.as_str().to_owned());
    }
    if !job.location_text.trim().is_empty() {
        values.push(job.location_text.clone());
    }
    Some(ScoredComponent {
        score,
        strength: reason(
            MatchComponentName::Location,
            MatchReasonCode::LocationAligned,
            values.clone(),
        ),
        gap: reason(
            MatchComponentName::Location,
            MatchReasonCode::LocationMismatch,
            values,
        ),
    })
}

/// The catalog may include an annual estimate without a disclosed amount.
/// Do not compare such estimates to a user's minimum as if they were offers.
fn listed_salary(job: &JobDetail) -> Option<f64> {
    job.salary_min.or(job.salary_max)?;
    job.salary_usd_year
        .filter(|value| value.is_finite() && *value > 0.0)
}

fn score_salary(profile: &UserProfile, job: &JobDetail) -> Option<ScoredComponent> {
    let expected = profile.salary_min_usd_year?;
    let actual = listed_salary(job)?;
    let score = if expected <= 0.0 || actual >= expected {
        100
    } else {
        (actual / expected * 100.0).round().clamp(0.0, 99.0) as u8
    };
    let values = vec![format!("{actual:.0}"), format!("{expected:.0}")];
    Some(ScoredComponent {
        score,
        strength: reason(
            MatchComponentName::Salary,
            MatchReasonCode::SalaryMeets,
            values.clone(),
        ),
        gap: reason(
            MatchComponentName::Salary,
            MatchReasonCode::SalaryBelow,
            values,
        ),
    })
}

fn filtered_role_concepts(value: &str) -> Result<BTreeSet<String>, IpcError> {
    let mut concepts = canonical_role_concepts(value)?;
    concepts.retain(|concept| !is_seniority_concept(concept));
    Ok(concepts.into_iter().collect())
}

fn is_seniority_concept(value: &str) -> bool {
    matches!(
        value,
        "intern"
            | "internship"
            | "junior"
            | "jr"
            | "middle"
            | "mid"
            | "senior"
            | "sr"
            | "lead"
            | "staff"
            | "principal"
            | "стажер"
            | "стажёр"
            | "младший"
            | "средний"
            | "старший"
            | "ведущий"
    )
}

fn seniority_rank(value: Seniority) -> u8 {
    match value {
        Seniority::Intern => 0,
        Seniority::Junior => 1,
        Seniority::Middle => 2,
        Seniority::Senior => 3,
        Seniority::Lead | Seniority::Staff | Seniority::Manager => 4,
        Seniority::Principal | Seniority::Director => 5,
        Seniority::Executive => 6,
    }
}

fn percentage(numerator: usize, denominator: usize) -> u8 {
    if denominator == 0 {
        return 0;
    }
    u8::try_from((numerator * 100 + denominator / 2) / denominator).unwrap_or(100)
}

fn average_known(first: Option<u8>, second: Option<u8>) -> Option<u8> {
    match (first, second) {
        (Some(first), Some(second)) => Some((first + second) / 2),
        (Some(score), None) | (None, Some(score)) => Some(score),
        (None, None) => None,
    }
}

fn normalize(value: &str) -> String {
    value
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn reason(
    component: MatchComponentName,
    code: MatchReasonCode,
    values: Vec<String>,
) -> MatchReason {
    MatchReason {
        component,
        code,
        values: values.into_iter().take(5).collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::{compute_match, MatchBatchRequest};
    use crate::{
        search::dto::{EmploymentType, JobDetail, JobId, RemoteMode, Seniority},
        user::UserProfile,
    };

    fn profile() -> UserProfile {
        UserProfile {
            preferred_roles: vec!["Backend Engineer".to_owned()],
            seniority: Some(Seniority::Senior),
            skills: vec!["Rust".to_owned(), "SQLite".to_owned()],
            country: Some("Azerbaijan".to_owned()),
            city: Some("Baku".to_owned()),
            remote_modes: vec![RemoteMode::Remote, RemoteMode::Hybrid],
            salary_min_usd_year: Some(100_000.0),
            years_experience: Some(6.0),
            headline: None,
            version: 1,
            created_at: "2026-08-01T12:00:00.000Z".to_owned(),
            updated_at: "2026-08-01T12:00:00.000Z".to_owned(),
        }
    }

    fn job() -> JobDetail {
        JobDetail {
            id: JobId::parse("42").expect("fixture ID should be valid"),
            title: "Senior Backend Engineer".to_owned(),
            company: "Example".to_owned(),
            location_text: "Baku, Azerbaijan".to_owned(),
            remote_mode: Some(RemoteMode::Remote),
            seniority: Some(Seniority::Senior),
            salary_min: Some(120_000.0),
            salary_max: Some(140_000.0),
            salary_currency: Some("USD".to_owned()),
            salary_period: Some("year".to_owned()),
            posted_at: Some("2026-07-01T00:00:00Z".to_owned()),
            source: "fixture".to_owned(),
            attribution: "Fixture".to_owned(),
            description: "Fixture description".to_owned(),
            skills: vec!["Rust".to_owned(), "SQLite".to_owned()],
            employment_type: Some(EmploymentType::FullTime),
            salary_usd_year: Some(120_000.0),
            source_url: "https://example.com/jobs/42".to_owned(),
            apply_url: None,
            snapshot_version: "1".to_owned(),
            country: None,
            lifecycle: None,
        }
    }

    #[test]
    fn near_minimum_stays_a_gap_and_undisclosed_estimates_are_excluded() {
        let mut job = job();
        job.salary_usd_year = Some(99_999.0);
        job.salary_min = job.salary_usd_year;
        job.salary_max = None;
        let result = compute_match(&profile(), &job).expect("match");
        assert_eq!(result.components.salary, Some(99));
        assert!(result
            .gaps
            .iter()
            .any(|gap| gap.code == super::MatchReasonCode::SalaryBelow));
        assert!(!result
            .strengths
            .iter()
            .any(|s| s.code == super::MatchReasonCode::SalaryMeets));
        job.salary_min = None;
        let result = compute_match(&profile(), &job).expect("match");
        assert_eq!(result.components.salary, None);
        assert!(result
            .constraints
            .iter()
            .any(|c| c.kind == super::ConstraintKind::SalaryUnknown));
    }

    #[test]
    fn country_codes_and_cities_are_not_substring_matches() {
        let mut profile = profile();
        profile.country = Some("US".to_owned());
        profile.city = None;
        profile.remote_modes.clear();
        let mut job = job();
        job.remote_mode = Some(RemoteMode::Onsite);
        job.location_text = "Moscow, Russia".to_owned();
        assert_eq!(
            compute_match(&profile, &job)
                .expect("match")
                .components
                .location,
            Some(0)
        );
        job.location_text = "New York, United States".to_owned();
        assert_eq!(
            compute_match(&profile, &job)
                .expect("match")
                .components
                .location,
            Some(100)
        );
        profile.city = Some("York".to_owned());
        assert_eq!(
            compute_match(&profile, &job)
                .expect("match")
                .components
                .location,
            None
        );
        job.location_text = "New York City, United States".to_owned();
        assert_eq!(
            compute_match(&profile, &job)
                .expect("match")
                .components
                .location,
            Some(0)
        );
    }

    #[test]
    fn a_level_only_is_not_a_role_and_fractional_experience_is_preserved() {
        let mut profile = profile();
        profile.years_experience = Some(2.5);
        profile.preferred_roles = vec!["Senior".to_owned()];
        let result = compute_match(&profile, &job()).expect("match");
        assert_eq!(result.components.role, None);
        assert!(result.constraints.iter().any(|constraint| {
            constraint.kind == super::ConstraintKind::Experience
                && constraint.values == ["2.5", "5"]
        }));
    }

    #[test]
    fn full_overlap_scores_one_hundred_for_all_components() {
        let breakdown = compute_match(&profile(), &job()).expect("match should compute");
        assert_eq!(breakdown.score, Some(100));
        assert_eq!(breakdown.components.skills, Some(100));
        assert_eq!(breakdown.components.role, Some(100));
        assert_eq!(breakdown.components.seniority, Some(100));
        assert_eq!(breakdown.components.location, Some(100));
        assert_eq!(breakdown.components.salary, Some(100));
        assert!(breakdown.gaps.is_empty());
    }

    #[test]
    fn unknown_job_components_are_excluded_and_known_weights_are_redistributed() {
        let mut job = job();
        job.seniority = None;
        job.remote_mode = None;
        job.location_text.clear();
        job.salary_usd_year = None;
        let breakdown = compute_match(&profile(), &job).expect("match should compute");
        assert_eq!(breakdown.score, Some(100));
        assert_eq!(breakdown.components.seniority, None);
        assert_eq!(breakdown.components.location, None);
        assert_eq!(breakdown.components.salary, None);
    }

    #[test]
    fn profile_without_match_preferences_returns_no_score_or_skill_diagnosis() {
        let mut profile = profile();
        profile.preferred_roles.clear();
        profile.skills.clear();
        profile.seniority = None;
        profile.country = None;
        profile.city = None;
        profile.remote_modes.clear();
        profile.salary_min_usd_year = None;

        let breakdown = compute_match(&profile, &job()).expect("empty match should compute");
        assert_eq!(breakdown.score, None);
        assert_eq!(breakdown.skills, super::SkillAlignment::default());
        assert_eq!(
            serde_json::to_value(&breakdown).expect("IPC")["score"],
            serde_json::Value::Null
        );
        assert_eq!(
            breakdown.components,
            super::MatchComponents {
                skills: None,
                role: None,
                seniority: None,
                location: None,
                salary: None,
            }
        );
        assert!(breakdown.strengths.is_empty());
        assert!(breakdown.gaps.is_empty());
    }

    #[test]
    fn sparse_listing_preserves_constraints_and_a_measured_zero_is_not_unknown() {
        let mut job = job();
        job.title = "Senior".to_owned();
        job.skills.clear();
        job.seniority = None;
        job.remote_mode = None;
        job.location_text.clear();
        job.salary_usd_year = None;
        let unknown = compute_match(&profile(), &job).expect("incomplete listing");
        assert_eq!(unknown.score, None);
        assert!(unknown.gaps.is_empty());
        assert!(unknown
            .constraints
            .iter()
            .any(|item| item.kind == super::ConstraintKind::SalaryUnknown));

        job.skills.push("Python".to_owned());
        let zero = compute_match(&profile(), &job).expect("no skills in common");
        assert_eq!(zero.components.skills, Some(0));
        assert_eq!(zero.score, Some(0));
        assert_eq!(zero.skills.missing, ["Python"]);
        assert_eq!(zero.gaps.len(), 1);
        assert_eq!(serde_json::to_value(&zero).expect("IPC")["score"], 0);
    }

    #[test]
    fn conflicts_produce_bounded_deterministic_gaps() {
        let mut job = job();
        job.skills = vec!["Python".to_owned()];
        job.title = "Product Designer".to_owned();
        job.seniority = Some(Seniority::Intern);
        job.remote_mode = Some(RemoteMode::Onsite);
        job.location_text = "Tokyo, Japan".to_owned();
        job.salary_usd_year = Some(25_000.0);
        let first = compute_match(&profile(), &job).expect("match should compute");
        let second = compute_match(&profile(), &job).expect("match should repeat");
        assert_eq!(first, second);
        assert!(first.score.is_some_and(|score| score <= 100));
        assert_eq!(first.components.skills, Some(0));
        assert_eq!(first.components.seniority, Some(0));
        assert_eq!(first.components.location, Some(0));
        assert!(!first.gaps.is_empty());
        assert_eq!(
            serde_json::to_vec(&first).expect("breakdown should serialize"),
            serde_json::to_vec(&second).expect("breakdown should serialize identically")
        );
    }

    #[test]
    fn skills_match_through_the_taxonomy_and_soft_skills_only_nudge() {
        let mut profile = profile();
        profile.skills = vec![
            "питон".to_owned(),
            "postgres".to_owned(),
            "Communication".to_owned(),
        ];
        let mut job = job();
        job.skills = vec![
            "Python (computer programming)".to_owned(),
            "PostgreSQL".to_owned(),
            "Kubernetes".to_owned(),
            "Teamwork".to_owned(),
            "Communication".to_owned(),
        ];
        let breakdown = compute_match(&profile, &job).expect("match");
        assert_eq!(breakdown.skills.matched, vec!["Python", "PostgreSQL"]);
        assert_eq!(breakdown.skills.missing, vec!["Kubernetes"]);
        assert_eq!(breakdown.skills.matched_soft, vec!["Communication"]);
        assert_eq!(breakdown.skills.missing_soft, vec!["Teamwork"]);
        // 2/3 hard (67) * 0.85 + 1/2 soft (50) * 0.15 = 64.45
        assert_eq!(breakdown.components.skills, Some(64));
        assert_eq!(breakdown.confidence, super::MatchConfidence::High);
    }

    #[test]
    fn constraints_explain_what_limits_a_match() {
        use super::{ConstraintKind, ConstraintSeverity};
        let mut profile = profile();
        profile.remote_modes = vec![RemoteMode::Remote];
        profile.years_experience = Some(2.0);
        profile.skills.push("English".to_owned());
        let mut job = job();
        job.remote_mode = Some(RemoteMode::Onsite);
        job.country = Some("DE".to_owned());
        job.seniority = Some(Seniority::Senior);
        job.salary_usd_year = Some(60_000.0);
        job.skills.push("German".to_owned());
        let breakdown = compute_match(&profile, &job).expect("match");
        let kinds = breakdown
            .constraints
            .iter()
            .map(|c| (c.kind, c.severity))
            .collect::<Vec<_>>();
        assert!(
            kinds.contains(&(ConstraintKind::WorkMode, ConstraintSeverity::Blocker)),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(ConstraintKind::Location, ConstraintSeverity::Blocker)),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(ConstraintKind::Salary, ConstraintSeverity::Warning)),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(ConstraintKind::Experience, ConstraintSeverity::Warning)),
            "{kinds:?}"
        );
        assert!(
            kinds.contains(&(ConstraintKind::Language, ConstraintSeverity::Warning)),
            "{kinds:?}"
        );
        assert_eq!(
            breakdown.constraints[0].severity,
            ConstraintSeverity::Blocker,
            "blockers sort first"
        );

        job.remote_mode = Some(RemoteMode::Remote);
        let remote = compute_match(&profile, &job).expect("match");
        assert!(remote
            .constraints
            .iter()
            .any(|c| c.kind == ConstraintKind::RemoteRegion
                && c.severity == ConstraintSeverity::Warning));
    }

    #[test]
    fn match_batch_rejects_empty_duplicate_and_oversized_requests() {
        let id = JobId::parse("42").expect("fixture ID should be valid");
        assert!(MatchBatchRequest { job_ids: vec![] }.validate().is_err());
        assert!(MatchBatchRequest {
            job_ids: vec![id.clone(), id]
        }
        .validate()
        .is_err());
        let oversized = (1..=201)
            .map(|value| {
                JobId::parse(&value.to_string()).expect("generated fixture ID should be valid")
            })
            .collect();
        assert!(MatchBatchRequest { job_ids: oversized }.validate().is_err());
    }
}
