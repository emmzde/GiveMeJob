//! Career intelligence computed locally from the job library: market demand,
//! salary statistics with sample sizes and sources, skill gaps with a learning
//! plan, and personalised recommendations. Every number states how many
//! vacancies it is based on; nothing is estimated from outside data.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use rusqlite::{params_from_iter, types::Value, Connection};
use serde::{Deserialize, Serialize};

use crate::{
    ipc::IpcError,
    match_score::compute_match,
    search::{
        dto::{
            EmploymentType, JobDetail, JobId, JobStatus, JobSummary, RemoteMode, SearchQuery,
            Seniority,
        },
        is_library, scope, union_scope, Scope,
    },
    skills::{taxonomy, SkillCategory},
    timeutil::{now_unix, unix_to_rfc3339, DAY_SECONDS},
    user::UserProfile,
};

const MIN_SALARY_SAMPLE: u64 = 5;
const RECOMMENDATION_CANDIDATES: usize = 800;

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct MarketFilter {
    #[serde(default)]
    pub(crate) role: String,
    #[serde(default)]
    pub(crate) skills: Vec<String>,
    #[serde(default)]
    pub(crate) locations: Vec<String>,
    #[serde(default)]
    pub(crate) remote_modes: Vec<RemoteMode>,
    #[serde(default)]
    pub(crate) seniorities: Vec<Seniority>,
    #[serde(default)]
    pub(crate) posted_within_days: Option<u32>,
}

