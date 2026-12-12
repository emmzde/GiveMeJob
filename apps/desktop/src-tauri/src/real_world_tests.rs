//! End-to-end checks against the real frozen catalog and the live public APIs.
//! Ignored by default; run with
//! `cargo test --release --lib -- --ignored real_world --nocapture`.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use rusqlite::Connection;

use crate::{
    insights::{career_report, market_overview, recommendations, MarketFilter},
    library::build_from_seed,
    search::{
        dto::{Freshness, SearchQuery},
        search_catalog,
    },
    sync::{http::HttpFetcher, run_sync},
    user::UserProfile,
};

#[tokio::test(flavor = "multi_thread")]
#[ignore = "network and the restored frozen catalog are required"]
async fn real_world_build_sync_and_analytics() {
    let seed = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.artifacts/catalog/catalog-v1.sqlite");
    assert!(seed.is_file(), "restore the frozen catalog first");
    let directory = tempfile::tempdir().expect("temp dir");
    let library = directory.path().join("library.sqlite");
    let started = Instant::now();
    build_from_seed(&seed, &library, "1", "2026-07-29T20:30:03Z", &|_| {}).expect("build");
    eprintln!("build: {:?}", started.elapsed());
    {
        let connection = Connection::open(&library).expect("open");
        connection
            .execute(
                "UPDATE sync_sources SET enabled = CASE WHEN id IN ('himalayas', 'jobicy', 'remoteok', 'arbeitnow',
                   'greenhouse:anthropic', 'ashby:linear', 'lever:palantir', 'greenhouse:stripe') THEN 1 ELSE 0 END",
                [],
            )
            .expect("limit sources");
    }
    let started = Instant::now();
    let report = run_sync(
        library.clone(),
        Arc::new(HttpFetcher::new().expect("http")),
        "manual",
        Arc::new(AtomicBool::new(false)),
        Arc::new(|progress| {
            eprintln!(
                "  progress {}/{} {:?} {:?}",
                progress.done, progress.total, progress.current, progress.counts
            )
        }),
    )
    .await
    .expect("sync");
    eprintln!("sync: {:?} {report:?}", started.elapsed());
    assert!(report.sources_ok >= 6, "{report:?}");
    assert!(report.counts.added > 100, "{report:?}");

    let connection = Connection::open(&library).expect("open");
    let failures: Vec<(String, Option<String>)> = connection
        .prepare(
            "SELECT id, last_error FROM sync_sources WHERE enabled = 1 AND last_error IS NOT NULL",
        )
        .expect("prepare")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows");
    eprintln!("source failures: {failures:?}");
    let fx: Vec<(String, f64, String)> = connection
        .prepare("SELECT currency, usd_per_unit, provider FROM fx_rates WHERE currency IN ('EUR','GBP') ")
        .expect("prepare")
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("query")
        .collect::<Result<_, _>>()
        .expect("rows");
    eprintln!("fx: {fx:?}");

    let started = Instant::now();
    let fresh = search_catalog(
        &connection,
        &SearchQuery {
            text: "engineer".to_owned(),
            freshness: Freshness::Active,
            limit: 20,
            ..SearchQuery::default()
        },
        "live-1",
    )
    .expect("search");
    eprintln!(
        "active search: {:?} total={:?} first={:?}",
        started.elapsed(),
        fresh.total,
        fresh
            .items
            .first()
            .map(|item| (&item.title, &item.company, &item.status))
    );

    let started = Instant::now();
    let market = market_overview(
        &connection,
        &MarketFilter {
            role: "data analyst".to_owned(),
            ..MarketFilter::default()
        },
    )
    .expect("market");
    eprintln!(
        "market(data analyst): {:?} total={} with_salary={} top skills={:?} salary={:?}",
        started.elapsed(),
        market.total,
        market.with_salary,
        market
            .skills
            .iter()
            .take(8)
            .map(|skill| (&skill.skill, skill.count))
            .collect::<Vec<_>>(),
        market
            .salary
            .as_ref()
            .map(|salary| (salary.sample_size, salary.median))
    );
    let started = Instant::now();
    let all = market_overview(&connection, &MarketFilter::default()).expect("market all");
    eprintln!("market(all): {:?} total={}", started.elapsed(), all.total);

    let profile = UserProfile {
        preferred_roles: vec![
            "Backend Engineer".to_owned(),
            "Software Engineer".to_owned(),
        ],
        seniority: Some(crate::search::dto::Seniority::Senior),
        skills: vec![
            "Python".to_owned(),
            "PostgreSQL".to_owned(),
            "Docker".to_owned(),
            "AWS".to_owned(),
            "English".to_owned(),
        ],
        country: Some("Germany".to_owned()),
        city: None,
        remote_modes: vec![crate::search::dto::RemoteMode::Remote],
        salary_min_usd_year: Some(90_000.0),
        years_experience: Some(6.0),
        headline: None,
        version: 1,
        created_at: "2026-12-01T00:00:00Z".to_owned(),
        updated_at: "2026-12-01T00:00:00Z".to_owned(),
    };
    let started = Instant::now();
    let recommended =
        recommendations(&connection, &profile, 20, &HashSet::new()).expect("recommendations");
    eprintln!(
        "recommendations: {:?} top={:?}",
        started.elapsed(),
        recommended
            .iter()
            .take(5)
            .map(|item| (item.score, &item.job.title, &item.job.company))
            .collect::<Vec<_>>()
    );
    let started = Instant::now();
    let career = career_report(&connection, &profile).expect("career");
    eprintln!(
        "career: {:?} target_jobs={} plan={:?} fits={:?}",
        started.elapsed(),
        career.gap.target_jobs,
        career
            .gap
            .plan
            .iter()
            .map(|step| (
                step.phase,
                &step.skill.skill,
                (step.skill.share * 100.0).round()
            ))
            .collect::<Vec<_>>(),
        career
            .role_fits
            .iter()
            .take(3)
            .map(|fit| (&fit.title, fit.job_count))
            .collect::<Vec<_>>()
    );
}

