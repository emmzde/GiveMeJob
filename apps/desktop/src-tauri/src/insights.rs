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
    /// Share of vacancies first seen in the most recent 30 days that ask for the skill.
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

fn query_pairs(
    connection: &Connection,
    sql: &str,
    params: &[Value],
) -> Result<Vec<(String, u64)>, IpcError> {
    let mut statement = connection.prepare(sql).map_err(db)?;
    let rows = statement
        .query_map(params_from_iter(params.iter()), |row| {
            Ok((
                row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                row.get::<_, i64>(1)?,
            ))
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows
        .into_iter()
        .map(|(key, count)| (key, u64::try_from(count).unwrap_or(0)))
        .collect())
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

fn salary_rows(
    connection: &Connection,
    scope: &Scope,
    group: Option<&str>,
) -> Result<Vec<(String, f64, String, String)>, IpcError> {
    let group_sql = group.unwrap_or("''");
    let sql = format!(
        "WITH scope AS MATERIALIZED ({})
         SELECT {group_sql}, job.salary_usd_year, job.source, coalesce(job.salary_currency, 'USD')
         FROM scope JOIN jobs AS job ON job.id = scope.id
         WHERE job.salary_usd_year IS NOT NULL",
        scope.sql
    );
    let mut statement = connection.prepare(&sql).map_err(db)?;
    let rows = statement
        .query_map(params_from_iter(scope.params.iter()), |row| {
            Ok((
                row.get::<_, Option<String>>(0)?.unwrap_or_default(),
                row.get::<_, f64>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
            ))
        })
        .map_err(db)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(db)?;
    Ok(rows)
}

fn grouped_salaries(
    connection: &Connection,
    scope: &Scope,
    column: &str,
    counts: Vec<(String, u64)>,
) -> Result<Vec<GroupSalary>, IpcError> {
    let mut by_group: HashMap<String, Vec<(f64, String, String)>> = HashMap::new();
    for (group, salary, source, currency) in salary_rows(connection, scope, Some(column))? {
        by_group
            .entry(group)
            .or_default()
            .push((salary, source, currency));
    }
    Ok(counts
        .into_iter()
        .map(|(key, count)| GroupSalary {
            salary: by_group.get(&key).and_then(|rows| salary_stats(rows)),
            key,
            count,
        })
        .collect())
}

fn skill_demand(
    connection: &Connection,
    scope: &Scope,
    total: u64,
    soft: bool,
    limit: usize,
) -> Result<Vec<SkillDemand>, IpcError> {
    let recent_cutoff = unix_to_rfc3339(now_unix() - 30 * DAY_SECONDS);
    let library = is_library(connection);
    let recent_join = if library {
        "LEFT JOIN job_meta AS meta ON meta.job_id = scope.id"
    } else {
        ""
    };
    let recent_flag = if library {
        "meta.first_seen_at >= ?"
    } else {
        "0"
    };
    let sql = format!(
        "WITH scope AS MATERIALIZED ({})
         SELECT skill.canonical_name, count(*) AS total,
                sum(CASE WHEN {recent_flag} THEN 1 ELSE 0 END) AS recent
         FROM scope
         {recent_join}
         JOIN job_skills ON job_skills.job_id = scope.id
         JOIN skills AS skill ON skill.id = job_skills.skill_id
         GROUP BY skill.id
         ORDER BY total DESC, skill.canonical_name",
        scope.sql
    );
    let mut params = scope.params.clone();
    if library {
        params.push(Value::Text(recent_cutoff.clone()));
    }
    let recent_total = if library {
        let sql = format!(
            "WITH scope AS MATERIALIZED ({})
             SELECT count(*) FROM scope JOIN job_meta AS meta ON meta.job_id = scope.id WHERE meta.first_seen_at >= ?",
            scope.sql
        );
        let mut recent_params = scope.params.clone();
        recent_params.push(Value::Text(recent_cutoff));
        connection
            .query_row(&sql, params_from_iter(recent_params.iter()), |row| {
                row.get::<_, i64>(0)
            })
            .map_err(db)?
    } else {
        0
    };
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
    Ok(rows
        .into_iter()
        .filter_map(|(skill, count, recent)| {
            let category = tax.category_of(&skill);
            let is_soft = category.is_some_and(|category| !category.is_hard());
            (is_soft == soft).then(|| SkillDemand {
                share: if total == 0 {
                    0.0
                } else {
                    count as f64 / total as f64
                },
                recent_share: (recent_total >= 20).then(|| recent as f64 / recent_total as f64),
                count: u64::try_from(count).unwrap_or(0),
                category,
                skill,
            })
        })
        .take(limit)
        .collect())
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
    let count = |extra: &str| -> Result<u64, IpcError> {
        let sql = format!(
            "WITH scope AS MATERIALIZED ({}) SELECT count(*) FROM scope JOIN jobs AS job ON job.id = scope.id {extra}",
            scope.sql
        );
        connection
            .query_row(&sql, params_from_iter(scope.params.iter()), |row| {
                row.get::<_, i64>(0)
            })
            .map(|value| u64::try_from(value).unwrap_or(0))
            .map_err(db)
    };
    let total = count("")?;
    let with_salary = count("WHERE job.salary_usd_year IS NOT NULL")?;
    let grouped = |expression: &str, limit: usize| -> Result<Vec<(String, u64)>, IpcError> {
        let sql = format!(
            "WITH scope AS MATERIALIZED ({}) SELECT {expression} AS bucket, count(*) AS total
             FROM scope JOIN jobs AS job ON job.id = scope.id
             WHERE {expression} IS NOT NULL AND {expression} <> ''
             GROUP BY bucket ORDER BY total DESC, bucket LIMIT {limit}",
            scope.sql
        );
        query_pairs(connection, &sql, &scope.params)
    };
    let all_salaries = salary_rows(connection, &scope, None)?
        .into_iter()
        .map(|(_, salary, source, currency)| (salary, source, currency))
        .collect::<Vec<_>>();
    let seniority_counts = grouped("job.seniority", 12)?;
    let country_counts = grouped("job.country", 15)?;
    let now = now_unix();
    let weekly_start = week_start(now) - 11 * 7 * DAY_SECONDS;
    let weekly_rows = {
        let library = is_library(connection);
        let date_column = if library {
            "meta.first_seen_at"
        } else {
            "job.posted_at"
        };
        let join = if library {
            "JOIN job_meta AS meta ON meta.job_id = scope.id"
        } else {
            ""
        };
        let sql = format!(
            "WITH scope AS MATERIALIZED ({}) SELECT {date_column}, 1 FROM scope JOIN jobs AS job ON job.id = scope.id {join}
             WHERE {date_column} >= ?",
            scope.sql
        );
        let mut params = scope.params.clone();
        params.push(Value::Text(unix_to_rfc3339(weekly_start)));
        query_pairs(connection, &sql, &params)?
    };
    let mut weekly: BTreeMap<i64, u64> = (0..12)
        .map(|week| (weekly_start + week * 7 * DAY_SECONDS, 0))
        .collect();
    for (timestamp, _) in weekly_rows {
        if let Some(seconds) = crate::timeutil::parse_iso8601(&timestamp) {
            if let Some(count) = weekly.get_mut(&week_start(seconds)) {
                *count += 1;
            }
        }
    }
    Ok(MarketOverview {
        skills: skill_demand(connection, &scope, total, false, 40)?,
        soft_skills: skill_demand(connection, &scope, total, true, 12)?,
        salary: salary_stats(&all_salaries),
        by_seniority: grouped_salaries(connection, &scope, "job.seniority", seniority_counts)?,
        by_country: grouped_salaries(connection, &scope, "job.country", country_counts)?,
        work_modes: shares(grouped("job.remote_mode", 3)?, total),
        employment_types: shares(grouped("job.employment_type", 7)?, total),
        top_companies: shares(grouped("job.company", 15)?, total),
        top_titles: shares(grouped("job.title", 15)?, total),
        sources: shares(grouped("job.source", 10)?, total),
        weekly: weekly
            .into_iter()
            .map(|(week, count)| WeekCount {
                week_start: unix_to_rfc3339(week),
                count,
            })
            .collect(),
        generated_at: unix_to_rfc3339(now),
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
        let salary: Option<f64> = row.get(2).map_err(db)?;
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
    let tax = taxonomy();
    let owned = profile
        .skills
        .iter()
        .map(|skill| tax.canonical_name(skill))
        .collect::<HashSet<_>>();
    let empty = SkillGapReport {
        target_roles: profile.preferred_roles.clone(),
        target_jobs: 0,
        strengths: Vec::new(),
        gaps: Vec::new(),
        plan: Vec::new(),
        coverage_now: 0.0,
        coverage_after_plan: 0.0,
        generated_at: unix_to_rfc3339(now_unix()),
    };
    let Some(scope) = profile_scope(connection, profile)? else {
        return Ok(empty);
    };
    let map = scope_skill_map(connection, &scope)?;
    let total = map.len() as u64;
    if total == 0 {
        return Ok(empty);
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
    Ok(SkillGapReport {
        target_roles: profile.preferred_roles.clone(),
        target_jobs: total,
        coverage_now: coverage_share(&map, &owned),
        coverage_after_plan: coverage_share(&map, &after),
        strengths,
        gaps,
        plan,
        generated_at: unix_to_rfc3339(now_unix()),
    })
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Recommendation {
    pub(crate) job: JobSummary,
    pub(crate) score: u8,
    pub(crate) matched: Vec<String>,
    pub(crate) missing: Vec<String>,
    pub(crate) blockers: u32,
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
        let status = if library {
            "(SELECT status FROM job_meta WHERE job_id = job.id)"
        } else {
            "NULL"
        };
        let first_seen = if library {
            "(SELECT first_seen_at FROM job_meta WHERE job_id = job.id)"
        } else {
            "NULL"
        };
        let sql = format!(
            "SELECT id, title, company, location_text, remote_mode, seniority, salary_min, salary_max,
                    salary_currency, salary_period, posted_at, source, attribution, employment_type,
                    salary_usd_year, source_url, apply_url, snapshot_version, country, {status}, {first_seen}
             FROM jobs AS job WHERE id IN ({placeholders})"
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
                                origin: String::new(),
                                first_seen_at: first_seen.unwrap_or_default(),
                                last_seen_at: None,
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
         ORDER BY job.posted_at IS NULL, job.posted_at DESC, scope.id DESC LIMIT {RECOMMENDATION_CANDIDATES}",
        scope.sql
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
        scored.push(Recommendation {
            score: breakdown.score,
            matched: breakdown.skills.matched.iter().take(6).cloned().collect(),
            missing: breakdown.skills.missing.iter().take(4).cloned().collect(),
            blockers: u32::try_from(blockers).unwrap_or(u32::MAX),
            job: summary,
        });
    }
    scored.sort_by(|left, right| {
        left.blockers
            .cmp(&right.blockers)
            .then(right.score.cmp(&left.score))
            .then(right.job.posted_at.cmp(&left.job.posted_at))
    });
    scored.truncate(limit);
    Ok(scored)
}

#[derive(Debug, Clone, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct RoleFit {
    pub(crate) title: String,
    pub(crate) job_count: u64,
    pub(crate) fit_share: f64,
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
                "WITH scope AS MATERIALIZED ({}) SELECT scope.id, job.title_normalized, job.salary_usd_year, job.source, coalesce(job.salary_currency, 'USD')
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
                if let Some(salary) = salary {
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
    let salary_for_target = match profile_scope(connection, profile)? {
        Some(scope) => {
            let rows = salary_rows(connection, &scope, None)?
                .into_iter()
                .map(|(_, salary, source, currency)| (salary, source, currency))
                .collect::<Vec<_>>();
            salary_stats(&rows)
        }
        None => None,
    };
    let expected_salary_percentile = match (profile.salary_min_usd_year, &salary_for_target) {
        (Some(expected), Some(stats)) => {
            let points = [
                (0.10, stats.p10),
                (0.25, stats.p25),
                (0.50, stats.median),
                (0.75, stats.p75),
                (0.90, stats.p90),
            ];
            let mut percentile = if expected <= stats.p10 { 0.10 } else { 0.90 };
            for window in points.windows(2) {
                let ((low_p, low_v), (high_p, high_v)) = (window[0], window[1]);
                if expected >= low_v && expected <= high_v && high_v > low_v {
                    percentile = low_p + (expected - low_v) / (high_v - low_v) * (high_p - low_p);
                }
            }
            Some((percentile * 100.0).round() / 100.0)
        }
        _ => None,
    };
    Ok(CareerReport {
        role_fits,
        salary_for_target,
        expected_salary_percentile,
        gap: skill_gap(connection, profile)?,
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
