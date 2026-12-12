//! Upserting vacancies from the sync engine into the live library.

use std::collections::{HashMap, HashSet};

use rusqlite::{params, Connection, OptionalExtension};
use sha2::{Digest, Sha256};
use unicode_normalization::UnicodeNormalization;

use super::{board_key_for, dedup_key, deduplicate_key, fx::FxTable};
use crate::{
    search::dto::{EmploymentType, RemoteMode, Seniority},
    skills::taxonomy,
};

/// Well-known public ATS boards tracked out of the box, verified to respond.
pub(crate) const CURATED_BOARDS: &[(&str, &str, &str)] = &[
    ("ashby", "openai", "OpenAI"),
    ("ashby", "linear", "Linear"),
    ("ashby", "ramp", "Ramp"),
    ("ashby", "notion", "Notion"),
    ("ashby", "supabase", "Supabase"),
    ("ashby", "posthog", "PostHog"),
    ("ashby", "replit", "Replit"),
    ("ashby", "perplexity", "Perplexity"),
    ("ashby", "elevenlabs", "ElevenLabs"),
    ("ashby", "cohere", "Cohere"),
    ("ashby", "sentry", "Sentry"),
    ("ashby", "n8n", "n8n"),
    ("ashby", "lovable", "Lovable"),
    ("greenhouse", "stripe", "Stripe"),
    ("greenhouse", "figma", "Figma"),
    ("greenhouse", "cloudflare", "Cloudflare"),
    ("greenhouse", "datadog", "Datadog"),
    ("greenhouse", "gitlab", "GitLab"),
    ("greenhouse", "discord", "Discord"),
    ("greenhouse", "duolingo", "Duolingo"),
    ("greenhouse", "reddit", "Reddit"),
    ("greenhouse", "coinbase", "Coinbase"),
    ("greenhouse", "dropbox", "Dropbox"),
    ("greenhouse", "airbnb", "Airbnb"),
    ("greenhouse", "databricks", "Databricks"),
    ("greenhouse", "mozilla", "Mozilla"),
    ("greenhouse", "elastic", "Elastic"),
    ("greenhouse", "grafanalabs", "Grafana Labs"),
    ("greenhouse", "twilio", "Twilio"),
    ("greenhouse", "asana", "Asana"),
    ("greenhouse", "brex", "Brex"),
    ("lever", "palantir", "Palantir"),
];

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IncomingSalary {
    pub(crate) min: Option<f64>,
    pub(crate) max: Option<f64>,
    pub(crate) currency: Option<String>,
    pub(crate) period: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct IncomingJob {
    pub(crate) source: &'static str,
    pub(crate) source_job_id: String,
    pub(crate) title: String,
    pub(crate) company: String,
    pub(crate) description: String,
    pub(crate) location_text: String,
    pub(crate) country: Option<String>,
    pub(crate) city: Option<String>,
    pub(crate) remote_mode: Option<RemoteMode>,
    pub(crate) employment_type: Option<EmploymentType>,
    pub(crate) seniority: Option<Seniority>,
    pub(crate) salary: Option<IncomingSalary>,
    pub(crate) posted_at: Option<String>,
    pub(crate) expires_at: Option<String>,
    pub(crate) source_url: String,
    pub(crate) apply_url: Option<String>,
    pub(crate) attribution: String,
    /// Structured tags supplied by the source (categories, stack tags).
    pub(crate) tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpsertOutcome {
    Added(i64),
    Updated(i64),
    Unchanged(i64),
    Skipped,
}

impl UpsertOutcome {
    pub(crate) fn job_id(self) -> Option<i64> {
        match self {
            Self::Added(id) | Self::Updated(id) | Self::Unchanged(id) => Some(id),
            Self::Skipped => None,
        }
    }
}

pub(crate) struct IngestContext {
    skill_ids: HashMap<String, i64>,
    fx: FxTable,
    now: String,
}

impl IngestContext {
    pub(crate) fn new(connection: &Connection, now: String) -> rusqlite::Result<Self> {
        let mut statement = connection.prepare("SELECT canonical_name, id FROM skills")?;
        let skill_ids = statement
            .query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?))
            })?
            .collect::<Result<HashMap<_, _>, _>>()?;
        Ok(Self {
            skill_ids,
            fx: FxTable::load(connection),
            now,
        })
    }
}

