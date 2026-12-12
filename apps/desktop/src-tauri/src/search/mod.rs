use std::io;

use rusqlite::{
    params, params_from_iter,
    types::{Type, Value},
    Connection, OptionalExtension,
};
use serde::de::DeserializeOwned;

use crate::ipc::IpcError;

mod aliases;
mod cursor;
pub(crate) mod dto;
mod facets;
mod normalization;
mod query_builder;
mod validation;

use aliases::embedded_alias_maps;
use cursor::{cursor_clause, cursor_for_row, decode_cursor, query_fingerprint};
use dto::{
    EffectiveSort, JobDetail, JobId, JobLifecycle, JobStatus, JobSummary, LocationFacet,
    PostingLink, SearchFacets, SearchPage, SearchQuery, SearchRow, SkillFacet,
    MAX_JOB_DESCRIPTION_LENGTH,
};
use facets::list_sources;
pub(crate) use facets::{autocomplete_locations, autocomplete_skills, get_filter_options};
use query_builder::{build_query_parts, relevance_projection, WEAK_RESULT_MAX_TOTAL};

pub(crate) fn canonical_role_concepts(text: &str) -> Result<Vec<String>, IpcError> {
    Ok(embedded_alias_maps()?.canonical_role_concepts(text))
}
use validation::validate_and_normalize;

const MAX_FACET_ITEMS: i64 = 100;

fn row_contract_error(index: usize, message: &'static str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        index,
        Type::Text,
        Box::new(io::Error::new(io::ErrorKind::InvalidData, message)),
    )
}

fn parse_optional_enum<T>(value: Option<String>, index: usize) -> rusqlite::Result<Option<T>>
where
    T: DeserializeOwned,
{
    value
        .map(|value| {
            serde_json::from_value(serde_json::Value::String(value))
                .map_err(|_| row_contract_error(index, "catalog enum is invalid"))
        })
        .transpose()
}

fn bounded_description(value: String, index: usize) -> rusqlite::Result<String> {
    if value.chars().count() > MAX_JOB_DESCRIPTION_LENGTH {
        return Err(row_contract_error(
            index,
            "job description exceeds IPC limit",
        ));
    }
    Ok(value)
}

fn map_search_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SearchRow> {
    let id = JobId::from_i64(row.get(0)?)
        .map_err(|_| row_contract_error(0, "catalog job ID is invalid"))?;
    let exact_title = row.get::<_, i64>(14)?;
    if !(0..=1).contains(&exact_title) {
        return Err(row_contract_error(14, "exact-title rank is invalid"));
    }
    let exact_skill_matches = u32::try_from(row.get::<_, i64>(15)?)
        .map_err(|_| row_contract_error(15, "exact-skill rank is invalid"))?;
    let total_count = row
        .get::<_, Option<i64>>(18)?
        .map(nonnegative_count)
        .transpose()?;
    Ok(SearchRow {
        summary: JobSummary {
            id,
            title: row.get(1)?,
            company: row.get(2)?,
            location_text: row.get(3)?,
            remote_mode: parse_optional_enum(row.get(4)?, 4)?,
            seniority: parse_optional_enum(row.get(5)?, 5)?,
            salary_min: row.get(6)?,
            salary_max: row.get(7)?,
            salary_currency: row.get(8)?,
            salary_period: row.get(9)?,
            posted_at: row.get(10)?,
            source: row.get(11)?,
            attribution: row.get(12)?,
            status: row
                .get::<_, Option<String>>(19)?
                .as_deref()
                .and_then(JobStatus::parse),
            first_seen_at: row.get(20)?,
        },
        bm25_score: row.get(13)?,
        exact_title: exact_title == 1,
        exact_skill_matches,
        sort_number: row.get(16)?,
        sort_text: row.get(17)?,
        total_count,
    })
}

/// True when the connection points at the live library (v2) rather than a raw seed.
pub(crate) fn is_library(connection: &Connection) -> bool {
    connection
        .query_row(
            "SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'job_meta'",
            [],
            |_| Ok(()),
        )
        .optional()
        .ok()
        .flatten()
        .is_some()
}

/// SQL selecting the IDs of every vacancy a search would return, with the same
/// filters and visibility rules. Used by analytics so statistics and the job list
/// always describe the same set of vacancies.
pub(crate) struct Scope {
    pub(crate) sql: String,
    pub(crate) params: Vec<Value>,
}

pub(crate) fn scope(connection: &Connection, request: &SearchQuery) -> Result<Scope, IpcError> {
    let mut request = request.clone();
    request.cursor = None;
    request.limit = 1;
    let request = validate_and_normalize(&request)?;
    let aliases = embedded_alias_maps()?;
    let parts = build_query_parts(&request, aliases, is_library(connection));
    Ok(Scope {
        sql: format!("SELECT job.id AS id {} {}", parts.from, parts.where_clause),
        params: parts.where_parameters,
    })
}