/// Offline performance profile of search and analytics on the real seed library.
#[test]
#[ignore = "requires the restored frozen catalog"]
fn real_world_profile_search_and_analytics() {
    let seed = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.artifacts/catalog/catalog-v1.sqlite");
    let directory = tempfile::tempdir().expect("temp dir");
    let library = directory.path().join("library.sqlite");
    build_from_seed(&seed, &library, "1", "2026-07-29T20:30:03Z", &|_| {}).expect("build");
    {
        let connection = Connection::open(&library).expect("open");
        // Approximate the state after a first sync: Himalayas seed expired, boards confirmed.
        crate::library::apply_lifecycle(&connection, crate::timeutil::now_unix(), &["himalayas"])
            .expect("lifecycle");
        connection
            .execute("UPDATE job_meta SET status = 'active', last_seen_at = '2026-12-11T00:00:00Z', first_seen_at = '2026-12-01T00:00:00Z' WHERE board_key LIKE 'greenhouse:%' OR board_key LIKE 'lever:%'", [])
            .expect("confirm");
    }
    let connection = crate::catalog::readonly_connection(&library).expect("readonly");
    let time = |label: &str, run: &dyn Fn()| {
        let started = Instant::now();
        run();
        eprintln!("{label}: {:?}", started.elapsed());
    };
    for (label, query) in [
        (
            "text engineer active",
            SearchQuery {
                text: "engineer".to_owned(),
                freshness: Freshness::Active,
                limit: 20,
                ..SearchQuery::default()
            },
        ),
        (
            "text python open",
            SearchQuery {
                text: "python".to_owned(),
                limit: 20,
                sort: crate::search::dto::SearchSort::Relevance,
                ..SearchQuery::default()
            },
        ),
        (
            "newest open",
            SearchQuery {
                limit: 20,
                ..SearchQuery::default()
            },
        ),
        (
            "remote senior newest",
            SearchQuery {
                limit: 20,
                remote_modes: vec![crate::search::dto::RemoteMode::Remote],
                seniorities: vec![crate::search::dto::Seniority::Senior],
                ..SearchQuery::default()
            },
        ),
        (
            "salary sort",
            SearchQuery {
                limit: 20,
                sort: crate::search::dto::SearchSort::Salary,
                ..SearchQuery::default()
            },
        ),
        (
            "posted 30d",
            SearchQuery {
                limit: 20,
                posted_within_days: Some(30),
                ..SearchQuery::default()
            },
        ),
    ] {
        time(label, &|| {
            let page = search_catalog(&connection, &query, "live-1").expect("search");
            eprintln!("  total={:?} items={}", page.total, page.items.len());
        });
    }
    time("market all", &|| {
        market_overview(&connection, &MarketFilter::default()).expect("market");
    });
    time("market data analyst", &|| {
        market_overview(
            &connection,
            &MarketFilter {
                role: "data analyst".to_owned(),
                ..MarketFilter::default()
            },
        )
        .expect("market");
    });
    let scope = crate::search::scope(&connection, &SearchQuery::default()).expect("scope");
    let mut plan = connection
        .prepare(&format!(
            "EXPLAIN QUERY PLAN WITH scope AS MATERIALIZED ({}) SELECT count(*) FROM scope",
            scope.sql
        ))
        .expect("plan");
    let rows: Vec<String> = plan
        .query_map(rusqlite::params_from_iter(scope.params.iter()), |row| {
            row.get::<_, String>(3)
        })
        .expect("rows")
        .collect::<Result<_, _>>()
        .expect("collect");
    eprintln!("scope plan: {rows:?}");
}