fn normalize_search(value: &str) -> String {
    value
        .nfkc()
        .collect::<String>()
        .to_lowercase()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

fn clip(value: &str, limit: usize) -> String {
    let trimmed = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if trimmed.chars().count() <= limit {
        trimmed
    } else {
        trimmed.chars().take(limit).collect()
    }
}

fn valid_http_url(value: &str) -> bool {
    reqwest::Url::parse(value)
        .ok()
        .is_some_and(|url| matches!(url.scheme(), "https" | "http") && url.host_str().is_some())
}

fn content_hash(job: &IncomingJob) -> String {
    let mut hasher = Sha256::new();
    for part in [
        job.title.as_str(),
        job.company.as_str(),
        job.location_text.as_str(),
        job.description.as_str(),
        job.posted_at.as_deref().unwrap_or_default(),
        job.apply_url.as_deref().unwrap_or_default(),
        job.source_url.as_str(),
        job.attribution.as_str(),
        job.country.as_deref().unwrap_or_default(),
        job.city.as_deref().unwrap_or_default(),
        job.remote_mode.map(RemoteMode::as_str).unwrap_or_default(),
        job.employment_type
            .map(EmploymentType::as_str)
            .unwrap_or_default(),
        job.seniority.map(Seniority::as_str).unwrap_or_default(),
    ] {
        hasher.update(part.as_bytes());
        hasher.update([0x1f]);
    }
    for tag in &job.tags {
        hasher.update(tag.as_bytes());
        hasher.update([0x1f]);
    }
    if let Some(salary) = &job.salary {
        hasher.update(format!(
            "{:?}{:?}{:?}{:?}",
            salary.min, salary.max, salary.currency, salary.period
        ));
    }
    format!("{:x}", hasher.finalize())
}

/// A fresh install may restore saved references from a different catalog. Keep
/// synced IDs disjoint from v1 rowids and stable across rebuilds and feed order.
/// The 53-bit range also round-trips through JavaScript numbers. A collision
/// fails the insert instead of silently binding a saved reference to another job.
fn synced_id(job: &IncomingJob) -> i64 {
    let mut digest = Sha256::new();
    digest.update(job.source.as_bytes());
    digest.update([0]);
    digest.update(job.source_job_id.as_bytes());
    let bytes = digest.finalize();
    let mut identity = [0_u8; 8];
    identity.copy_from_slice(&bytes[..8]);
    const START: i64 = 1_i64 << 52;
    START | (i64::from_be_bytes(identity) & (START - 1))
}

fn job_skills(job: &IncomingJob) -> Vec<String> {
    let tax = taxonomy();
    let mut names = tax.extract_names(&format!("{}\n{}", job.title, job.description));
    for tag in &job.tags {
        if let Some(skill) = tax.canonicalize(tag) {
            if !names.contains(&skill.name) {
                names.push(skill.name.clone());
            }
        }
    }
    names
}

struct ExistingJob {
    id: i64,
    previous_hash: Option<String>,
    old_key: Option<String>,
    source: String,
    status: Option<String>,
}

/// Inserts or refreshes one vacancy. The caller owns the surrounding transaction.
pub(crate) fn upsert_job(
    connection: &Connection,
    context: &IngestContext,
    job: &IncomingJob,
) -> rusqlite::Result<UpsertOutcome> {
    let title = clip(&job.title, 300);
    let company = clip(&job.company, 200);
    if title.is_empty()
        || company.is_empty()
        || job.source_job_id.trim().is_empty()
        || !valid_http_url(&job.source_url)
    {
        return Ok(UpsertOutcome::Skipped);
    }
    let apply_url = job.apply_url.clone().filter(|url| valid_http_url(url));
    let hash = content_hash(job);
    let existing = connection
        .query_row(
            "SELECT job.id, meta.content_hash, meta.dedup_key, job.source, meta.status FROM jobs AS job
             LEFT JOIN job_meta AS meta ON meta.job_id = job.id
             WHERE (job.source = ?1 AND job.source_job_id = ?2) OR job.source_url = ?3
             ORDER BY (job.source = ?1 AND job.source_job_id = ?2) DESC
             LIMIT 1",
            params![job.source, job.source_job_id, job.source_url],
            |row| Ok(ExistingJob {
                id: row.get(0)?,
                previous_hash: row.get(1)?,
                old_key: row.get(2)?,
                source: row.get(3)?,
                status: row.get(4)?,
            }),
        )
        .optional()?;
    let board_key = board_key_for(job.source, &job.source_job_id);
    let salary = job.salary.clone();
    let salary_usd_year = salary.as_ref().and_then(|value| {
        context.fx.annual_usd(
            value.min,
            value.max,
            value.currency.as_deref(),
            value.period.as_deref(),
        )
    });

    let key = dedup_key(&title, &company, job.country.as_deref(), &job.location_text);
    if let Some(ExistingJob {
        id,
        previous_hash,
        old_key,
        source,
        status,
    }) = existing
    {
        if source != job.source {
            // Never overwrite or re-confirm a different provider's attribution.
            return Ok(UpsertOutcome::Skipped);
        }
        // A legacy row has no content hash until its first *actual* refresh.
        let changed = previous_hash.as_deref() != Some(hash.as_str());
        if changed {
            let skills = job_skills(job);
            connection.execute(
                "UPDATE jobs SET title = ?1, title_normalized = ?2, company = ?3, company_normalized = ?4,
                   description_text = ?5, seniority = ?6, employment_type = ?7, remote_mode = ?8,
                   country = ?9, city = ?10, location_text = ?11, salary_min = ?12, salary_max = ?13,
                   salary_currency = ?14, salary_period = ?15, salary_usd_year = ?16,
                   posted_at = CASE WHEN source = 'himalayas' THEN NULL ELSE coalesce(?17, posted_at) END,
                   apply_url = ?18, skills_text = ?19, search_aliases = ?20,
                   source_url = ?22, attribution = ?23, source_job_id = ?24, snapshot_version = 'sync'
                 WHERE id = ?21",
                params![
                    title,
                    normalize_search(&title),
                    company,
                    normalize_search(&company),
                    job.description,
                    job.seniority.map(Seniority::as_str),
                    job.employment_type.map(EmploymentType::as_str),
                    job.remote_mode.map(RemoteMode::as_str),
                    job.country,
                    job.city,
                    job.location_text,
                    salary.as_ref().and_then(|value| value.min),
                    salary.as_ref().and_then(|value| value.max),
                    salary.as_ref().and_then(|value| value.currency.clone()),
                    salary.as_ref().and_then(|value| value.period.clone()),
                    salary_usd_year,
                    job.posted_at,
                    apply_url,
                    skills.join(" "),
                    skills.iter().map(|name| name.to_lowercase()).collect::<Vec<_>>().join(" "),
                    id,
                    job.source_url,
                    clip(&job.attribution, 200),
                    job.source_job_id,
                ],
            )?;
            replace_job_skills(connection, context, id, &skills)?;
        }
        connection.execute(
            "INSERT INTO job_meta(job_id, status, origin, dedup_key, board_key, first_seen_at, last_seen_at, expires_at, content_hash)
             VALUES (?1, 'active', 'sync', ?2, ?3, ?4, ?4, ?5, ?6)
             ON CONFLICT(job_id) DO UPDATE SET
               status = 'active', closed_at = NULL, last_seen_at = ?4,
               expires_at = ?5, content_hash = ?6, dedup_key = ?2, board_key = ?3",
            params![
                id,
                key,
                board_key,
                context.now,
                job.expires_at,
                hash
            ],
        )?;
        if let Some(old_key) = old_key.as_deref().filter(|old| *old != key) {
            deduplicate_key(connection, old_key).map_err(|_| rusqlite::Error::InvalidQuery)?;
        }
        if changed || status.as_deref() != Some("active") {
            deduplicate_key(connection, &key).map_err(|_| rusqlite::Error::InvalidQuery)?;
        }
        return Ok(if changed {
            UpsertOutcome::Updated(id)
        } else {
            UpsertOutcome::Unchanged(id)
        });
    }

    let skills = job_skills(job);
    connection.execute(
        "INSERT INTO jobs (
           source_job_id, title, title_normalized, company, company_normalized, description_text,
           seniority, employment_type, remote_mode, country, city, location_text, salary_min, salary_max,
           salary_currency, salary_period, salary_usd_year, posted_at, source, source_url, apply_url,
           attribution, skills_text, search_aliases, snapshot_version, id
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18, ?19, ?20, ?21, ?22, ?23, ?24, 'sync', ?25)",
        params![
            job.source_job_id,
            title,
            normalize_search(&title),
            company,
            normalize_search(&company),
            job.description,
            job.seniority.map(Seniority::as_str),
            job.employment_type.map(EmploymentType::as_str),
            job.remote_mode.map(RemoteMode::as_str),
            job.country,
            job.city,
            job.location_text,
            salary.as_ref().and_then(|value| value.min),
            salary.as_ref().and_then(|value| value.max),
            salary.as_ref().and_then(|value| value.currency.clone()),
            salary.as_ref().and_then(|value| value.period.clone()),
            salary_usd_year,
            job.posted_at,
            job.source,
            job.source_url,
            apply_url,
            clip(&job.attribution, 200),
            skills.join(" "),
            skills.iter().map(|name| name.to_lowercase()).collect::<Vec<_>>().join(" "),
            synced_id(job),
        ],
    )?;
    let id = connection.last_insert_rowid();
    replace_job_skills(connection, context, id, &skills)?;
    connection.execute(
        "INSERT INTO job_meta(job_id, status, origin, dedup_key, board_key, first_seen_at, last_seen_at, expires_at, content_hash)
         VALUES (?1, 'active', 'sync', ?2, ?3, ?4, ?4, ?5, ?6)",
        params![id, key, board_key, context.now, job.expires_at, hash],
    )?;
    let siblings: i64 = connection.query_row(
        "SELECT count(*) FROM job_meta WHERE dedup_key = ?1 AND job_id <> ?2",
        params![key, id],
        |row| row.get(0),
    )?;
    if siblings > 0 {
        deduplicate_key(connection, &key).map_err(|_| rusqlite::Error::InvalidQuery)?;
    }
    Ok(UpsertOutcome::Added(id))
}