/// Union of several scopes (for example one per preferred role).
pub(crate) fn union_scope(scopes: Vec<Scope>) -> Option<Scope> {
    if scopes.is_empty() {
        return None;
    }
    let mut params = Vec::new();
    let mut parts = Vec::new();
    for scope in scopes {
        parts.push(scope.sql);
        params.extend(scope.params);
    }
    Some(Scope {
        sql: parts.join(" UNION "),
        params,
    })
}

pub(crate) fn search_catalog(
    connection: &Connection,
    request: &SearchQuery,
    catalog_version: &str,
) -> Result<SearchPage<JobSummary>, IpcError> {
    let request = validate_and_normalize(request)?;
    let aliases = embedded_alias_maps()?;
    let library = is_library(connection);
    if !library
        && (request.first_seen_after.is_some() || request.freshness == dto::Freshness::Active)
    {
        // A raw seed has no lifecycle data: nothing was "first seen" by a sync.
        return Ok(SearchPage {
            items: Vec::new(),
            next_cursor: None,
            total: Some(0),
            suggestion: None,
        });
    }
    let parts = build_query_parts(&request, aliases, library);
    let (status_sql, first_seen_sql) = if parts.library {
        ("meta.status", "meta.first_seen_at")
    } else {
        ("NULL", "NULL")
    };
    let fingerprint = query_fingerprint(&request)?;
    let position = request
        .cursor
        .as_deref()
        .map(|cursor| decode_cursor(cursor, catalog_version, &fingerprint, parts.effective_sort))
        .transpose()?;

    // Page one needs an exact count. A second MATCH and job/meta join for it
    // would repeat the most expensive part of a broad relevance search.
    let count_in_page = request.cursor.is_none()
        && (parts.effective_sort == EffectiveSort::Relevance
            || !request.locations.is_empty()
            || request.salary_min_usd_year.is_some());
    let mut total = if request.cursor.is_none() && !count_in_page {
        let count_sql = format!("SELECT count(*) {} {}", parts.from, parts.where_clause);
        let count: i64 = connection
            .query_row(
                &count_sql,
                params_from_iter(parts.where_parameters.iter()),
                |row| row.get(0),
            )
            .map_err(|_| IpcError::Internal)?;
        Some(u64::try_from(count).map_err(|_| IpcError::CatalogCorrupt)?)
    } else {
        None
    };

    let (
        bm25_sql,
        exact_title_sql,
        exact_skill_sql,
        sort_number,
        sort_text,
        order_by,
        rank_parameters,
    ) = match parts.effective_sort {
        EffectiveSort::Relevance => {
            let projection = relevance_projection(&parts);
            (
                    projection.bm25_sql,
                    projection.exact_title_sql,
                    projection.exact_skill_sql,
                    "NULL",
                    "job.posted_at",
                    "ORDER BY page.exact_title DESC, page.exact_skill_matches DESC, page.bm25_score, page.sort_text IS NULL, page.sort_text DESC, page.id",
                    projection.parameters,
                )
        }
        EffectiveSort::Newest => (
            "NULL".to_owned(),
            "0".to_owned(),
            "0".to_owned(),
            "NULL",
            "job.posted_at",
            "ORDER BY page.sort_text IS NULL, page.sort_text DESC, page.id",
            Vec::new(),
        ),
        EffectiveSort::Salary => (
            "NULL".to_owned(),
            "0".to_owned(),
            "0".to_owned(),
            "job.salary_usd_year",
            "NULL",
            "ORDER BY page.sort_number IS NULL, page.sort_number DESC, page.id",
            Vec::new(),
        ),
    };
    let mut parameters = rank_parameters;
    parameters.extend(parts.where_parameters.iter().cloned());
    let cursor_where = cursor_clause(position.as_ref(), &mut parameters)?;
    parameters.push(Value::Integer(i64::from(request.limit) + 1));
    let sql = if count_in_page {
        // Compute FTS5 bm25 in its own MATCH context (not a window query).
        // Count the same narrow, materialized rows once, then look up full
        // summaries for the top limit + 1 only. Keep the lookahead cursor.
        let selected_order = order_by.replace("page.", "selected.");
        format!(
            "WITH page AS MATERIALIZED (
              SELECT
                job.id, {bm25_sql} AS bm25_score,
                {exact_title_sql} AS exact_title,
                {exact_skill_sql} AS exact_skill_matches,
                {sort_number} AS sort_number, {sort_text} AS sort_text,
                {status_sql} AS job_status, {first_seen_sql} AS job_first_seen
              {} {}
            ),
            selected AS (
              SELECT * FROM page
              {order_by}
              LIMIT ?
            )
            SELECT
              selected.id, result_job.title, result_job.company,
              result_job.location_text, result_job.remote_mode,
              result_job.seniority, result_job.salary_min, result_job.salary_max,
              result_job.salary_currency, result_job.salary_period,
              result_job.posted_at, result_job.source, result_job.attribution,
              selected.bm25_score, selected.exact_title,
              selected.exact_skill_matches, selected.sort_number,
              selected.sort_text, (SELECT count(*) FROM page) AS total_count,
              selected.job_status, selected.job_first_seen
            FROM selected
            JOIN jobs AS result_job ON result_job.id = selected.id
            {selected_order}",
            parts.from, parts.where_clause
        )
    } else {
        format!(
            "SELECT
              page.id, page.title, page.company, page.location_text, page.remote_mode,
              page.seniority, page.salary_min, page.salary_max, page.salary_currency,
              page.salary_period, page.posted_at, page.source, page.attribution,
              page.bm25_score, page.exact_title, page.exact_skill_matches,
              page.sort_number, page.sort_text, NULL,
              page.job_status, page.job_first_seen
            FROM (
              SELECT
                job.id, job.title, job.company, job.location_text, job.remote_mode,
                job.seniority, job.salary_min, job.salary_max, job.salary_currency,
                job.salary_period, job.posted_at, job.source, job.attribution,
                {bm25_sql} AS bm25_score,
                {exact_title_sql} AS exact_title,
                {exact_skill_sql} AS exact_skill_matches,
                {sort_number} AS sort_number, {sort_text} AS sort_text,
                {status_sql} AS job_status, {first_seen_sql} AS job_first_seen
              {} {}
            ) AS page
            {cursor_where}
            {order_by}
            LIMIT ?",
            parts.from, parts.where_clause
        )
    };
    let mut statement = connection.prepare(&sql).map_err(|_| IpcError::Internal)?;
    let mut rows = statement
        .query_map(params_from_iter(parameters.iter()), map_search_row)
        .map_err(|_| IpcError::Internal)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| IpcError::CatalogCorrupt)?;
    if count_in_page {
        total = Some(rows.first().and_then(|row| row.total_count).unwrap_or(0));
    }
    let has_next_page = rows.len() > request.limit as usize;
    if has_next_page {
        rows.truncate(request.limit as usize);
    }
    let next_cursor = if has_next_page {
        rows.last()
            .map(|row| cursor_for_row(row, parts.effective_sort, catalog_version, &fingerprint))
            .transpose()?
    } else {
        None
    };
    let suggestion = total
        .filter(|count| *count <= WEAK_RESULT_MAX_TOTAL)
        .and_then(|_| aliases.suggestion(&request.text));
    Ok(SearchPage {
        items: rows.into_iter().map(|row| row.summary).collect(),
        next_cursor,
        total,
        suggestion,
    })
}