impl MarketFilter {
    fn query(&self) -> SearchQuery {
        SearchQuery {
            text: self.role.clone(),
            skills: self.skills.clone(),
            locations: self.locations.clone(),
            remote_modes: self.remote_modes.clone(),
            seniorities: self.seniorities.clone(),
            posted_within_days: self.posted_within_days,
            ..SearchQuery::default()
        }
    }
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CountShare {
    pub(crate) key: String,
    pub(crate) count: u64,
    pub(crate) share: f64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkillDemand {
    pub(crate) skill: String,
    pub(crate) category: Option<SkillCategory>,
    pub(crate) count: u64,
    pub(crate) share: f64,
    /// Share among jobs posted (not merely imported) in the most recent 30 days.
    pub(crate) recent_share: Option<f64>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SalaryStats {
    pub(crate) sample_size: u64,
    pub(crate) p10: f64,
    pub(crate) p25: f64,
    pub(crate) median: f64,
    pub(crate) p75: f64,
    pub(crate) p90: f64,
    pub(crate) mean: f64,
    pub(crate) sources: Vec<CountShare>,
    pub(crate) currencies: Vec<CountShare>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GroupSalary {
    pub(crate) key: String,
    pub(crate) sample_size: u64,
    pub(crate) count: u64,
    pub(crate) salary: Option<SalaryStats>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct WeekCount {
    pub(crate) week_start: String,
    pub(crate) count: u64,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct MarketOverview {
    pub(crate) evidence: CatalogEvidence,
    pub(crate) recent_jobs: u64,
    pub(crate) total: u64,
    pub(crate) with_salary: u64,
    pub(crate) skills: Vec<SkillDemand>,
    pub(crate) soft_skills: Vec<SkillDemand>,
    pub(crate) salary: Option<SalaryStats>,
    pub(crate) by_seniority: Vec<GroupSalary>,
    pub(crate) by_country: Vec<GroupSalary>,
    pub(crate) work_modes: Vec<CountShare>,
    pub(crate) employment_types: Vec<CountShare>,
    pub(crate) top_companies: Vec<CountShare>,
    pub(crate) top_titles: Vec<CountShare>,
    pub(crate) sources: Vec<CountShare>,
    pub(crate) weekly: Vec<WeekCount>,
    pub(crate) generated_at: String,
}

fn db(_: rusqlite::Error) -> IpcError {
    IpcError::Internal
}

fn shares(rows: Vec<(String, u64)>, total: u64) -> Vec<CountShare> {
    rows.into_iter()
        .map(|(key, count)| CountShare {
            share: if total == 0 {
                0.0
            } else {
                count as f64 / total as f64
            },
            key,
            count,
        })
        .collect()
}

fn percentile(sorted: &[f64], fraction: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let position = fraction * (sorted.len() - 1) as f64;
    let lower = position.floor() as usize;
    let upper = position.ceil() as usize;
    let weight = position - lower as f64;
    (sorted[lower] * (1.0 - weight) + sorted[upper] * weight).round()
}

pub(crate) fn salary_stats(rows: &[(f64, String, String)]) -> Option<SalaryStats> {
    if (rows.len() as u64) < MIN_SALARY_SAMPLE {
        return None;
    }
    let mut values = rows.iter().map(|(value, _, _)| *value).collect::<Vec<_>>();
    values.sort_by(f64::total_cmp);
    let mut sources: BTreeMap<String, u64> = BTreeMap::new();
    let mut currencies: BTreeMap<String, u64> = BTreeMap::new();
    for (_, source, currency) in rows {
        *sources.entry(source.clone()).or_default() += 1;
        *currencies.entry(currency.clone()).or_default() += 1;
    }
    let total = rows.len() as u64;
    let mut sources = shares(sources.into_iter().collect(), total);
    sources.sort_by_key(|source| std::cmp::Reverse(source.count));
    let mut currencies = shares(currencies.into_iter().collect(), total);
    currencies.sort_by_key(|currency| std::cmp::Reverse(currency.count));
    Some(SalaryStats {
        sample_size: total,
        p10: percentile(&values, 0.10),
        p25: percentile(&values, 0.25),
        median: percentile(&values, 0.50),
        p75: percentile(&values, 0.75),
        p90: percentile(&values, 0.90),
        mean: (values.iter().sum::<f64>() / values.len() as f64).round(),
        sources,
        currencies,
    })
}

type SalaryRow = (f64, String, String);

/// Freshness and posting dates are properties of the actual filtered sample.
/// A freshly installed seed is not a sync, even when its lifecycle says active.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CatalogEvidence {
    pub(crate) snapshot_jobs: u64,
    pub(crate) snapshot_at: Option<String>,
    pub(crate) stale_jobs: u64,
    pub(crate) dated_jobs: u64,
    pub(crate) earliest_posted_at: Option<String>,
    pub(crate) latest_posted_at: Option<String>,
}

fn evidence_sql(connection: &Connection) -> (&'static str, &'static str) {
    if is_library(connection) {
        (
            "meta.status = 'stale', meta.origin = 'seed' AND meta.last_seen_at IS NULL, meta.first_seen_at",
            "JOIN job_meta AS meta ON meta.job_id = scope.id",
        )
    } else {
        ("0, 1, NULL", "")
    }
}

#[derive(Default)]
struct Observations {
    evidence: CatalogEvidence,
    days: HashMap<String, u64>,
}

impl Observations {
    /// Columns: posting date, stale flag, unverified snapshot flag, first seen.
    fn record(&mut self, row: &rusqlite::Row<'_>, start: usize) -> rusqlite::Result<()> {
        if let Some(day) = row.get::<_, Option<String>>(start)? {
            *self.days.entry(day).or_default() += 1;
        }
        self.evidence.stale_jobs += u64::from(row.get::<_, bool>(start + 1)?);
        if row.get::<_, bool>(start + 2)? {
            self.evidence.snapshot_jobs += 1;
            if self.evidence.snapshot_at.is_none() {
                self.evidence.snapshot_at = row.get(start + 3)?;
            }
        }
        Ok(())
    }

    fn finish(mut self, now: i64) -> (CatalogEvidence, Vec<(i64, u64)>) {
        let posts: Vec<_> = self
            .days
            .into_iter()
            .filter_map(|(date, count)| crate::timeutil::parse_iso8601(&date).map(|ts| (ts, count)))
            .filter(|(ts, _)| *ts <= now)
            .collect();
        self.evidence.dated_jobs = posts.iter().map(|(_, n)| n).sum();
        self.evidence.earliest_posted_at =
            posts.iter().map(|(ts, _)| *ts).min().map(unix_to_rfc3339);
        self.evidence.latest_posted_at = posts.iter().map(|(ts, _)| *ts).max().map(unix_to_rfc3339);
        (self.evidence, posts)
    }
}

fn target_sample(
    connection: &Connection,
    scope: &Scope,
) -> Result<(CatalogEvidence, Vec<SalaryRow>), IpcError> {
    let (flags, join) = evidence_sql(connection);
    let sql = format!(
        "WITH scope AS MATERIALIZED ({})
         SELECT job.salary_usd_year, job.source, coalesce(job.salary_currency, ''),
                substr(job.posted_at, 1, 10), {flags}
         FROM scope JOIN jobs AS job ON job.id = scope.id {join}",
        scope.sql
    );
    let mut statement = connection.prepare(&sql).map_err(db)?;
    let mut rows = statement
        .query(params_from_iter(scope.params.iter()))
        .map_err(db)?;
    let mut observations = Observations::default();
    let mut salaries = Vec::new();
    while let Some(row) = rows.next().map_err(db)? {
        observations.record(row, 3).map_err(db)?;
        if let Some(value) = valid_salary(row.get(0).map_err(db)?) {
            salaries.push((value, row.get(1).map_err(db)?, row.get(2).map_err(db)?));
        }
    }
    Ok((observations.finish(now_unix()).0, salaries))
}

fn valid_salary(value: Option<f64>) -> Option<f64> {
    value.filter(|amount| amount.is_finite() && *amount > 0.0)
}

// Keep one set of salary observations. Each country and level refers to its
// observations by index, including groups with too few salaries to publish.
#[derive(Default)]
struct MarketGroup {
    count: u64,
    salaries: Vec<usize>,
}

impl MarketGroup {
    fn record(&mut self, salary: Option<usize>) {
        self.count += 1;
        if let Some(index) = salary {
            self.salaries.push(index);
        }
    }
}

fn ranked<T>(
    groups: HashMap<String, T>,
    count: impl Fn(&T) -> u64,
    limit: usize,
) -> Vec<(String, T)> {
    let mut rows: Vec<_> = groups
        .into_iter()
        .filter(|(key, _)| !key.is_empty())
        .collect();
    let order = |a: &(String, T), b: &(String, T)| {
        count(&b.1).cmp(&count(&a.1)).then_with(|| a.0.cmp(&b.0))
    };
    if rows.len() > limit {
        rows.select_nth_unstable_by(limit, order);
        rows.truncate(limit);
    }
    rows.sort_unstable_by(order);
    rows
}

fn grouped_salaries(
    groups: HashMap<String, MarketGroup>,
    salaries: &[SalaryRow],
    limit: usize,
) -> Vec<GroupSalary> {
    ranked(groups, |group| group.count, limit)
        .into_iter()
        .map(|(key, group)| {
            let observations: Vec<_> = group
                .salaries
                .iter()
                .map(|&i| salaries[i].clone())
                .collect();
            GroupSalary {
                key,
                count: group.count,
                sample_size: observations.len() as u64,
                salary: salary_stats(&observations),
            }
        })
        .collect()
}

fn skill_demand(
    connection: &Connection,
    scope: &Scope,
    total: u64,
    recent_cutoff: &str,
    generated_at: &str,
    recent_total: u64,
) -> Result<(Vec<SkillDemand>, Vec<SkillDemand>), IpcError> {
    let sql = format!(
        "WITH scope AS MATERIALIZED ({})
         SELECT skill.canonical_name, count(*) AS total,
                sum(CASE WHEN job.posted_at BETWEEN ? AND ? THEN 1 ELSE 0 END) AS recent
         FROM scope
         JOIN jobs AS job ON job.id = scope.id
         JOIN job_skills ON job_skills.job_id = scope.id
         JOIN skills AS skill ON skill.id = job_skills.skill_id
         GROUP BY skill.id
         ORDER BY total DESC, skill.canonical_name",
        scope.sql
    );
    let mut params = scope.params.clone();
    params.push(Value::Text(recent_cutoff.to_owned()));
    params.push(Value::Text(generated_at.to_owned()));
    let mut statement = connection.prepare(&sql).map_err(db)?;
    let rows = statement
        .query_map(params_from_iter(params.iter()), |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, i64>(1)?,
                row.get::<_, i64>(2)?,
            ))
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    let tax = taxonomy();
    // Both lists use the same ordering and population.
    let (mut soft, mut hard): (Vec<_>, Vec<_>) = rows
        .into_iter()
        .map(|(skill, count, recent)| SkillDemand {
            category: tax.category_of(&skill),
            skill,
            count: count as u64,
            share: if total == 0 {
                0.0
            } else {
                count as f64 / total as f64
            },
            recent_share: (recent_total >= 20).then(|| recent as f64 / recent_total as f64),
        })
        .partition(|item| item.category.is_some_and(|category| !category.is_hard()));
    soft.truncate(12);
    hard.truncate(40);
    Ok((hard, soft))
}

fn week_start(seconds: i64) -> i64 {
    let days = seconds.div_euclid(DAY_SECONDS);
    (days - (days + 3).rem_euclid(7)) * DAY_SECONDS
}

pub(crate) fn market_overview(
    connection: &Connection,
    filter: &MarketFilter,
) -> Result<MarketOverview, IpcError> {
    let scope = scope(connection, &filter.query())?;
    let now = now_unix();
    let recent_cutoff = unix_to_rfc3339(now - 30 * DAY_SECONDS);
    let generated_at = unix_to_rfc3339(now);
    let (flags, meta_join) = evidence_sql(connection);
    // Keep skills out of this pass: each job contributes only once.
    let sql = format!(
        "WITH scope AS MATERIALIZED ({})
         SELECT job.salary_usd_year, job.source, coalesce(job.salary_currency, ''),
                coalesce(job.seniority, ''), coalesce(job.country, ''),
                coalesce(job.remote_mode, ''), coalesce(job.employment_type, ''),
                job.company, job.title, substr(job.posted_at, 1, 10), {flags},
                coalesce(job.posted_at BETWEEN ? AND ?, 0)
         FROM scope JOIN jobs AS job ON job.id = scope.id {meta_join}",
        scope.sql
    );
    let mut params = scope.params.clone();
    params.push(Value::Text(recent_cutoff.clone()));
    params.push(Value::Text(generated_at.clone()));
    let mut total = 0;
    let mut recent_total = 0;
    let mut all_salaries = Vec::new();
    let mut seniorities = HashMap::<String, MarketGroup>::new();
    let mut countries = HashMap::<String, MarketGroup>::new();
    let mut modes = HashMap::new();
    let mut employment = HashMap::new();
    let mut companies = HashMap::new();
    let mut titles = HashMap::new();
    let mut sources = HashMap::new();
    let mut observations = Observations::default();
    {
        let mut statement = connection.prepare(&sql).map_err(db)?;
        let mut rows = statement.query(params_from_iter(&params)).map_err(db)?;
        while let Some(row) = rows.next().map_err(db)? {
            total += 1;
            recent_total += u64::from(row.get::<_, bool>(13).map_err(db)?);
            let source = row.get::<_, String>(1).map_err(db)?;
            let salary = if let Some(amount) = valid_salary(row.get(0).map_err(db)?) {
                let index = all_salaries.len();
                all_salaries.push((amount, source.clone(), row.get(2).map_err(db)?));
                Some(index)
            } else {
                None
            };
            seniorities
                .entry(row.get(3).map_err(db)?)
                .or_default()
                .record(salary);
            countries
                .entry(row.get(4).map_err(db)?)
                .or_default()
                .record(salary);
            *modes
                .entry(row.get::<_, String>(5).map_err(db)?)
                .or_default() += 1;
            *employment
                .entry(row.get::<_, String>(6).map_err(db)?)
                .or_default() += 1;
            *companies
                .entry(row.get::<_, String>(7).map_err(db)?)
                .or_default() += 1;
            *titles
                .entry(row.get::<_, String>(8).map_err(db)?)
                .or_default() += 1;
            *sources.entry(source).or_default() += 1;
            observations.record(row, 9).map_err(db)?;
        }
    }
    let (skills, soft_skills) = skill_demand(
        connection,
        &scope,
        total,
        &recent_cutoff,
        &generated_at,
        recent_total,
    )?;
    let top = |groups, limit| shares(ranked(groups, |count| *count, limit), total);
    let with_salary = all_salaries.len() as u64;
    // Anchor the window to the newest posting, including older snapshots.
    let (evidence, posts) = observations.finish(now);
    let latest = posts.iter().map(|(ts, _)| *ts).max().unwrap_or(now);
    let weekly_start = week_start(latest) - 11 * 7 * DAY_SECONDS;
    let mut weekly: BTreeMap<i64, u64> = (0..12)
        .map(|week| (weekly_start + week * 7 * DAY_SECONDS, 0))
        .collect();
    for (ts, count) in posts {
        if let Some(total) = weekly.get_mut(&week_start(ts)) {
            *total += count;
        }
    }
    if evidence.dated_jobs == 0 {
        weekly.clear();
    }
    Ok(MarketOverview {
        evidence,
        recent_jobs: recent_total,
        skills,
        soft_skills,
        salary: salary_stats(&all_salaries),
        by_seniority: grouped_salaries(seniorities, &all_salaries, 12),
        by_country: grouped_salaries(countries, &all_salaries, 15),
        work_modes: top(modes, 3),
        employment_types: top(employment, 7),
        top_companies: top(companies, 15),
        top_titles: top(titles, 15),
        sources: top(sources, 10),
        weekly: weekly
            .into_iter()
            .map(|(week, count)| WeekCount {
                week_start: unix_to_rfc3339(week),
                count,
            })
            .collect(),
        generated_at,
        total,
        with_salary,
    })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct GapSkill {
    pub(crate) skill: String,
    pub(crate) category: Option<SkillCategory>,
    pub(crate) job_count: u64,
    pub(crate) share: f64,
    /// Median salary of target vacancies with the skill relative to those without it.
    pub(crate) salary_premium: Option<f64>,
    pub(crate) salary_sample: u64,
    pub(crate) comparison_sample: u64,
    /// Your skills that most often appear together with this one.
    pub(crate) pairs_with: Vec<String>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct PlanStep {
    pub(crate) phase: u8,
    pub(crate) skill: GapSkill,
    pub(crate) reason: String,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SkillGapReport {
    pub(crate) target_roles: Vec<String>,
    pub(crate) target_jobs: u64,
    pub(crate) evidence: CatalogEvidence,
    pub(crate) coverage_sample: u64,
    pub(crate) salary_sample: u64,
    pub(crate) strengths: Vec<GapSkill>,
    pub(crate) gaps: Vec<GapSkill>,
    pub(crate) plan: Vec<PlanStep>,
    /// Share of target vacancies where you already cover at least 60 % of hard skills.
    pub(crate) coverage_now: f64,
    /// The same share after learning the plan's first-phase skills.
    pub(crate) coverage_after_plan: f64,
    pub(crate) generated_at: String,
}

fn profile_scope(
    connection: &Connection,
    profile: &UserProfile,
) -> Result<Option<Scope>, IpcError> {
    let remote_modes = profile.remote_modes.clone();
    let mut scopes = Vec::new();
    for role in profile.preferred_roles.iter().take(5) {
        let query = SearchQuery {
            text: role.clone(),
            remote_modes: remote_modes.clone(),
            ..SearchQuery::default()
        };
        scopes.push(scope(connection, &query)?);
    }
    if scopes.is_empty() && !profile.skills.is_empty() {
        let skills = profile
            .skills
            .iter()
            .filter(|skill| {
                taxonomy()
                    .category_of(skill)
                    .is_some_and(SkillCategory::is_hard)
            })
            .take(10)
            .map(|skill| taxonomy().canonical_name(skill))
            .collect::<Vec<_>>();
        if !skills.is_empty() {
            scopes.push(scope(
                connection,
                &SearchQuery {
                    skills,
                    remote_modes,
                    ..SearchQuery::default()
                },
            )?);
        }
    }
    Ok(union_scope(scopes))
}

/// Hard skills and annual USD salary of one vacancy.
type ScopedJob = (BTreeSet<String>, Option<f64>);
/// Vacancies, matched vacancies and (salary, source, currency) rows for one title.
type TitleGroup = (u64, u64, Vec<(f64, String, String)>);

/// (job_id → hard skills, salary) for every vacancy in scope.
fn scope_skill_map(
    connection: &Connection,
    scope: &Scope,
) -> Result<HashMap<i64, ScopedJob>, IpcError> {
    let sql = format!(
        "WITH scope AS MATERIALIZED ({})
         SELECT scope.id, skill.canonical_name, job.salary_usd_year
         FROM scope
         JOIN jobs AS job ON job.id = scope.id
         LEFT JOIN job_skills ON job_skills.job_id = scope.id
         LEFT JOIN skills AS skill ON skill.id = job_skills.skill_id",
        scope.sql
    );
    let mut statement = connection.prepare(&sql).map_err(db)?;
    let mut rows = statement
        .query(params_from_iter(scope.params.iter()))
        .map_err(db)?;
    let tax = taxonomy();
    let mut map: HashMap<i64, (BTreeSet<String>, Option<f64>)> = HashMap::new();
    while let Some(row) = rows.next().map_err(db)? {
        let id: i64 = row.get(0).map_err(db)?;
        let skill: Option<String> = row.get(1).map_err(db)?;
        let salary = valid_salary(row.get(2).map_err(db)?);
        let entry = map.entry(id).or_insert_with(|| (BTreeSet::new(), salary));
        if let Some(skill) = skill {
            if tax.category_of(&skill).is_some_and(SkillCategory::is_hard) {
                entry.0.insert(skill);
            }
        }
    }
    Ok(map)
}

fn median(values: &mut [f64]) -> Option<f64> {
    if values.is_empty() {
        return None;
    }
    values.sort_by(f64::total_cmp);
    Some(percentile(values, 0.5))
}

fn coverage_share(
    map: &HashMap<i64, (BTreeSet<String>, Option<f64>)>,
    owned: &HashSet<String>,
) -> f64 {
    let eligible = map
        .values()
        .filter(|(skills, _)| !skills.is_empty())
        .collect::<Vec<_>>();
    if eligible.is_empty() {
        return 0.0;
    }
    let covered = eligible
        .iter()
        .filter(|(skills, _)| {
            let have = skills.iter().filter(|skill| owned.contains(*skill)).count();
            have * 10 >= skills.len() * 6
        })
        .count();
    covered as f64 / eligible.len() as f64
}

pub(crate) fn skill_gap(
    connection: &Connection,
    profile: &UserProfile,
) -> Result<SkillGapReport, IpcError> {
    target_analysis(connection, profile).map(|(report, _)| report)
}

fn target_analysis(
    connection: &Connection,
    profile: &UserProfile,
) -> Result<(SkillGapReport, Vec<SalaryRow>), IpcError> {
    let tax = taxonomy();
    let owned = profile
        .skills
        .iter()
        .map(|skill| tax.canonical_name(skill))
        .filter(|skill| tax.category_of(skill).is_some_and(SkillCategory::is_hard))
        .collect::<HashSet<_>>();
    let empty = SkillGapReport {
        target_roles: profile.preferred_roles.clone(),
        target_jobs: 0,
        evidence: CatalogEvidence::default(),
        coverage_sample: 0,
        salary_sample: 0,
        strengths: Vec::new(),
        gaps: Vec::new(),
        plan: Vec::new(),
        coverage_now: 0.0,
        coverage_after_plan: 0.0,
        generated_at: unix_to_rfc3339(now_unix()),
    };
    let Some(scope) = profile_scope(connection, profile)? else {
        return Ok((empty, Vec::new()));
    };
    let map = scope_skill_map(connection, &scope)?;
    let total = map.len() as u64;
    if total == 0 {
        return Ok((empty, Vec::new()));
    }
    if owned.is_empty() {
        // A target role still gives us a market and salary sample. Without a
        // comparable skill set it gives us neither personal gaps nor coverage.
        let (evidence, salaries) = target_sample(connection, &scope)?;
        return Ok((
            SkillGapReport {
                target_jobs: total,
                evidence,
                salary_sample: salaries.len() as u64,
                ..empty
            },
            salaries,
        ));
    }
    let mut counts: HashMap<String, u64> = HashMap::new();
    let mut pairs: HashMap<String, HashMap<String, u64>> = HashMap::new();
    for (skills, _) in map.values() {
        for skill in skills {
            *counts.entry(skill.clone()).or_default() += 1;
            if !owned.contains(skill) {
                for mine in skills.iter().filter(|other| owned.contains(*other)) {
                    *pairs
                        .entry(skill.clone())
                        .or_default()
                        .entry(mine.clone())
                        .or_default() += 1;
                }
            }
        }
    }
    let describe = |skill: &str, count: u64| -> GapSkill {
        let mut with = Vec::new();
        let mut without = Vec::new();
        for (skills, salary) in map.values() {
            if let Some(salary) = salary {
                if skills.contains(skill) {
                    with.push(*salary);
                } else {
                    without.push(*salary);
                }
            }
        }
        let salary_sample = with.len() as u64;
        let premium = if with.len() >= 10 && without.len() >= 10 {
            match (median(&mut with), median(&mut without)) {
                (Some(with), Some(without)) if without > 0.0 => {
                    Some(((with / without - 1.0) * 1000.0).round() / 1000.0)
                }
                _ => None,
            }
        } else {
            None
        };
        let mut pair_list = pairs
            .get(skill)
            .map(|map| {
                map.iter()
                    .map(|(name, count)| (name.clone(), *count))
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        pair_list.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
        GapSkill {
            skill: skill.to_owned(),
            category: tax.category_of(skill),
            job_count: count,
            share: count as f64 / total as f64,
            salary_premium: premium,
            salary_sample,
            comparison_sample: without.len() as u64,
            pairs_with: pair_list
                .into_iter()
                .take(3)
                .map(|(name, _)| name)
                .collect(),
        }
    };
    let mut ranked = counts.into_iter().collect::<Vec<_>>();
    ranked.sort_by(|left, right| right.1.cmp(&left.1).then(left.0.cmp(&right.0)));
    let strengths = ranked
        .iter()
        .filter(|(skill, _)| owned.contains(skill))
        .take(10)
        .map(|(skill, count)| describe(skill, *count))
        .collect::<Vec<_>>();
    let gaps = ranked
        .iter()
        .filter(|(skill, count)| !owned.contains(skill) && *count * 100 >= total * 3)
        .take(15)
        .map(|(skill, count)| describe(skill, *count))
        .collect::<Vec<_>>();

    let mut plan = Vec::new();
    for gap in gaps.iter().filter(|gap| gap.share >= 0.15).take(3) {
        plan.push(PlanStep {
            phase: 1,
            skill: gap.clone(),
            reason: "high_demand".to_owned(),
        });
    }
    for gap in gaps
        .iter()
        .filter(|gap| gap.share < 0.15 && gap.share >= 0.05 && !gap.pairs_with.is_empty())
        .take(3)
    {
        plan.push(PlanStep {
            phase: 2,
            skill: gap.clone(),
            reason: "pairs_with_your_stack".to_owned(),
        });
    }
    let mut premium = gaps
        .iter()
        .filter(|gap| {
            gap.salary_premium.is_some_and(|value| value >= 0.05)
                && !plan.iter().any(|step| step.skill.skill == gap.skill)
        })
        .cloned()
        .collect::<Vec<_>>();
    premium.sort_by(|left, right| {
        right
            .salary_premium
            .partial_cmp(&left.salary_premium)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    for gap in premium.into_iter().take(2) {
        plan.push(PlanStep {
            phase: 3,
            skill: gap,
            reason: "salary_premium".to_owned(),
        });
    }
    if plan.is_empty() {
        for gap in gaps.iter().take(3) {
            plan.push(PlanStep {
                phase: 1,
                skill: gap.clone(),
                reason: "most_requested".to_owned(),
            });
        }
    }
    let mut after = owned.clone();
    for step in plan.iter().filter(|step| step.phase == 1) {
        after.insert(step.skill.skill.clone());
    }
    let (evidence, salaries) = target_sample(connection, &scope)?;
    Ok((
        SkillGapReport {
            evidence,
            salary_sample: salaries.len() as u64,
            coverage_sample: map
                .values()
                .filter(|(skills, _)| !skills.is_empty())
                .count() as u64,
            target_roles: profile.preferred_roles.clone(),
            target_jobs: total,
            coverage_now: coverage_share(&map, &owned),
            coverage_after_plan: coverage_share(&map, &after),
            strengths,
            gaps,
            plan,
            generated_at: unix_to_rfc3339(now_unix()),
        },
        salaries,
    ))
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Recommendation {
    pub(crate) job: JobSummary,
    pub(crate) score: Option<u8>,
    pub(crate) matched: Vec<String>,
    pub(crate) missing: Vec<String>,
    pub(crate) blockers: u32,
    pub(crate) sample_size: usize,
    pub(crate) snapshot_at: Option<String>,
}

/// Loads the fields matching needs (no description) for many vacancies at once.
fn load_match_inputs(connection: &Connection, ids: &[i64]) -> Result<Vec<JobDetail>, IpcError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let library = is_library(connection);
    let mut details: BTreeMap<i64, JobDetail> = BTreeMap::new();
    for chunk in ids.chunks(400) {
        let placeholders = vec!["?"; chunk.len()].join(", ");
        let (lifecycle, join) = if library {
            (
                "meta.status, meta.first_seen_at, meta.origin, meta.last_seen_at",
                "JOIN job_meta AS meta ON meta.job_id = job.id",
            )
        } else {
            ("NULL, NULL, NULL, NULL", "")
        };
        let sql = format!(
            "SELECT job.id, title, company, location_text, remote_mode, seniority, salary_min, salary_max,
                    salary_currency, salary_period, posted_at, source, attribution, employment_type,
                    salary_usd_year, source_url, apply_url, snapshot_version, country, {lifecycle}
             FROM jobs AS job {join} WHERE job.id IN ({placeholders})"
        );
        let mut statement = connection.prepare(&sql).map_err(db)?;
        let rows = statement
            .query_map(params_from_iter(chunk.iter()), |row| {
                let id: i64 = row.get(0)?;
                let parse_enum =
                    |index: usize| -> rusqlite::Result<Option<String>> { row.get(index) };
                let remote = parse_enum(4)?.and_then(|value| {
                    serde_json::from_value::<RemoteMode>(serde_json::Value::String(value)).ok()
                });
                let seniority = parse_enum(5)?.and_then(|value| {
                    serde_json::from_value::<Seniority>(serde_json::Value::String(value)).ok()
                });
                let employment = parse_enum(13)?.and_then(|value| {
                    serde_json::from_value::<EmploymentType>(serde_json::Value::String(value)).ok()
                });
                let status: Option<String> = row.get(19)?;
                let first_seen: Option<String> = row.get(20)?;
                let origin: Option<String> = row.get(21)?;
                let last_seen_at = row.get(22)?;
                Ok((
                    id,
                    JobDetail {
                        id: JobId::from_i64(id).map_err(|_| rusqlite::Error::InvalidQuery)?,
                        title: row.get(1)?,
                        company: row.get(2)?,
                        location_text: row.get(3)?,
                        remote_mode: remote,
                        seniority,
                        salary_min: row.get(6)?,
                        salary_max: row.get(7)?,
                        salary_currency: row.get(8)?,
                        salary_period: row.get(9)?,
                        posted_at: row.get(10)?,
                        source: row.get(11)?,
                        attribution: row.get(12)?,
                        description: String::new(),
                        skills: Vec::new(),
                        employment_type: employment,
                        salary_usd_year: row.get(14)?,
                        source_url: row.get(15)?,
                        apply_url: row.get(16)?,
                        snapshot_version: row.get(17)?,
                        country: row.get(18)?,
                        lifecycle: status.and_then(|status| JobStatus::parse(&status)).map(
                            |status| crate::search::dto::JobLifecycle {
                                status,
                                origin: origin.unwrap_or_default(),
                                first_seen_at: first_seen.unwrap_or_default(),
                                last_seen_at,
                                closed_at: None,
                                expires_at: None,
                                source_synced_at: None,
                                also_posted_on: Vec::new(),
                            },
                        ),
                    },
                ))
            })
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        details.extend(rows);
        let sql = format!(
            "SELECT job_skills.job_id, skill.canonical_name FROM job_skills
             JOIN skills AS skill ON skill.id = job_skills.skill_id
             WHERE job_skills.job_id IN ({placeholders}) ORDER BY skill.canonical_name"
        );
        let mut statement = connection.prepare(&sql).map_err(db)?;
        let rows = statement
            .query_map(params_from_iter(chunk.iter()), |row| {
                Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?))
            })
            .map_err(db)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(db)?;
        for (id, skill) in rows {
            if let Some(detail) = details.get_mut(&id) {
                detail.skills.push(skill);
            }
        }
    }
    Ok(ids.iter().filter_map(|id| details.remove(id)).collect())
}

/// Ranks the most recent vacancies of the profile's target scope by match score.
pub(crate) fn recommendations(
    connection: &Connection,
    profile: &UserProfile,
    limit: usize,
    exclude: &HashSet<i64>,
) -> Result<Vec<Recommendation>, IpcError> {
    let Some(scope) = profile_scope(connection, profile)? else {
        return Ok(Vec::new());
    };
    let sql = format!(
        "WITH scope AS MATERIALIZED ({}) SELECT scope.id FROM scope JOIN jobs AS job ON job.id = scope.id
         ORDER BY job.posted_at IS NULL, job.posted_at DESC, scope.id DESC LIMIT {}",
        scope.sql, RECOMMENDATION_CANDIDATES.saturating_add(exclude.len())
    );
    let mut statement = connection.prepare(&sql).map_err(db)?;
    let ids = statement
        .query_map(params_from_iter(scope.params.iter()), |row| {
            row.get::<_, i64>(0)
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?
        .into_iter()
        .filter(|id| !exclude.contains(id))
        .take(RECOMMENDATION_CANDIDATES)
        .collect::<Vec<_>>();
    let mut scored = Vec::new();
    for job in load_match_inputs(connection, &ids)? {
        let breakdown = compute_match(profile, &job)?;
        let blockers = breakdown
            .constraints
            .iter()
            .filter(|constraint| {
                constraint.severity == crate::match_score::ConstraintSeverity::Blocker
            })
            .count();
        let summary = crate::emmy::tools::summary(&job);
        let snapshot_at = job
            .lifecycle
            .as_ref()
            .filter(|life| life.origin == "seed" && life.last_seen_at.is_none())
            .map(|life| life.first_seen_at.clone());
        scored.push(Recommendation {
            sample_size: 0, // Set across all measurable candidates before taking the limit.
            snapshot_at,
            score: breakdown.score,
            matched: breakdown.skills.matched.iter().take(6).cloned().collect(),
            missing: breakdown.skills.missing.iter().take(4).cloned().collect(),
            blockers: u32::try_from(blockers).unwrap_or(u32::MAX),
            job: summary,
        });
    }
    scored.sort_by(|left, right| {
        left.score
            .is_none()
            .cmp(&right.score.is_none())
            .then(left.blockers.cmp(&right.blockers))
            .then(right.score.cmp(&left.score))
            .then(right.job.posted_at.cmp(&left.job.posted_at))
    });
    let sample_size = scored.partition_point(|item| item.score.is_some());
    scored.truncate(limit);
    for item in &mut scored {
        item.sample_size = sample_size;
    }
    Ok(scored)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RoleFit {
    pub(crate) title: String,
    pub(crate) job_count: u64,
    pub(crate) fit_share: f64,
    pub(crate) sample_size: u64,
    pub(crate) salary: Option<SalaryStats>,
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct CareerReport {
    pub(crate) role_fits: Vec<RoleFit>,
    pub(crate) salary_for_target: Option<SalaryStats>,
    pub(crate) expected_salary_percentile: Option<f64>,
    pub(crate) gap: SkillGapReport,
}

/// Roles you already fit (vacancies where you cover most hard skills), how your
/// salary expectation compares with the market, and the learning plan.
pub(crate) fn career_report(
    connection: &Connection,
    profile: &UserProfile,
) -> Result<CareerReport, IpcError> {
    let tax = taxonomy();
    let owned = profile
        .skills
        .iter()
        .map(|skill| tax.canonical_name(skill))
        .filter(|skill| tax.category_of(skill).is_some_and(SkillCategory::is_hard))
        .collect::<Vec<_>>();
    let mut role_fits = Vec::new();
    if !owned.is_empty() {
        let scope = scope(
            connection,
            &SearchQuery {
                skills: owned.iter().take(20).cloned().collect(),
                ..SearchQuery::default()
            },
        )?;
        let map = scope_skill_map(connection, &scope)?;
        let owned_set = owned.iter().cloned().collect::<HashSet<_>>();
        let fitting = map
            .iter()
            .filter(|(_, (skills, _))| {
                !skills.is_empty()
                    && skills
                        .iter()
                        .filter(|skill| owned_set.contains(*skill))
                        .count()
                        * 10
                        >= skills.len() * 6
            })
            .map(|(id, _)| *id)
            .collect::<HashSet<_>>();
        let titles = {
            let sql = format!(
                "WITH scope AS MATERIALIZED ({}) SELECT scope.id, job.title_normalized, job.salary_usd_year, job.source, coalesce(job.salary_currency, '')
                 FROM scope JOIN jobs AS job ON job.id = scope.id",
                scope.sql
            );
            let mut statement = connection.prepare(&sql).map_err(db)?;
            let rows = statement
                .query_map(params_from_iter(scope.params.iter()), |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, Option<f64>>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, String>(4)?,
                    ))
                })
                .map_err(db)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(db)?;
            rows
        };
        let mut groups: HashMap<String, TitleGroup> = HashMap::new();
        for (id, title, salary, source, currency) in titles {
            let key = crate::textutil::normalize_title(&title);
            if key.is_empty() {
                continue;
            }
            let entry = groups.entry(key).or_default();
            entry.0 += 1;
            if fitting.contains(&id) {
                entry.1 += 1;
                if let Some(salary) = valid_salary(salary) {
                    entry.2.push((salary, source, currency));
                }
            }
        }
        let mut fits = groups
            .into_iter()
            .filter(|(_, (total, fit, _))| *total >= 3 && *fit >= 2)
            .map(|(title, (total, fit, salaries))| RoleFit {
                title,
                job_count: total,
                fit_share: fit as f64 / total as f64,
                sample_size: salaries.len() as u64,
                salary: salary_stats(&salaries),
            })
            .collect::<Vec<_>>();
        fits.sort_by(|left, right| {
            (right.fit_share * right.job_count as f64)
                .partial_cmp(&(left.fit_share * left.job_count as f64))
                .unwrap_or(std::cmp::Ordering::Equal)
                .then(left.title.cmp(&right.title))
        });
        fits.truncate(8);
        role_fits = fits;
    }
    let (gap, salaries) = target_analysis(connection, profile)?;
    let salary_for_target = salary_stats(&salaries);
    // Use the observed distribution, not interpolation between rounded deciles.
    // Ties get midrank, so a constant sample and an equal expectation yield 50%.
    let expected_salary_percentile = profile
        .salary_min_usd_year
        .zip(salary_for_target.as_ref())
        .map(|(expected, stats)| {
            let rank: f64 = salaries
                .iter()
                .map(|(value, _, _)| match value.total_cmp(&expected) {
                    std::cmp::Ordering::Less => 1.0,
                    std::cmp::Ordering::Equal => 0.5,
                    std::cmp::Ordering::Greater => 0.0,
                })
                .sum();
            (rank * 100.0 / stats.sample_size as f64).round() / 100.0
        });
    Ok(CareerReport {
        role_fits,
        salary_for_target,
        expected_salary_percentile,
        gap,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rusqlite::Connection;

    use super::{
        career_report, market_overview, percentile, recommendations, salary_stats, skill_gap,
        MarketFilter,
    };
    use crate::{
        library::{
            build_from_seed,
            ingest::{upsert_job, IncomingJob, IncomingSalary, IngestContext},
            tests_support::write_seed,
        },
        search::dto::{EmploymentType, RemoteMode, Seniority},
        user::UserProfile,
    };

    fn library() -> (tempfile::TempDir, Connection) {
        let directory = tempfile::tempdir().expect("temp dir");
        let seed = directory.path().join("seed.sqlite");
        write_seed(&seed);
        let path = directory.path().join("library.sqlite");
        build_from_seed(&seed, &path, "1", "2026-07-29T20:30:03Z", &|_| {}).expect("build");
        let connection = Connection::open(&path).expect("open");
        let context =
            IngestContext::new(&connection, "2026-12-10T00:00:00Z".to_owned()).expect("ctx");
        for index in 0..12 {
            let kubernetes = index % 2 == 0;
            let job = IncomingJob {
                source: "greenhouse",
                source_job_id: format!("acme:{}", 100 + index),
                title: "Backend Engineer".to_owned(),
                company: format!("Company {index}"),
                description: format!(
                    "Python and PostgreSQL. {} Strong communication.",
                    if kubernetes {
                        "Kubernetes and Terraform."
                    } else {
                        "Django."
                    }
                ),
                location_text: "Remote".to_owned(),
                country: Some("US".to_owned()),
                city: None,
                remote_mode: Some(RemoteMode::Remote),
                employment_type: Some(EmploymentType::FullTime),
                seniority: Some(Seniority::Senior),
                salary: Some(IncomingSalary {
                    min: Some(
                        if kubernetes { 150_000.0 } else { 120_000.0 } + f64::from(index) * 1000.0,
                    ),
                    max: None,
                    currency: Some("USD".to_owned()),
                    period: Some("year".to_owned()),
                }),
                posted_at: Some(format!("2026-12-{:02}T00:00:00Z", index + 1)),
                expires_at: None,
                source_url: format!("https://job-boards.greenhouse.io/acme/jobs/{}", 100 + index),
                apply_url: None,
                attribution: "Acme via Greenhouse".to_owned(),
                tags: Vec::new(),
            };
            upsert_job(&connection, &context, &job).expect("insert");
        }
        (directory, connection)
    }

    fn profile() -> UserProfile {
        UserProfile {
            preferred_roles: vec!["Backend Engineer".to_owned()],
            seniority: Some(Seniority::Senior),
            skills: vec![
                "Python".to_owned(),
                "PostgreSQL".to_owned(),
                "Django".to_owned(),
            ],
            country: Some("United States".to_owned()),
            city: None,
            remote_modes: vec![RemoteMode::Remote],
            salary_min_usd_year: Some(140_000.0),
            years_experience: Some(7.0),
            headline: None,
            version: 1,
            created_at: "2026-12-01T00:00:00Z".to_owned(),
            updated_at: "2026-12-01T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn percentiles_and_minimum_sample_are_enforced() {
        assert_eq!(percentile(&[10.0, 20.0, 30.0, 40.0], 0.5), 25.0);
        let rows = (1..=4)
            .map(|value| (f64::from(value), "a".to_owned(), "USD".to_owned()))
            .collect::<Vec<_>>();
        assert!(
            salary_stats(&rows).is_none(),
            "fewer than five salaries are not reported"
        );
    }

    #[test]
    fn market_overview_reports_demand_salaries_and_sources() {
        let (_directory, connection) = library();
        let overview = market_overview(
            &connection,
            &MarketFilter {
                role: "backend engineer".to_owned(),
                ..MarketFilter::default()
            },
        )
        .expect("market");
        assert_eq!(overview.total, 12);
        assert_eq!(overview.with_salary, 12);
        let python = overview
            .skills
            .iter()
            .find(|skill| skill.skill == "Python")
            .expect("python demand");
        assert_eq!(python.count, 12);
        assert!((python.share - 1.0).abs() < f64::EPSILON);
        assert!(overview
            .soft_skills
            .iter()
            .any(|skill| skill.skill == "Communication"));
        let salary = overview.salary.expect("salary stats");
        assert_eq!(salary.sample_size, 12);
        assert_eq!(salary.sources[0].key, "greenhouse");
        assert_eq!(overview.by_country[0].key, "US");
        assert_eq!(overview.work_modes[0].key, "remote");
    }

    #[test]
    fn market_counts_each_job_once_and_breaks_ties_by_name() {
        let (_dir, connection) = library();
        let market = market_overview(
            &connection,
            &MarketFilter {
                role: "Backend Engineer".into(),
                ..Default::default()
            },
        )
        .expect("market");
        assert_eq!(market.top_companies[2].key, "Company 10");
        assert_eq!(
            market.top_companies.iter().map(|c| c.count).sum::<u64>(),
            market.total
        );
        assert_eq!(market.by_seniority[0].count, 12);
        assert_eq!(market.by_country[0].salary, market.salary);
        let empty = market_overview(
            &connection,
            &MarketFilter {
                role: "nonexistentvacancy".into(),
                ..Default::default()
            },
        )
        .expect("no matches");
        assert_eq!(empty.total, 0);
        assert!(empty.skills.is_empty() && empty.soft_skills.is_empty());
        assert!(empty.salary.is_none());
        assert!(empty.weekly.iter().all(|week| week.count == 0));
    }

    #[test]
    fn age_is_based_on_posting_not_import_and_snapshots_are_identified() {
        let (_dir, connection) = library();
        connection.execute_batch(
            "UPDATE jobs SET posted_at = '2020-01-01T12:00:00Z' WHERE title = 'Backend Engineer';
             UPDATE job_meta SET origin = 'seed', first_seen_at = '2020-02-02T00:00:00Z', last_seen_at = NULL
               WHERE job_id IN (SELECT id FROM jobs WHERE title = 'Backend Engineer');
             UPDATE job_meta SET status = 'stale' WHERE job_id IN (SELECT id FROM jobs WHERE company = 'Company 0');
             UPDATE job_meta SET status = 'closed' WHERE job_id IN (SELECT id FROM jobs WHERE company = 'Company 1');
             UPDATE jobs SET posted_at = NULL WHERE company = 'Company 2';"
        ).expect("offline sample");
        let market = market_overview(
            &connection,
            &MarketFilter {
                role: "Backend Engineer".into(),
                ..Default::default()
            },
        )
        .expect("market");
        assert_eq!(market.total, 11);
        assert_eq!(market.evidence.snapshot_jobs, 11);
        assert_eq!(market.evidence.stale_jobs, 1);
        assert_eq!(market.evidence.dated_jobs, 10);
        assert_eq!(
            market.evidence.latest_posted_at.as_deref(),
            Some("2020-01-01T00:00:00Z")
        );
        assert_eq!(market.recent_jobs, 0);
        assert_eq!(market.weekly.last().expect("anchored week").count, 10);
        assert!(market.skills.iter().all(|s| s.recent_share.is_none()));
        let career = career_report(&connection, &profile()).expect("report");
        assert_eq!(career.gap.evidence, market.evidence);
        assert_eq!(career.gap.coverage_sample, 11);
        let first = recommendations(&connection, &profile(), 1, &HashSet::new()).expect("first");
        let hidden = first[0].job.id.as_i64().expect("id");
        let items = recommendations(&connection, &profile(), 10, &HashSet::from([hidden]))
            .expect("untracked");
        assert_eq!(items.len(), 10);
        assert!(items.iter().all(|rec| rec.sample_size == 10
            && rec.job.id.as_i64().ok() != Some(hidden)
            && rec.snapshot_at.as_deref() == Some("2020-02-02T00:00:00Z")));
    }

    #[test]
    fn percentile_uses_empirical_ties_and_small_samples_hide_the_median_not_the_count() {
        let (_dir, connection) = library();
        connection.execute_batch(
            "UPDATE jobs SET salary_usd_year = 140000 WHERE title = 'Backend Engineer';
             DELETE FROM job_skills WHERE job_id = (SELECT id FROM jobs WHERE company = 'Company 0');"
        ).expect("equal salaries");
        let mut person = profile();
        let report = career_report(&connection, &person).expect("midpoint");
        assert_eq!(report.expected_salary_percentile, Some(0.5));
        assert_eq!(report.gap.target_jobs, 12);
        assert_eq!(report.gap.coverage_sample, 11);
        person.salary_min_usd_year = Some(200_000.0);
        assert_eq!(
            career_report(&connection, &person)
                .expect("above")
                .expected_salary_percentile,
            Some(1.0)
        );
        connection
            .execute_batch(
                "UPDATE jobs SET salary_usd_year = NULL WHERE title = 'Backend Engineer' AND
             company NOT IN ('Company 0', 'Company 1', 'Company 2', 'Company 3');",
            )
            .expect("sparse salaries");
        let market = market_overview(
            &connection,
            &MarketFilter {
                role: "Backend Engineer".into(),
                ..Default::default()
            },
        )
        .expect("market");
        assert_eq!(market.by_country[0].sample_size, 4);
        assert_eq!(market.with_salary, 4);
        assert!(market.by_country[0].salary.is_none());
        let career = career_report(&connection, &person).expect("career");
        assert_eq!(career.gap.salary_sample, 4);
        assert!(career.expected_salary_percentile.is_none());
    }

    #[test]
    fn unknown_matches_follow_measured_zero_and_do_not_invent_gaps_or_coverage() {
        let (_directory, connection) = library();
        let mut person = profile();
        person.skills.clear();
        person.country = None;
        person.seniority = None;
        person.remote_modes.clear();
        person.salary_min_usd_year = None;
        // These listings still match full-text search, not necessarily the role.
        // The newest one has no comparable title other than its seniority level.
        connection
            .execute_batch(
                "UPDATE jobs SET title = 'Mechanic', description_text = 'Backend Engineer'
                   WHERE company = 'Company 10';
                 UPDATE jobs SET title = 'Senior', description_text = 'Backend Engineer'
                   WHERE company = 'Company 11';",
            )
            .expect("sparse listings");
        let rows = recommendations(&connection, &person, 20, &HashSet::new()).expect("matches");
        assert_eq!(rows.len(), 12);
        assert_eq!(rows[10].score, Some(0));
        assert_eq!(rows[11].score, None);
        assert!(rows.iter().all(|item| item.sample_size == 11
            && item.matched.is_empty()
            && item.missing.is_empty()));
        let page = recommendations(&connection, &person, 1, &HashSet::new()).expect("top match");
        assert_eq!(page[0].sample_size, 11);
        let career = career_report(&connection, &person).expect("no skill data");
        assert_eq!(career.gap.target_jobs, 12);
        assert_eq!(career.gap.salary_sample, 12);
        assert!(career.salary_for_target.is_some());
        assert_eq!(career.gap.coverage_sample, 0);
        assert!(career.gap.gaps.is_empty() && career.gap.plan.is_empty());
        person.skills.push("Rust".into());
        let measured = skill_gap(&connection, &person).expect("comparable skills");
        assert_eq!(measured.coverage_sample, 12);
        assert_eq!(measured.coverage_now, 0.0);
        assert!(!measured.gaps.is_empty());
    }

    #[test]
    fn skill_gap_plan_and_recommendations_use_target_vacancies() {
        let (_directory, connection) = library();
        let report = skill_gap(&connection, &profile()).expect("gap");
        assert_eq!(report.target_jobs, 12);
        let kubernetes = report
            .gaps
            .iter()
            .find(|gap| gap.skill == "Kubernetes")
            .expect("kubernetes gap");
        assert!((kubernetes.share - 0.5).abs() < 1e-9);
        assert!(
            kubernetes.salary_premium.is_none(),
            "six salaries per side are below the evidence threshold"
        );
        assert!(kubernetes.pairs_with.contains(&"Python".to_owned()));
        assert!(report
            .plan
            .iter()
            .any(|step| step.phase == 1 && step.skill.skill == "Kubernetes"));
        assert!(report.coverage_after_plan >= report.coverage_now);
        assert!(report
            .strengths
            .iter()
            .any(|strength| strength.skill == "Python"));

        let recommended =
            recommendations(&connection, &profile(), 5, &HashSet::new()).expect("recommendations");
        assert_eq!(recommended.len(), 5);
        assert!(recommended
            .windows(2)
            .all(|pair| pair[0].score >= pair[1].score || pair[0].blockers < pair[1].blockers));
        assert!(recommended[0].matched.contains(&"Python".to_owned()));

        let career = career_report(&connection, &profile()).expect("career");
        assert!(career
            .role_fits
            .iter()
            .any(|fit| fit.title == "backend engineer"));
        assert!(career.salary_for_target.is_some());
        assert!(career.expected_salary_percentile.is_some());
    }
}