fn replace_job_skills(
    connection: &Connection,
    context: &IngestContext,
    job_id: i64,
    skills: &[String],
) -> rusqlite::Result<()> {
    connection.execute("DELETE FROM job_skills WHERE job_id = ?1", [job_id])?;
    let mut insert = connection
        .prepare_cached("INSERT OR IGNORE INTO job_skills(job_id, skill_id) VALUES (?1, ?2)")?;
    for name in skills {
        if let Some(skill_id) = context.skill_ids.get(name) {
            insert.execute(params![job_id, skill_id])?;
        }
    }
    Ok(())
}

/// Closes every open vacancy of a fully listed board that the listing no longer
/// contains. Returns the number of vacancies closed.
pub(crate) fn close_missing(
    connection: &Connection,
    board_key: &str,
    seen: &HashSet<i64>,
    now: &str,
) -> rusqlite::Result<u64> {
    let open = {
        let mut statement = connection
            .prepare("SELECT job_id FROM job_meta WHERE board_key = ?1 AND status <> 'closed'")?;
        let rows = statement
            .query_map([board_key], |row| row.get::<_, i64>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        rows
    };
    let mut closed = 0;
    for job_id in open {
        if !seen.contains(&job_id) {
            closed += connection.execute(
                "UPDATE job_meta SET status = 'closed', closed_at = ?1 WHERE job_id = ?2",
                params![now, job_id],
            )? as u64;
        }
    }
    Ok(closed)
}

/// Best-effort seniority inference from a job title.
pub(crate) fn infer_seniority(title: &str) -> Option<Seniority> {
    let lower = format!(
        " {} ",
        title
            .to_lowercase()
            .replace(['-', ',', '/', '(', ')', '|'], " ")
    );
    let has = |words: &[&str]| {
        words
            .iter()
            .any(|word| lower.contains(&format!(" {word} ")))
    };
    if has(&[
        "intern",
        "internship",
        "trainee",
        "praktikum",
        "werkstudent",
        "стажёр",
        "стажер",
    ]) {
        Some(Seniority::Intern)
    } else if has(&[
        "chief",
        "cto",
        "ceo",
        "cfo",
        "coo",
        "cmo",
        "vp",
        "vice president",
        "head of",
    ]) {
        Some(Seniority::Executive)
    } else if has(&["director"]) {
        Some(Seniority::Director)
    } else if has(&["principal", "distinguished"]) {
        Some(Seniority::Principal)
    } else if has(&["staff"]) {
        Some(Seniority::Staff)
    } else if has(&["lead", "tech lead", "team lead", "тимлид", "ведущий"]) {
        Some(Seniority::Lead)
    } else if has(&["manager", "менеджер", "руководитель"]) {
        Some(Seniority::Manager)
    } else if has(&["senior", "sr", "sr.", "старший", "iii", "iv"]) {
        Some(Seniority::Senior)
    } else if has(&[
        "junior",
        "jr",
        "jr.",
        "entry level",
        "graduate",
        "младший",
        "associate",
    ]) {
        Some(Seniority::Junior)
    } else if has(&["middle", "mid", "mid level", "ii"]) {
        Some(Seniority::Middle)
    } else {
        None
    }
}

pub(crate) fn parse_employment_type(value: &str) -> Option<EmploymentType> {
    let lower = value.to_lowercase().replace(['_', '-'], " ");
    if lower.contains("intern") || lower.contains("praktikum") {
        Some(EmploymentType::Internship)
    } else if lower.contains("part") || lower.contains("teilzeit") {
        Some(EmploymentType::PartTime)
    } else if lower.contains("contract")
        || lower.contains("freelance")
        || lower.contains("contractor")
    {
        Some(EmploymentType::Contract)
    } else if lower.contains("temp")
        || lower.contains("befristet") && !lower.contains("unbefristet")
    {
        Some(EmploymentType::Temporary)
    } else if lower.contains("volunteer") {
        Some(EmploymentType::Volunteer)
    } else if lower.contains("full")
        || lower.contains("permanent")
        || lower.contains("vollzeit")
        || lower.contains("unbefristet")
    {
        Some(EmploymentType::FullTime)
    } else {
        None
    }
}

pub(crate) fn parse_remote_mode(value: &str) -> Option<RemoteMode> {
    let lower = value.to_lowercase();
    if lower.contains("hybrid") {
        Some(RemoteMode::Hybrid)
    } else if lower.contains("remote") || lower.contains("anywhere") || lower.contains("worldwide")
    {
        Some(RemoteMode::Remote)
    } else if lower.contains("on site")
        || lower.contains("onsite")
        || lower.contains("on-site")
        || lower.contains("office")
    {
        Some(RemoteMode::Onsite)
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;

    use rusqlite::Connection;

    use super::{
        close_missing, infer_seniority, parse_employment_type, upsert_job, IncomingJob,
        IncomingSalary, IngestContext, UpsertOutcome,
    };
    use crate::{
        library::{build_from_seed, open_writable, tests_support::write_seed},
        search::dto::{EmploymentType, RemoteMode, Seniority},
    };

    fn library() -> (tempfile::TempDir, Connection) {
        let directory = tempfile::tempdir().expect("temp dir");
        let seed = directory.path().join("seed.sqlite");
        write_seed(&seed);
        let path = directory.path().join("library.sqlite");
        build_from_seed(&seed, &path, "1", "2026-07-29T20:30:03Z", &|_| {}).expect("build");
        let connection = open_writable(&path).expect("open");
        (directory, connection)
    }

    fn incoming(id: &str, title: &str) -> IncomingJob {
        IncomingJob {
            source: "greenhouse",
            source_job_id: format!("acme:{id}"),
            title: title.to_owned(),
            company: "Acme".to_owned(),
            description: "We use Rust, Kubernetes and Terraform.".to_owned(),
            location_text: "Berlin, Germany".to_owned(),
            country: Some("DE".to_owned()),
            city: Some("Berlin".to_owned()),
            remote_mode: Some(RemoteMode::Hybrid),
            employment_type: Some(EmploymentType::FullTime),
            seniority: Some(Seniority::Senior),
            salary: Some(IncomingSalary {
                min: Some(80_000.0),
                max: Some(100_000.0),
                currency: Some("EUR".to_owned()),
                period: Some("year".to_owned()),
            }),
            posted_at: Some("2026-12-10T10:00:00Z".to_owned()),
            expires_at: None,
            source_url: format!("https://job-boards.greenhouse.io/acme/jobs/{id}"),
            apply_url: None,
            attribution: "Acme via Greenhouse".to_owned(),
            tags: vec!["Go".to_owned()],
        }
    }

    #[test]
    fn new_vacancies_are_inserted_searchable_and_skill_tagged() {
        let (_directory, connection) = library();
        let context =
            IngestContext::new(&connection, "2026-12-11T00:00:00Z".to_owned()).expect("ctx");
        let outcome = upsert_job(
            &connection,
            &context,
            &incoming("10", "Senior Platform Engineer"),
        )
        .expect("upsert");
        let UpsertOutcome::Added(id) = outcome else {
            panic!("expected insert, got {outcome:?}")
        };
        let fts: i64 = connection
            .query_row(
                "SELECT count(*) FROM jobs_fts WHERE jobs_fts MATCH 'terraform'",
                [],
                |row| row.get(0),
            )
            .expect("fts");
        assert_eq!(fts, 1);
        let skills: Vec<String> = connection
            .prepare("SELECT s.canonical_name FROM job_skills js JOIN skills s ON s.id = js.skill_id WHERE js.job_id = ?1 ORDER BY 1")
            .expect("prepare")
            .query_map([id], |row| row.get(0))
            .expect("query")
            .collect::<Result<_, _>>()
            .expect("rows");
        assert_eq!(skills, ["Go", "Kubernetes", "Rust", "Terraform"]);
        let usd: Option<f64> = connection
            .query_row(
                "SELECT salary_usd_year FROM jobs WHERE id = ?1",
                [id],
                |row| row.get(0),
            )
            .expect("salary");
        assert!(usd.is_some_and(|value| value > 90_000.0));

        let again = upsert_job(
            &connection,
            &context,
            &incoming("10", "Senior Platform Engineer"),
        )
        .expect("again");
        assert_eq!(again, UpsertOutcome::Unchanged(id));
        let changed = upsert_job(
            &connection,
            &context,
            &incoming("10", "Staff Platform Engineer"),
        )
        .expect("changed");
        assert_eq!(changed, UpsertOutcome::Updated(id));
    }

    #[test]
    fn ambiguous_duplicates_split_on_changed_title_and_keep_source_identity() {
        let (_directory, connection) = library();
        let context = IngestContext::new(&connection, "2026-12-11T00:00:00Z".to_owned()).unwrap();
        let mut first = incoming("201", "Data Engineer");
        first.posted_at = None;
        let id = upsert_job(&connection, &context, &first)
            .unwrap()
            .job_id()
            .unwrap();
        let mut second = incoming("202", "Data Engineer");
        let second_id = upsert_job(&connection, &context, &second)
            .unwrap()
            .job_id()
            .unwrap();
        assert_ne!(id, second_id);
        assert_eq!(id, super::synced_id(&first));
        assert!((1_i64 << 52..1_i64 << 53).contains(&id));
        let hidden = || {
            connection.query_row(
            "SELECT count(*) FROM job_meta WHERE job_id IN (?1,?2) AND duplicate_of IS NOT NULL",
            [id,second_id], |row| row.get::<_, i64>(0),
        ).unwrap()
        };
        assert_eq!(hidden(), 1);
        second.description = "Another opening in the same team".to_owned();
        upsert_job(&connection, &context, &second).unwrap();
        assert_eq!(
            hidden(),
            0,
            "matching titles are not enough for distinct source IDs"
        );
        second.description = first.description.clone();
        second.location_text = "Munich, Germany".to_owned();
        second.city = Some("Munich".to_owned());
        upsert_job(&connection, &context, &second).unwrap();
        assert_eq!(
            hidden(),
            0,
            "don't merge different cities in the same country"
        );
        second.location_text = first.location_text.clone();
        second.city = first.city.clone();
        upsert_job(&connection, &context, &second).unwrap();
        assert_eq!(hidden(), 1);
        second.title = "Staff Engineer".to_owned();
        second.source_url.push_str("?updated=1");
        assert_eq!(
            upsert_job(&connection, &context, &second).unwrap(),
            UpsertOutcome::Updated(second_id)
        );
        assert_eq!(hidden(), 0);
        let date: Option<String> = connection
            .query_row("SELECT posted_at FROM jobs WHERE id=?1", [id], |r| r.get(0))
            .unwrap();
        assert_eq!(
            date, None,
            "first seen must not become a fake publication date"
        );
        let link: String = connection
            .query_row(
                "SELECT source_url FROM jobs WHERE id=?1",
                [second_id],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(link, second.source_url);
    }

    #[test]
    fn first_live_confirmation_refreshes_seed_content_and_missing_ones_close() {
        let (_directory, connection) = library();
        let context =
            IngestContext::new(&connection, "2026-12-11T00:00:00Z".to_owned()).expect("ctx");
        let mut seed = incoming("1", "Senior Python Engineer");
        seed.source_url = "https://job-boards.greenhouse.io/acme/jobs/1".to_owned();
        let outcome = upsert_job(&connection, &context, &seed).expect("confirm");
        assert_eq!(outcome, UpsertOutcome::Updated(1));
        let description: String = connection
            .query_row("SELECT description_text FROM jobs WHERE id = 1", [], |r| {
                r.get(0)
            })
            .expect("live description");
        assert_eq!(description, seed.description);
        assert_eq!(
            upsert_job(&connection, &context, &seed).expect("repeat"),
            UpsertOutcome::Unchanged(1)
        );
        let status: String = connection
            .query_row("SELECT status FROM job_meta WHERE job_id = 1", [], |row| {
                row.get(0)
            })
            .expect("status");
        assert_eq!(status, "active");

        let closed = close_missing(
            &connection,
            "greenhouse:acme",
            &HashSet::new(),
            "2026-12-11T00:00:00Z",
        )
        .expect("close");
        assert_eq!(closed, 1);
    }

    #[test]
    fn title_and_type_heuristics_cover_common_forms() {
        assert_eq!(
            infer_seniority("Sr. Backend Engineer"),
            Some(Seniority::Senior)
        );
        assert_eq!(infer_seniority("Head of Data"), Some(Seniority::Executive));
        assert_eq!(
            infer_seniority("Werkstudent Marketing (m/w/d)"),
            Some(Seniority::Intern)
        );
        assert_eq!(infer_seniority("Software Engineer"), None);
        assert_eq!(
            parse_employment_type("Full Time"),
            Some(EmploymentType::FullTime)
        );
        assert_eq!(
            parse_employment_type("Unbefristeter Arbeitsvertrag"),
            Some(EmploymentType::FullTime)
        );
        assert_eq!(
            parse_employment_type("contractor"),
            Some(EmploymentType::Contract)
        );
    }
}