pub(crate) fn get_job_detail(
    connection: &Connection,
    job_id: &JobId,
) -> Result<JobDetail, IpcError> {
    let id = job_id.as_i64()?;
    let mut detail = connection
        .query_row(
            "SELECT
              id, title, company, location_text, remote_mode, seniority,
              salary_min, salary_max, salary_currency, salary_period, posted_at,
              source, attribution, description_text, employment_type,
              salary_usd_year, source_url, apply_url, snapshot_version, country
             FROM jobs
             WHERE id = ?",
            params![id],
            |row| {
                Ok(JobDetail {
                    id: JobId::from_i64(row.get(0)?)
                        .map_err(|_| row_contract_error(0, "catalog job ID is invalid"))?,
                    title: row.get(1)?,
                    company: row.get(2)?,
                    location_text: row.get(3)?,
                    remote_mode: parse_optional_enum(row.get(4)?, 4)?,
                    seniority: parse_optional_enum(row.get(5)?, 5)?,
                    salary_min: row.get(6)?,
                    salary_max: row.get(7)?,
                    salary_currency: row.get(8)?,
                    salary_period: row.get(9)?,
                    posted_at: row.get(10)?,
                    source: row.get(11)?,
                    attribution: row.get(12)?,
                    description: bounded_description(row.get(13)?, 13)?,
                    skills: Vec::new(),
                    employment_type: parse_optional_enum(row.get(14)?, 14)?,
                    salary_usd_year: row.get(15)?,
                    source_url: row.get(16)?,
                    apply_url: row.get(17)?,
                    snapshot_version: row.get(18)?,
                    country: row.get(19)?,
                    lifecycle: None,
                })
            },
        )
        .optional()
        .map_err(|_| IpcError::CatalogCorrupt)?
        .ok_or(IpcError::NotFound)?;
    let mut statement = connection
        .prepare(
            "SELECT skill.canonical_name
             FROM skills AS skill
             JOIN job_skills AS job_skill ON job_skill.skill_id = skill.id
             WHERE job_skill.job_id = ?
             ORDER BY skill.canonical_name",
        )
        .map_err(|_| IpcError::Internal)?;
    detail.skills = statement
        .query_map(params![id], |row| row.get(0))
        .map_err(|_| IpcError::Internal)?
        .collect::<Result<Vec<String>, _>>()
        .map_err(|_| IpcError::CatalogCorrupt)?;
    if is_library(connection) {
        detail.lifecycle = load_lifecycle(connection, id)?;
    }
    Ok(detail)
}

fn load_lifecycle(connection: &Connection, id: i64) -> Result<Option<JobLifecycle>, IpcError> {
    let row = connection
        .query_row(
            "SELECT meta.status, meta.origin, meta.first_seen_at, meta.last_seen_at, meta.closed_at,
                    meta.expires_at, source.last_success_at, meta.dedup_key, coalesce(meta.duplicate_of, meta.job_id)
             FROM job_meta AS meta
             LEFT JOIN sync_sources AS source ON source.id = meta.board_key
             WHERE meta.job_id = ?1",
            params![id],
            |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, Option<String>>(3)?,
                    row.get::<_, Option<String>>(4)?,
                    row.get::<_, Option<String>>(5)?,
                    row.get::<_, Option<String>>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, i64>(8)?,
                ))
            },
        )
        .optional()
        .map_err(|_| IpcError::CatalogCorrupt)?;
    let Some((
        status,
        origin,
        first_seen_at,
        last_seen_at,
        closed_at,
        expires_at,
        synced,
        key,
        primary,
    )) = row
    else {
        return Ok(None);
    };
    let mut statement = connection
        .prepare(
            "SELECT job.source, job.attribution, job.source_url
             FROM job_meta AS meta JOIN jobs AS job ON job.id = meta.job_id
             WHERE meta.dedup_key = ?1 AND meta.job_id <> ?2 AND meta.status <> 'closed'
               AND (meta.duplicate_of = ?3 OR meta.job_id = ?3)
             ORDER BY job.source, job.id
             LIMIT 10",
        )
        .map_err(|_| IpcError::Internal)?;
    let also_posted_on = statement
        .query_map(params![key, id, primary], |row| {
            Ok(PostingLink {
                source: row.get(0)?,
                attribution: row.get(1)?,
                source_url: row.get(2)?,
            })
        })
        .map_err(|_| IpcError::Internal)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| IpcError::CatalogCorrupt)?;
    Ok(Some(JobLifecycle {
        status: JobStatus::parse(&status).ok_or(IpcError::CatalogCorrupt)?,
        origin,
        first_seen_at,
        last_seen_at,
        closed_at,
        expires_at,
        source_synced_at: synced,
        also_posted_on,
    }))
}

fn nonnegative_count(value: i64) -> rusqlite::Result<u64> {
    u64::try_from(value).map_err(|_| row_contract_error(1, "facet count is invalid"))
}

pub(crate) fn get_facets(connection: &Connection) -> Result<SearchFacets, IpcError> {
    let mut skills_statement = connection
        .prepare(
            "SELECT skill.canonical_name, count(*) AS job_count
             FROM skills AS skill
             JOIN job_skills AS job_skill ON job_skill.skill_id = skill.id
             GROUP BY skill.id
             ORDER BY job_count DESC, skill.canonical_name
             LIMIT ?",
        )
        .map_err(|_| IpcError::Internal)?;
    let skills = skills_statement
        .query_map(params![MAX_FACET_ITEMS], |row| {
            Ok(SkillFacet {
                skill: row.get(0)?,
                count: nonnegative_count(row.get(1)?)?,
            })
        })
        .map_err(|_| IpcError::Internal)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| IpcError::CatalogCorrupt)?;

    let mut locations_statement = connection
        .prepare(
            "SELECT location_text, count(*) AS job_count
             FROM jobs
             WHERE trim(location_text) <> ''
             GROUP BY location_text
             ORDER BY job_count DESC, location_text
             LIMIT ?",
        )
        .map_err(|_| IpcError::Internal)?;
    let locations = locations_statement
        .query_map(params![MAX_FACET_ITEMS], |row| {
            Ok(LocationFacet {
                location: row.get(0)?,
                count: nonnegative_count(row.get(1)?)?,
            })
        })
        .map_err(|_| IpcError::Internal)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| IpcError::CatalogCorrupt)?;

    let sources = list_sources(connection)?;

    Ok(SearchFacets {
        skills,
        locations,
        sources,
    })
}

#[cfg(test)]
mod tests;
