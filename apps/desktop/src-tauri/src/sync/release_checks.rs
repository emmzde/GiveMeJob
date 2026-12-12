//! Network-free by default. Opt-in tests use one public page or one bounded
//! cycle of a single connector; neither uses real profiles or credentials.
use std::{
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use rusqlite::Connection;
use serde_json::{json, Value};

use super::{
    http::{tests_support::FakeFetcher, FetchError, HttpFetcher},
    run_sync,
    sources::JOBICY_API,
    SyncRunReport,
};
use crate::{
    library::{self, LIBRARY_CATALOG_VERSION},
    search::{
        dto::{Freshness, JobStatus, SearchQuery},
        get_job_detail, search_catalog,
    },
    services::evaluate_saved_searches,
    timeutil::{now_rfc3339, now_unix, unix_to_rfc3339},
    user::UserStore,
    workspace::{self, SavedSearchInput},
};

struct Fixture {
    _dir: tempfile::TempDir,
    path: PathBuf,
    user: Connection,
    library: Connection,
    query: SearchQuery,
    search_id: String,
}

fn setup() -> Fixture {
    let dir = tempfile::tempdir().expect("isolated directory");
    let path = dir.path().join("library.sqlite");
    let user = UserStore::for_test(dir.path().join("user.sqlite"))
        .connection()
        .expect("fresh user");
    library::build_empty(&path, &|_| {}).expect("fresh library");
    let library = library::open_writable(&path).expect("open");
    let query = SearchQuery {
        sources: vec!["jobicy".to_owned()],
        freshness: Freshness::Active,
        ..SearchQuery::default()
    };
    let saved = workspace::save_saved_search(
        &user,
        &SavedSearchInput {
            id: None,
            name: "Jobicy".to_owned(),
            query: query.clone(),
            notify: true,
        },
    )
    .expect("save search");
    Fixture {
        _dir: dir,
        path,
        user,
        library,
        query,
        search_id: saved.id,
    }
}

async fn run(path: &Path, provider: &Arc<FakeFetcher>) -> Result<SyncRunReport, String> {
    run_sync(
        path.to_owned(),
        provider.clone(),
        "manual",
        Arc::new(AtomicBool::new(false)),
        Arc::new(|_| {}),
    )
    .await
}

fn permit_replay(library: &Connection) {
    library
        .execute(
            "UPDATE sync_sources SET last_attempt_at = ?1 WHERE id = 'jobicy'",
            [unix_to_rfc3339(now_unix() - 3601)],
        )
        .expect("advance fixture by an hour");
}

#[test]
fn source_policy_preserves_opt_ins_and_adds_new_feeds_disabled() {
    let f = setup();
    let enabled_ids = || {
        f.library.query_row(
            "SELECT group_concat(id, ',') FROM (SELECT id FROM sync_sources WHERE enabled = 1 ORDER BY id)",
            [], |r| r.get::<_, String>(0),
        ).unwrap()
    };
    assert_eq!(enabled_ids(), "jobicy");
    assert_eq!(
        crate::services::Services::source_info(&f.library)
            .unwrap()
            .len(),
        6
    );
    f.library
        .execute_batch(
            "UPDATE library_meta SET value='opt-in-1' WHERE key='source_policy';
         UPDATE sync_sources SET enabled = id IN ('jobtech','remotive');
         DELETE FROM sync_sources WHERE id='trudvsem';",
        )
        .unwrap();
    assert_eq!(library::age_offline(&f.path).unwrap(), Some(0));
    assert_eq!(enabled_ids(), "jobtech,remotive");
    let feeds = crate::services::Services::source_info(&f.library).unwrap();
    let added = feeds.iter().find(|s| s.kind == "trudvsem").unwrap();
    assert!(!added.enabled && added.last_attempt_at.is_none());
    assert_eq!(library::age_offline(&f.path).unwrap(), None);
    assert_eq!(enabled_ids(), "jobtech,remotive");
}

fn job(id: u64) -> Value {
    json!({
        "id": id, "jobTitle": format!("Rust developer {id}"), "companyName": format!("Example {id}"),
        "jobDescription": "<p>Remote backend role using Rust.</p>", "jobGeo": "Anywhere",
        "pubDate": now_rfc3339(), "url": format!("https://jobicy.com/jobs/{id}-developer"),
        "jobType": ["Full-Time"], "salaryMin": 90000, "salaryCurrency": "USD", "salaryPeriod": "year"
    })
}

fn page(items: Vec<Value>) -> Value {
    json!({"jobs": items, "hasMore": false, "nextCursor": null})
}

#[tokio::test]
async fn cursor_ingest_alerts_and_rate_limit() {
    let f = setup();
    let provider = Arc::new(
        FakeFetcher::default()
            .route(
                JOBICY_API,
                Ok(json!({"jobs": (1..=60).map(job).collect::<Vec<_>>(),
            "hasMore": true, "nextCursor": "a+b&c=1"})),
            )
            .route(
                &format!("{JOBICY_API}&cursor=a%2Bb%26c%3D1"),
                Ok(page((60..=124).map(job).collect())),
            ),
    );
    let report = run(&f.path, &provider).await.expect("sync");
    assert_eq!(report.status, "completed");
    assert_eq!(report.counts.added, 124);
    assert_eq!(provider.requested().len(), 2, "no third-party requests");
    assert_eq!(
        evaluate_saved_searches(&f.user, &f.library).expect("alerts"),
        [("Jobicy".to_owned(), 124)]
    );
    assert_eq!(workspace::unread_alert_count(&f.user).expect("unread"), 124);
    assert!(evaluate_saved_searches(&f.user, &f.library)
        .expect("again")
        .is_empty());
    let query = SearchQuery {
        text: "rust".to_owned(),
        companies: vec!["example 124".to_owned()],
        salary_min_usd_year: Some(88_000.0),
        posted_within_days: Some(1),
        remote_modes: vec![crate::search::dto::RemoteMode::Remote],
        ..f.query.clone()
    };
    let page =
        search_catalog(&f.library, &query, LIBRARY_CATALOG_VERSION).expect("advanced search");
    assert_eq!(page.total, Some(1));
    assert_eq!(
        run(&f.path, &provider).await.expect_err("hourly guard"),
        "jobicy_cooldown"
    );
    assert_eq!(provider.requested().len(), 2);
    f.library
        .execute("UPDATE sync_sources SET enabled = 0", [])
        .unwrap();
    assert_eq!(
        run(&f.path, &provider).await.expect_err("disabled"),
        "sync_no_sources"
    );
    assert_eq!(provider.requested().len(), 2);
}

#[tokio::test]
async fn jobicy_second_page_error_keeps_prior_data_application_and_alert_history() {
    let f = setup();
    let initial =
        Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(page(vec![job(1), job(2)]))));
    assert_eq!(run(&f.path, &initial).await.unwrap().counts.added, 2);
    evaluate_saved_searches(&f.user, &f.library).unwrap();
    let loaded = search_catalog(&f.library, &f.query, LIBRARY_CATALOG_VERSION).unwrap();
    let first = &loaded.items[0];
    let detail = get_job_detail(&f.library, &first.id).unwrap();
    let app = workspace::create_application(
        &f.user,
        Some(first.id.as_i64().unwrap()),
        &workspace::JobSnapshot::from(&detail),
        workspace::Stage::Applied,
    )
    .unwrap();
    workspace::add_note(&f.user, &app.id, "Private follow-up").unwrap();
    let before = workspace::application_detail(&f.user, &app.id).unwrap();
    let alerts = workspace::alert_job_ids(&f.user, &f.search_id, true).unwrap();
    assert_eq!(alerts.len(), 2);
    let previous_sync = crate::services::Services::source_info(&f.library)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == "jobicy")
        .unwrap()
        .last_success_at;
    permit_replay(&f.library);
    let mut changed = job(1);
    changed["jobTitle"] = json!("Should roll back");
    let broken = Arc::new(
        FakeFetcher::default()
            .route(
                JOBICY_API,
                Ok(json!({"jobs":[changed,job(3)], "hasMore":true, "nextCursor":"cursor2"})),
            )
            .route(
                &format!("{JOBICY_API}&cursor=cursor2"),
                Err(FetchError::Status(503)),
            ),
    );
    let result = run(&f.path, &broken).await.unwrap();
    assert_eq!(broken.requested().len(), 2);
    assert_eq!(result.status, "failed");
    assert_eq!(result.counts, super::SyncCounts::default());
    assert_eq!(result.visible_jobs, 2);
    let reloaded = search_catalog(&f.library, &f.query, LIBRARY_CATALOG_VERSION).unwrap();
    assert_eq!(reloaded.items, loaded.items);
    assert_eq!(
        workspace::application_detail(&f.user, &app.id).unwrap(),
        before
    );
    assert_eq!(
        workspace::alert_job_ids(&f.user, &f.search_id, true).unwrap(),
        alerts
    );
    let source = crate::services::Services::source_info(&f.library)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == "jobicy")
        .unwrap();
    assert_eq!(source.last_success_at, previous_sync);
    assert_eq!(source.last_error.as_deref(), Some("http_503"));
    assert_eq!((source.active_jobs, source.last_fetched), (2, Some(2)));
}

#[tokio::test]
async fn active_week_uses_publication_not_sync_and_only_primary_records() {
    let f = setup();
    let mut samples = (1..=5).map(job).collect::<Vec<_>>();
    let at = now_unix();
    for (item, delta) in samples.iter_mut().zip([0, -604800, -604801, 1]) {
        item["pubDate"] = json!(unix_to_rfc3339(at + delta));
    }
    samples[4]["pubDate"] = Value::Null;
    let mut duplicate = samples[0].clone();
    duplicate["id"] = json!(6);
    duplicate["url"] = json!("https://jobicy.com/jobs/6-same");
    samples.push(duplicate);
    let provider = Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(page(samples))));
    let result = run(&f.path, &provider).await.unwrap();
    assert_eq!(result.counts.added, 6);
    assert_eq!(active_dates(&f.library, &unix_to_rfc3339(at)), [2, 1, 1, 1]);
}

#[tokio::test]
async fn jobicy_429_stops_at_the_first_throttled_page_without_fx_or_a_partial_import() {
    let f = setup();
    let provider = Arc::new(
        FakeFetcher::default()
            .route(
                JOBICY_API,
                Ok(json!({"jobs":[job(1)],"hasMore":true,"nextCursor":"two"})),
            )
            .route(
                &format!("{JOBICY_API}&cursor=two"),
                Err(FetchError::RetryLater(429, 7200)),
            ),
    );
    let report = run(&f.path, &provider).await.unwrap();
    assert_eq!(report.status, "failed");
    assert_eq!(report.visible_jobs, 0);
    assert_eq!(report.counts, super::SyncCounts::default());
    let seen = provider.requested();
    assert_eq!(
        seen,
        vec![JOBICY_API.to_owned(), format!("{JOBICY_API}&cursor=two")]
    );
    permit_replay(&f.library);
    assert_eq!(
        run(&f.path, &provider).await.unwrap_err(),
        "jobicy_cooldown"
    );
    assert_eq!(seen, provider.requested());
    let source = crate::services::Services::source_info(&f.library)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == "jobicy")
        .unwrap();
    assert_eq!(source.last_error.as_deref(), Some("rate_limited"));
    let next = crate::timeutil::parse_iso8601(source.next_eligible_at.as_deref().unwrap()).unwrap();
    assert!(next >= crate::timeutil::parse_iso8601(&report.started_at).unwrap() + 7200);
}

#[tokio::test]
async fn jobicy_status_distinguishes_unknown_closed_and_active() {
    let f = setup();
    let provider =
        Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(page(vec![job(1), job(2), job(3)]))));
    assert_eq!(run(&f.path, &provider).await.unwrap().counts.added, 3);
    f.library
        .execute(
            "UPDATE job_meta SET last_seen_at = '2025-01-01T00:00:00Z'",
            [],
        )
        .unwrap();
    permit_replay(&f.library);
    let ordered_ids: String = f.library.query_row(
        "SELECT group_concat(source_job_id, ',') FROM (SELECT source_job_id FROM jobs ORDER BY id)",
        [], |r| r.get(0),
    ).unwrap();
    let provider = Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(page(vec![])))
        .route(&format!("https://jobicy.com/api/jobs/status?ids={ordered_ids}"),
            Ok(json!({"jobs":[{"id":1,"status":"active"},{"id":2,"status":"closed"},{"id":3,"status":"unknown"}]}))));
    let report = run(&f.path, &provider).await.unwrap();
    assert_eq!(report.counts.closed, 1);
    let statuses: String = f.library.query_row(
        "SELECT group_concat(status, ',') FROM (SELECT m.status FROM job_meta m JOIN jobs j ON m.job_id=j.id ORDER BY j.source_job_id)",
        [], |r| r.get(0),
    ).unwrap();
    assert_eq!(statuses, "active,closed,stale");
    assert_eq!(
        search_catalog(&f.library, &f.query, LIBRARY_CATALOG_VERSION)
            .unwrap()
            .total,
        Some(1)
    );
    assert_eq!(
        evaluate_saved_searches(&f.user, &f.library).unwrap(),
        [("Jobicy".to_owned(), 1)]
    );
}

#[tokio::test]
async fn malformed_feed_rolls_back_and_offline_ageing_does_not_invent_closures() {
    let f = setup();
    let provider =
        Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(page(vec![job(1), job(2)]))));
    assert_eq!(run(&f.path, &provider).await.unwrap().counts.added, 2);
    permit_replay(&f.library);
    let malformed = Arc::new(FakeFetcher::default().route(
        JOBICY_API,
        Ok(json!({"jobs": [job(3)], "hasMore": true, "nextCursor": null})),
    ));
    let failed = run(&f.path, &malformed).await.unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.visible_jobs, 2);
    assert_eq!(failed.counts.added, 0);
    assert_eq!(
        run(&f.path, &malformed)
            .await
            .expect_err("failed source cooldown"),
        "jobicy_cooldown"
    );
    assert_eq!(malformed.requested().len(), 1);
    f.library
        .execute(
            "UPDATE job_meta SET last_seen_at = ?1",
            [unix_to_rfc3339(now_unix() - 15 * 86_400)],
        )
        .unwrap();
    f.library
        .execute(
            "UPDATE job_meta SET expires_at = ?1 WHERE job_id = (SELECT min(job_id) FROM job_meta)",
            [now_rfc3339()],
        )
        .unwrap();
    assert_eq!(library::age_offline(&f.path).unwrap(), Some(1));
    assert_eq!(library::age_offline(&f.path).unwrap(), None);
    assert_eq!(
        search_catalog(&f.library, &f.query, LIBRARY_CATALOG_VERSION)
            .unwrap()
            .total,
        Some(0)
    );
    let open = SearchQuery {
        freshness: Freshness::Open,
        ..f.query
    };
    let current = search_catalog(&f.library, &open, LIBRARY_CATALOG_VERSION).unwrap();
    assert_eq!(current.items[0].status, Some(JobStatus::Stale));
    assert_eq!(
        library::build_empty(&f.path, &|_| {}).unwrap(),
        1,
        "don't overwrite an existing library"
    );
}

#[tokio::test]
async fn invalid_or_incomplete_board_never_closes_jobs() {
    let f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled = 0", [])
        .unwrap();
    f.library
        .execute(
            "INSERT INTO sync_sources(id, kind, board, label, origin, added_at)
         VALUES ('lever:test','lever','test','Example','user',?1)",
            [now_rfc3339()],
        )
        .unwrap();
    let url = "https://api.lever.co/v0/postings/test?mode=json";
    let item = json!({"id":"dev","text":"Rust Engineer","hostedUrl":"https://jobs.lever.co/test/dev","categories":{"location":"Berlin"}});
    let provider = Arc::new(FakeFetcher::default().route(url, Ok(json!([item]))));
    assert_eq!(run(&f.path, &provider).await.unwrap().counts.added, 1);
    for invalid in [
        Err(FetchError::NotFound),
        Ok(json!({})),
        Ok(json!([{"id":"bad"}])),
    ] {
        f.library
            .execute(
                "UPDATE sync_sources SET last_attempt_at = NULL WHERE id = 'lever:test'",
                [],
            )
            .unwrap();
        let provider = Arc::new(FakeFetcher::default().route(url, invalid));
        let report = run(&f.path, &provider).await.unwrap();
        assert_eq!(report.status, "failed");
        assert_eq!(report.counts.closed, 0);
        assert_eq!(report.visible_jobs, 1);
    }
}

#[tokio::test]
async fn jobtech_pages_are_bounded_and_continue_without_dropping_the_head() {
    let source = super::SourceRow {
        id: "jobtech".into(),
        kind: super::SourceKind::JobTech,
        board: None,
        label: "Platsbanken".into(),
        cursor: Some("2026-11-10T03:04:05".into()),
    };
    let mut routes = FakeFetcher::default();
    for page in 0..20 {
        let offset = if page < 5 {
            page * 100
        } else {
            (page - 5) * 100
        };
        let older = if page < 5 {
            ""
        } else {
            "&published-before=2026-11-10T03%3A04%3A05"
        };
        let url = format!(
            "{}?limit=100&offset={offset}&sort=pubdate-desc{older}",
            super::sources::JOBTECH_API
        );
        let posts = (0..100).map(|index| json!({
            "id": (1000+page*99+index).to_string(),
            "employer":{"name":"Example"}, "headline":"Data engineer",
            "publication_date":if page<5 {"2026-12-01T12:00:00"} else {"2026-10-10T12:00:00"}
        })).collect::<Vec<Value>>();
        routes = routes.route(&url, Ok(json!({"hits":posts})));
    }
    let mapped = super::jobtech(&routes, &source, &AtomicBool::new(false))
        .await
        .unwrap();
    assert!(!mapped.complete);
    assert_eq!(routes.requested().len(), 20);
    assert_eq!(mapped.fetched, Some(2000));
    assert_eq!(
        mapped.jobs.len(),
        1981,
        "overlap IDs should only appear once"
    );
    assert_eq!(mapped.cursor, Some(Some("2026-10-10T12:00:00".to_owned())));
    let cancelled = super::jobtech(&routes, &source, &AtomicBool::new(true))
        .await
        .unwrap();
    assert!(cancelled.jobs.is_empty());
    assert_eq!(
        routes.requested().len(),
        20,
        "cancel must not fetch more pages"
    );
}

#[tokio::test]
async fn remoteok_preserves_attributed_links_and_rejects_broken_feeds() {
    let f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled = id = 'remoteok'", [])
        .unwrap();
    let published = now_rfc3339();
    let original = "https://remoteOK.com/remote-jobs/123456";
    let provider = Arc::new(FakeFetcher::default().route(super::REMOTEOK_API,
        Ok(json!([{"legal":"metadata"},
            {"id":123456,"position":"Engineer","company":"Example","date":published,"location":"Anywhere",
                "description":"SQL","url":original,"apply_url":"https://example.invalid/apply"},
            {"id":123457,"position":"Unverified","company":"Example","url":"https://example.invalid/post"}
        ]))));
    let report = run(&f.path, &provider).await.unwrap();
    assert_eq!(report.counts.added, 1);
    assert_eq!(provider.requested(), [super::REMOTEOK_API]);
    let (url, apply, by): (String, String, String) = f
        .library
        .query_row(
            "SELECT source_url, apply_url, attribution FROM jobs",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )
        .unwrap();
    assert_eq!(url, original);
    assert_eq!(apply, original);
    assert_eq!(by, "Remote OK");
    let info = crate::services::Services::source_info(&f.library)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == "remoteok")
        .unwrap();
    assert_eq!((info.last_fetched, info.active_jobs), (Some(2), 1));
    f.library
        .execute(
            "UPDATE sync_sources SET last_attempt_at=NULL WHERE id='remoteok'",
            [],
        )
        .unwrap();
    let broken =
        Arc::new(FakeFetcher::default().route(super::REMOTEOK_API, Ok(json!([{"legal":"only"}]))));
    let report = run(&f.path, &broken).await.unwrap();
    assert_eq!(report.status, "failed");
    assert_eq!(report.visible_jobs, 1);
    assert_eq!(report.counts.closed, 0);
}

#[tokio::test]
async fn selected_source_isolation_cooldown_and_health() {
    let f = setup();
    let provider = Arc::new(FakeFetcher::default()
        .route("https://jobsearch.api.jobtechdev.se/search?limit=100&offset=0&sort=pubdate-desc",
            Ok(json!({"hits":[{
                "id":"12345", "employer":{"name":"Example"}, "headline":"Data specialist",
                "description":{"text":"SQL and Rust"}, "publication_date":now_rfc3339(),
                "workplace_address":{"city":"Stockholm","country":"Sverige","country_code":"SE"},
                "working_hours_type":{"label":"Heltid"}
            }]})))
        .route(super::sources::REMOTIVE_API, Err(FetchError::RetryLater(429, 24 * 3600))));
    let selected = |id: &str| {
        super::run_selected(
            f.path.clone(),
            provider.clone(),
            "manual",
            Arc::new(AtomicBool::new(false)),
            Arc::new(|_| {}),
            Some(vec![id.to_owned()]),
        )
    };
    assert_eq!(
        selected("jobtech").await.expect_err("not opted in"),
        "sync_no_sources"
    );
    assert!(provider.requested().is_empty());
    f.library
        .execute(
            "UPDATE sync_sources SET enabled=1 WHERE id IN ('jobtech','remotive')",
            [],
        )
        .unwrap();
    let report = selected("jobtech").await.unwrap();
    assert_eq!((report.sources_ok, report.counts.added), (1, 1));
    assert_eq!(provider.requested().len(), 1);
    assert_eq!(
        selected("jobtech").await.expect_err("15-minute guard"),
        "sources_cooldown"
    );
    let failure = selected("remotive").await.unwrap();
    assert_eq!(failure.status, "failed");
    let sources = crate::services::Services::source_info(&f.library).unwrap();
    let board = sources.iter().find(|s| s.kind == "jobtech").unwrap();
    assert_eq!(
        crate::timeutil::parse_iso8601(board.next_eligible_at.as_deref().unwrap()).unwrap()
            - crate::timeutil::parse_iso8601(board.last_attempt_at.as_deref().unwrap()).unwrap(),
        900
    );
    assert_eq!(board.coverage.as_deref(), Some("sample"));
    assert_eq!(
        (board.last_fetched, board.last_added, board.active_jobs),
        (Some(1), 1, 1)
    );
    let deferred = sources.iter().find(|s| s.kind == "remotive").unwrap();
    assert_eq!(deferred.last_error.as_deref(), Some("rate_limited"));
    assert_eq!(deferred.last_success_at, None);
    assert!(deferred
        .next_eligible_at
        .as_deref()
        .and_then(crate::timeutil::parse_iso8601)
        .is_some_and(|deadline| deadline >= now_unix() + 23 * 3600));
    f.library
        .execute(
            "UPDATE sync_sources SET last_attempt_at = NULL WHERE id = 'remotive'",
            [],
        )
        .unwrap();
    assert_eq!(
        selected("remotive").await.expect_err("provider backoff"),
        "sources_cooldown"
    );
    assert_eq!(provider.requested().len(), 2);
    assert!(sources
        .iter()
        .find(|s| s.kind == "jobicy")
        .unwrap()
        .last_attempt_at
        .is_none());
}

#[tokio::test]
async fn deduplication_keeps_the_primary_sources_own_links_and_private_records() {
    let f = setup();
    let mut role = job(1);
    role["jobGeo"] = json!("Worldwide");
    let mut listing = json!({
        "title":"Rust developer 1","companyName":"Example 1",
        "guid":"https://himalayas.app/companies/example/jobs/rust",
        "applicationLink":"https://himalayas.app/example?ref=Q%2B1&src=origin",
        "expiryDate":now_unix()+3600,"pubDate":now_unix(),
        "description":"<p>Remote backend role using Rust.</p>"
    });
    f.library
        .execute("UPDATE sync_sources SET enabled=1 WHERE id='himalayas'", [])
        .unwrap();
    let provider = Arc::new(
        FakeFetcher::default()
            .route(JOBICY_API, Ok(page(vec![role])))
            .route(
                "https://himalayas.app/jobs/api?limit=20",
                Ok(json!({"jobs":[listing.clone()]})),
            ),
    );
    let run_result = run(&f.path, &provider).await.unwrap();
    assert_eq!(run_result.counts.added, 2);
    assert_eq!(run_result.visible_jobs, 1);
    let current = || {
        search_catalog(&f.library, &SearchQuery::default(), LIBRARY_CATALOG_VERSION)
            .unwrap()
            .items
    };
    let primary = current().remove(0);
    let d = get_job_detail(&f.library, &primary.id).unwrap();
    assert_eq!(d.source, "himalayas");
    assert_eq!(d.source_url, listing["guid"].as_str().unwrap());
    assert!(d.posted_at.is_none());
    crate::original::open_application_with(&f.library, &primary.id, |url| {
        assert_eq!(Some(url), listing["applicationLink"].as_str());
        Ok::<_, ()>(())
    })
    .unwrap();
    let saved = workspace::create_application(
        &f.user,
        Some(primary.id.as_i64().unwrap()),
        &workspace::JobSnapshot::from(&d),
        workspace::Stage::Saved,
    )
    .unwrap();
    workspace::add_note(&f.user, &saved.id, "Private note").unwrap();
    let history = workspace::application_detail(&f.user, &saved.id).unwrap();
    f.library
        .execute(
            "UPDATE job_meta SET expires_at=?1 WHERE board_key='himalayas'",
            [now_rfc3339()],
        )
        .unwrap();
    assert_eq!(library::age_offline(&f.path).unwrap(), Some(1));
    let promoted = current().remove(0);
    assert_ne!(primary.id, promoted.id);
    let second = get_job_detail(&f.library, &promoted.id).unwrap();
    assert_eq!(second.source, "jobicy");
    assert_eq!(second.source_url, "https://jobicy.com/jobs/1-developer");
    for id in [&primary.id, &promoted.id] {
        assert!(
            crate::original::open_application_with(&f.library, id, |_| -> Result<(), ()> {
                panic!("a retired link must not be promoted to another source")
            })
            .is_err()
        );
    }
    assert_eq!(
        workspace::application_detail(&f.user, &saved.id).unwrap(),
        history
    );
    listing["guid"] = json!(second.source_url);
    let (invalid, _) = super::sources::parse_himalayas(&json!({"jobs":[listing]}));
    assert!(
        invalid.is_empty(),
        "another board's page must not become Himalayas credit"
    );
}

#[tokio::test]
async fn expired_himalayas_payload_is_removed_without_changing_private_references() {
    let f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled = id = 'himalayas'", [])
        .unwrap();
    let provider = Arc::new(FakeFetcher::default().route("https://himalayas.app/jobs/api?limit=20",
        Ok(json!({"jobs":[{"title":"Database engineer", "companyName":"Example", "description":"SQL PostgreSQL",
            "guid":"https://himalayas.app/companies/example/jobs/example", "applicationLink":"https://himalayas.app/job/example?x=2&b=1",
            "pubDate":now_unix()-3600, "expiryDate":now_unix()+600}]}))));
    let report = run(&f.path, &provider).await.unwrap();
    assert_eq!(report.counts.added, 1);
    let recent = SearchQuery {
        posted_within_days: Some(7),
        ..SearchQuery::default()
    };
    assert_eq!(
        search_catalog(&f.library, &recent, LIBRARY_CATALOG_VERSION)
            .unwrap()
            .total,
        Some(0),
        "a recent update must not match a recent publication filter"
    );
    let id: i64 = f
        .library
        .query_row("SELECT id FROM jobs", [], |r| r.get(0))
        .unwrap();
    workspace::record_alerts(&f.user, &f.search_id, &[id], &now_rfc3339()).unwrap();
    f.library
        .execute(
            "UPDATE job_meta SET last_seen_at=?1",
            [unix_to_rfc3339(now_unix() - 86_401)],
        )
        .unwrap();
    assert_eq!(library::age_offline(&f.path).unwrap(), Some(1));
    let stale = get_job_detail(
        &f.library,
        &crate::search::dto::JobId::from_i64(id).unwrap(),
    )
    .unwrap();
    assert_eq!(stale.lifecycle.unwrap().status, JobStatus::Stale);
    assert!(
        !stale.description.is_empty(),
        "a partial sample cannot prove closure"
    );
    f.library
        .execute("UPDATE job_meta SET expires_at=?1", [now_rfc3339()])
        .unwrap();
    assert_eq!(library::age_offline(&f.path).unwrap(), Some(0));
    let hidden = search_catalog(
        &f.library,
        &SearchQuery {
            freshness: Freshness::All,
            ..SearchQuery::default()
        },
        LIBRARY_CATALOG_VERSION,
    )
    .unwrap();
    assert!(
        hidden.items.is_empty(),
        "withdrawn content must not appear even in history"
    );
    let tombstone = get_job_detail(
        &f.library,
        &crate::search::dto::JobId::from_i64(id).unwrap(),
    )
    .unwrap();
    assert_eq!(tombstone.snapshot_version, "withdrawn");
    assert_eq!(tombstone.apply_url, None);
    assert!(tombstone.description.is_empty() && tombstone.skills.is_empty());
    assert_eq!(tombstone.lifecycle.unwrap().status, JobStatus::Closed);
    assert_eq!(
        workspace::alert_job_ids(&f.user, &f.search_id, true).unwrap(),
        [id.to_string()]
    );
}

#[tokio::test]
async fn remotive_full_feed_requires_matching_job_count() {
    let f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled = id = 'remotive'", [])
        .unwrap();
    let raw = json!({"job-count":1,"jobs":[{"id":97, "title":"Product manager", "company_name":"Example",
        "job_type":"full_time", "candidate_required_location":"Worldwide", "publication_date":now_rfc3339(),
        "url":"https://remotive.com/remote-jobs/product/example-97","description":"<p>Product design</p>"}]});
    let provider = Arc::new(FakeFetcher::default().route(super::sources::REMOTIVE_API, Ok(raw)));
    let report = run(&f.path, &provider).await.unwrap();
    assert_eq!(report.counts.added, 1);
    assert_eq!(provider.requested().len(), 1);
    f.library
        .execute(
            "UPDATE sync_sources SET last_attempt_at=NULL WHERE id='remotive'",
            [],
        )
        .unwrap();
    let provider = Arc::new(FakeFetcher::default().route(
        super::sources::REMOTIVE_API,
        Ok(json!({"job-count":5,"jobs":[]})),
    ));
    let failed = run(&f.path, &provider).await.unwrap();
    assert_eq!(failed.status, "failed");
    assert_eq!(failed.visible_jobs, 1);
}

/// Delivers a reply just after the user's cancellation or source toggle,
/// without any timing sleeps, HTTP listeners, or external requests.
struct Interrupted {
    cancel: Option<Arc<AtomicBool>>,
    disable: Option<PathBuf>,
    response: Result<Value, FetchError>,
    requested: std::sync::atomic::AtomicUsize,
}

impl super::http::Fetcher for Interrupted {
    fn get_json<'a>(&'a self, url: &'a str) -> super::http::FetchFuture<'a> {
        Box::pin(async move {
            use std::sync::atomic::Ordering;
            self.requested.fetch_add(1, Ordering::SeqCst);
            assert_eq!(url, JOBICY_API);
            if let Some(path) = &self.disable {
                library::open_writable(path)
                    .unwrap()
                    .execute("UPDATE sync_sources SET enabled=0 WHERE id='jobicy'", [])
                    .unwrap();
            }
            if let Some(cancel) = &self.cancel {
                cancel.store(true, Ordering::Release);
            }
            self.response.clone()
        })
    }
}

#[tokio::test]
async fn interrupted_fetch_preserves_the_catalog_and_a_concurrent_retry_after() {
    for reply in [
        Ok(page(vec![job(2)])),
        Err(FetchError::RetryLater(429, 7_200)),
    ] {
        let f = setup();
        let fixture = Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(page(vec![job(1)]))));
        run(&f.path, &fixture).await.unwrap();
        let prior = search_catalog(&f.library, &f.query, LIBRARY_CATALOG_VERSION)
            .unwrap()
            .items;
        let successful = crate::services::Services::source_info(&f.library)
            .unwrap()
            .into_iter()
            .find(|s| s.kind == "jobicy")
            .unwrap();
        permit_replay(&f.library);
        let cancel = Arc::new(AtomicBool::new(false));
        let throttled = reply.is_err();
        let interrupted = Arc::new(Interrupted {
            cancel: Some(cancel.clone()),
            disable: None,
            response: reply,
            requested: Default::default(),
        });
        let report = run_sync(
            f.path.clone(),
            interrupted.clone(),
            "manual",
            cancel,
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        assert_eq!(report.status, "cancelled");
        assert_eq!(report.sources_ok, 0);
        assert_eq!(report.counts, super::SyncCounts::default());
        assert_eq!(
            interrupted
                .requested
                .load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        let after = crate::services::Services::source_info(&f.library)
            .unwrap()
            .into_iter()
            .find(|s| s.kind == "jobicy")
            .unwrap();
        assert_eq!(after.last_success_at, successful.last_success_at);
        assert_eq!(after.last_fetched, successful.last_fetched);
        assert_eq!(
            search_catalog(&f.library, &f.query, LIBRARY_CATALOG_VERSION)
                .unwrap()
                .items,
            prior
        );
        if throttled {
            assert_eq!(after.last_error.as_deref(), Some("rate_limited"));
            permit_replay(&f.library);
        }
        assert_eq!(run(&f.path, &fixture).await.unwrap_err(), "jobicy_cooldown");
        assert_eq!(fixture.requested().len(), 1);
    }
}

#[tokio::test]
async fn disabling_during_fetch_blocks_subsequent_pages_and_final_commit() {
    for payload in [
        page(vec![job(1)]),
        json!({"jobs":[job(1)],"hasMore":true,"nextCursor":"next"}),
    ] {
        let f = setup();
        let provider = Arc::new(Interrupted {
            cancel: None,
            disable: Some(f.path.clone()),
            response: Ok(payload),
            requested: Default::default(),
        });
        let report = run_sync(
            f.path.clone(),
            provider.clone(),
            "manual",
            Arc::new(AtomicBool::new(false)),
            Arc::new(|_| {}),
        )
        .await
        .unwrap();
        assert_eq!(
            provider.requested.load(std::sync::atomic::Ordering::SeqCst),
            1
        );
        assert_eq!(report.visible_jobs, 0);
        assert_eq!(report.sources_ok, 0);
        assert_eq!(report.counts, super::SyncCounts::default());
        let source = crate::services::Services::source_info(&f.library)
            .unwrap()
            .into_iter()
            .find(|s| s.kind == "jobicy")
            .unwrap();
        assert!(!source.enabled);
        assert!(source.last_success_at.is_none() && source.last_error.is_none());
        assert_eq!(
            run(&f.path, &Arc::new(FakeFetcher::default()))
                .await
                .unwrap_err(),
            "sync_no_sources"
        );
    }
}

#[tokio::test]
async fn complete_feeds_must_not_close_jobs_when_identity_or_count_is_ambiguous() {
    let f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled=id='remotive'", [])
        .unwrap();
    let entry = |id| json!({"id":id,"title":format!("Role {id}"),"company_name":"Example","url":format!("https://remotive.com/remote-jobs/example-{id}"),"description":"Example"});
    let initial = Arc::new(FakeFetcher::default().route(
        super::sources::REMOTIVE_API,
        Ok(json!({"job-count":2,"jobs":[entry(1),entry(2)]})),
    ));
    assert_eq!(run(&f.path, &initial).await.unwrap().counts.added, 2);
    let before = search_catalog(&f.library, &SearchQuery::default(), LIBRARY_CATALOG_VERSION)
        .unwrap()
        .items;
    let mut same_url = entry(3);
    same_url["url"] = entry(1)["url"].clone();
    for payload in [
        json!({"job-count":2,"jobs":[entry(1),entry(1)]}),
        json!({"job-count":2,"jobs":[entry(1),same_url]}),
        json!({"job-count":1,"jobs":[entry(1)],"nextCursor":"more"}),
    ] {
        f.library
            .execute(
                "UPDATE sync_sources SET last_attempt_at=NULL WHERE id='remotive'",
                [],
            )
            .unwrap();
        let malformed =
            Arc::new(FakeFetcher::default().route(super::sources::REMOTIVE_API, Ok(payload)));
        let failure = run(&f.path, &malformed).await.unwrap();
        assert_eq!(failure.status, "failed");
        assert_eq!(failure.counts, super::SyncCounts::default());
        assert_eq!(
            search_catalog(&f.library, &SearchQuery::default(), LIBRARY_CATALOG_VERSION)
                .unwrap()
                .items,
            before
        );
    }
}

#[tokio::test]
async fn invalid_greenhouse_total_does_not_mean_an_empty_board() {
    let f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled=0", [])
        .unwrap();
    f.library.execute(
        "INSERT INTO sync_sources(id,kind,board,label,origin,added_at) VALUES ('greenhouse:fixture','greenhouse','fixture','Fixture','user',?1)", [now_rfc3339()]
    ).unwrap();
    let url = super::greenhouse_list_url("fixture", true);
    let initial=Arc::new(FakeFetcher::default().route(&url,Ok(json!({
        "meta":{"total":1},"jobs":[{"id":1,"title":"Engineer","absolute_url":"https://job-boards.greenhouse.io/fixture/jobs/1"}]
    }))));
    assert_eq!(run(&f.path, &initial).await.unwrap().counts.added, 1);
    for payload in [
        json!({"jobs":[],"meta":{"total":"invalid"}}),
        json!({"jobs":[],"meta":{"total":1}}),
        json!({"jobs":[],"hasMore":true}),
    ] {
        f.library
            .execute(
                "UPDATE sync_sources SET last_attempt_at=NULL WHERE id='greenhouse:fixture'",
                [],
            )
            .unwrap();
        let broken = Arc::new(FakeFetcher::default().route(&url, Ok(payload)));
        let report = run(&f.path, &broken).await.unwrap();
        assert_eq!(report.status, "failed");
        assert_eq!(report.counts.closed, 0);
        assert_eq!(report.visible_jobs, 1);
    }
}

#[tokio::test]
async fn partial_sync_updates_only_the_successful_source_and_respects_a_503_deadline() {
    let f = setup();
    let first = Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(page(vec![job(1)]))));
    run(&f.path, &first).await.unwrap();
    let earlier = unix_to_rfc3339(now_unix() - 7200);
    f.library
        .execute(
            "UPDATE sync_sources SET last_attempt_at=?1,last_success_at=?1 WHERE id='jobicy'",
            [&earlier],
        )
        .unwrap();
    f.library
        .execute("UPDATE sync_sources SET enabled=1 WHERE id='remoteok'", [])
        .unwrap();
    let mixed=Arc::new(FakeFetcher::default()
        .route(JOBICY_API,Err(FetchError::RetryLater(503,7_200)))
        .route(super::REMOTEOK_API,Ok(json!([{"legal":"notice"},{"id":"77","company":"Example","position":"Designer","url":"https://remoteok.com/remote-jobs/77"}]))));
    let report = run(&f.path, &mixed).await.unwrap();
    assert_eq!(report.status, "partial");
    assert_eq!(
        (
            report.sources_ok,
            report.sources_failed,
            report.counts.added,
            report.counts.closed
        ),
        (1, 1, 1, 0)
    );
    assert_eq!(report.visible_jobs, 2);
    assert_eq!(mixed.requested().len(), 2);
    let sources = crate::services::Services::source_info(&f.library).unwrap();
    let failed = sources.iter().find(|s| s.kind == "jobicy").unwrap();
    assert_eq!(failed.last_success_at.as_ref(), Some(&earlier));
    assert_ne!(failed.last_attempt_at, failed.last_success_at);
    assert_eq!(failed.last_error.as_deref(), Some("http_503"));
    assert_eq!((failed.last_fetched, failed.active_jobs), (Some(1), 1));
    let complete = sources.iter().find(|s| s.kind == "remoteok").unwrap();
    assert!(complete.last_success_at.is_some() && complete.last_error.is_none());
    permit_replay(&f.library);
    assert_eq!(run(&f.path, &mixed).await.unwrap_err(), "sources_cooldown");
    assert_eq!(mixed.requested().len(), 2);
}

#[tokio::test]
async fn malformed_cursors_are_not_an_end_of_stream() {
    let f = setup();
    for invalid in [
        json!({"jobs":[job(1)],"hasMore":"yes"}),
        json!({"jobs":[job(1)],"jobCount":"one"}),
    ] {
        permit_replay(&f.library);
        let provider = Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(invalid)));
        let report = run(&f.path, &provider).await.unwrap();
        assert_eq!(report.status, "failed");
        assert_eq!(report.visible_jobs, 0);
    }
    f.library
        .execute("UPDATE sync_sources SET enabled=id='himalayas'", [])
        .unwrap();
    let invalid = json!({"jobs":[],"nextCursor":{"invalid":true}});
    let provider = Arc::new(
        FakeFetcher::default().route("https://himalayas.app/jobs/api?limit=20", Ok(invalid)),
    );
    let report = run(&f.path, &provider).await.unwrap();
    assert_eq!(report.status, "failed");
    assert_eq!(provider.requested().len(), 1);
    assert_eq!(report.visible_jobs, 0);
}

/// Count visible primary records only; a newer edit or first observation
/// must never turn an undated post into one published in the past week.
fn active_dates(library: &Connection, as_of: &str) -> [i64; 4] {
    dates_for(library, as_of, None)
}

fn dates_for(library: &Connection, as_of: &str, source: Option<&str>) -> [i64; 4] {
    let cutoff = unix_to_rfc3339(crate::timeutil::parse_iso8601(as_of).unwrap() - 7 * 86_400);
    library
        .query_row(
            "SELECT count(*) FILTER (WHERE j.posted_at >= ?1 AND j.posted_at <= ?2),
                count(*) FILTER (WHERE j.posted_at < ?1),
                count(*) FILTER (WHERE j.posted_at IS NULL),
                count(*) FILTER (WHERE j.posted_at > ?2)
         FROM job_meta m JOIN jobs j ON j.id=m.job_id
           WHERE m.status='active' AND m.duplicate_of IS NULL AND j.snapshot_version <> 'withdrawn'
           AND (?3 IS NULL OR j.source=?3)",
            rusqlite::params![cutoff, as_of, source],
            |r| Ok([r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
        )
        .unwrap()
}

/// The live client below is reachable only from the ignored test, and then
/// only for the named connector. No retry, no auth, no account, no raw logs.
struct CycleCapture {
    kind: String,
    client: HttpFetcher,
    pages: std::sync::Mutex<CyclePages>,
}

#[derive(Default)]
struct CyclePages {
    offline: FakeFetcher,
    bytes: usize,
    network_us: u128,
    decode_us: u128,
}

impl super::http::Fetcher for CycleCapture {
    fn get_json<'a>(&'a self, url: &'a str) -> super::http::FetchFuture<'a> {
        Box::pin(async move {
            use super::sources::{JOBTECH_API, REMOTEOK_API};
            use std::time::Instant;
            let count = {
                let pages = self.pages.lock().unwrap();
                let known = &pages.offline.routes;
                let allowed = match self.kind.as_str() {
                    "remoteok" => known.is_empty() && url == REMOTEOK_API,
                    "jobtech" => {
                        known.len() < 20
                            && url
                                .strip_prefix(JOBTECH_API)
                                .is_some_and(|q| q.starts_with("?limit=100&offset="))
                    }
                    "jobicy" => {
                        known.len() < 100
                            && url
                                .strip_prefix(JOBICY_API)
                                .is_some_and(|q| q.is_empty() || q.starts_with("&cursor="))
                    }
                    _ => false,
                };
                if !allowed || known.contains_key(url) || pages.bytes >= 64 * 1024 * 1024 {
                    return Err(FetchError::Decode);
                }
                known.len() + 1
            };
            let clock = Instant::now();
            let (status, bytes) = self.client.download(url).await.map_err(|(e, _)| {
                eprintln!(
                    "UTC={} source={} page={count} error={}",
                    now_rfc3339(),
                    self.kind,
                    e.code()
                );
                self.pages
                    .lock()
                    .unwrap()
                    .offline
                    .routes
                    .insert(url.to_owned(), Err(e.clone()));
                e
            })?;
            let network_us = clock.elapsed().as_micros();
            let decode = Instant::now();
            let raw: Value = serde_json::from_slice(&bytes).map_err(|_| FetchError::Decode)?;
            let decode_us = decode.elapsed().as_micros();
            let mut pages = self.pages.lock().unwrap();
            eprintln!("UTC={} source={} page={count} HTTP={status} bytes={} network_us={network_us} decode_us={decode_us}",
                now_rfc3339(), self.kind, bytes.len());
            pages.network_us += network_us;
            pages.decode_us += decode_us;
            pages.bytes += bytes.len();
            pages.offline.routes.insert(url.to_owned(), Ok(raw.clone()));
            Ok(raw)
        })
    }
}

const PORTFOLIO: [&str; 3] = ["jobicy", "jobtech", "remoteok"];

struct PortfolioCapture {
    feeds: [CycleCapture; 3],
    jobicy_not_before: i64,
}

impl super::http::Fetcher for PortfolioCapture {
    fn get_json<'a>(&'a self, url: &'a str) -> super::http::FetchFuture<'a> {
        // No FX, settings, profile, AI, job detail, application or status calls.
        // Each designated client enforces its exact URL and page limits too.
        let n = if url.starts_with(JOBICY_API) {
            0
        } else if url.starts_with(super::sources::JOBTECH_API) {
            1
        } else if url == super::REMOTEOK_API {
            2
        } else {
            return Box::pin(async { Err(FetchError::Decode) });
        };
        Box::pin(async move {
            if n == 0 && url == JOBICY_API {
                // Independent connector timers share one temporary library.
                // A Jobicy cooldown must never be shortened to start the others.
                let begun = std::time::Instant::now();
                eprintln!(
                    "jobicy_gate_utc={}",
                    unix_to_rfc3339(self.jobicy_not_before)
                );
                loop {
                    let now = now_unix();
                    if now >= self.jobicy_not_before && now.rem_euclid(3600) >= 60 {
                        break;
                    }
                    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
                }
                eprintln!(
                    "jobicy_start={} intentional_wait_us={}",
                    now_rfc3339(),
                    begun.elapsed().as_micros()
                );
            }
            super::http::Fetcher::get_json(&self.feeds[n], url).await
        })
    }
}

impl PortfolioCapture {
    fn into_replay(self) -> FakeFetcher {
        let mut all = FakeFetcher::default();
        for captured in self.feeds {
            let pages = captured.pages.into_inner().unwrap();
            eprintln!(
                "source={} pages={} bytes={} paced_network_us={} decode_us={}",
                captured.kind,
                pages.offline.routes.len(),
                pages.bytes,
                pages.network_us,
                pages.decode_us
            );
            all.routes.extend(pages.offline.routes);
        }
        all
    }
}

async fn selected_portfolio(
    f: &Fixture,
    provider: Arc<dyn super::http::Fetcher>,
) -> Result<SyncRunReport, String> {
    super::run_selected(
        f.path.clone(),
        provider,
        "manual",
        Arc::new(AtomicBool::new(false)),
        Arc::new(|state| {
            if let Some(name) = state.current {
                eprintln!(
                    "UTC={} completed={name} finished_sources={} cumulative_added={}",
                    now_rfc3339(),
                    state.done,
                    state.counts.added
                );
            }
        }),
        Some(PORTFOLIO.map(str::to_owned).to_vec()),
    )
    .await
}

#[derive(Debug, PartialEq, Eq)]
struct PortfolioTotals {
    rows: i64,
    active: i64,
    stale: i64,
    closed: i64,
    duplicate_active: i64,
    duplicate_stale: i64,
    buckets: [i64; 4],
}

fn audit_portfolio(library: &Connection, report: &SyncRunReport, as_of: &str) -> PortfolioTotals {
    // One read transaction and one UTC boundary across providers. Never
    // aggregate independent smoke runs or sum unverifiable provider totals.
    let db = library.unchecked_transaction().unwrap();
    let finished_at: String = db
        .query_row(
            "SELECT finished_at FROM sync_runs WHERE id=?1",
            [report.run_id],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(finished_at, report.finished_at);
    let health = crate::services::Services::source_info(&db).unwrap();
    let mut total = 0;
    for feed in health {
        if !PORTFOLIO.contains(&feed.kind.as_str()) {
            assert!(feed.last_attempt_at.is_none());
            continue;
        }
        let by_date = dates_for(&db, as_of, Some(&feed.kind));
        assert_eq!(
            u64::try_from(by_date.iter().sum::<i64>()).unwrap(),
            feed.active_jobs
        );
        total += feed.active_jobs;
        eprintln!("source={} success={:?} error={:?} received={:?} inserted={} updated={} primary_active={} stale={} published_168h={} older={} undated={} future={}",
            feed.kind, feed.last_success_at, feed.last_error, feed.last_fetched, feed.last_added,
            feed.last_updated, feed.active_jobs, feed.stale_jobs, by_date[0], by_date[1], by_date[2], by_date[3]);
    }
    let buckets = active_dates(&db, as_of);
    let totals = db
        .query_row(
            "SELECT count(*),
            count(*) FILTER (WHERE status='active' AND duplicate_of IS NULL),
            count(*) FILTER (WHERE status='stale' AND duplicate_of IS NULL),
            count(*) FILTER (WHERE status='closed'),
            count(*) FILTER (WHERE status='active' AND duplicate_of IS NOT NULL),
            count(*) FILTER (WHERE status='stale' AND duplicate_of IS NOT NULL) FROM job_meta",
            [],
            |r| {
                Ok(PortfolioTotals {
                    rows: r.get(0)?,
                    active: r.get(1)?,
                    stale: r.get(2)?,
                    closed: r.get(3)?,
                    duplicate_active: r.get(4)?,
                    duplicate_stale: r.get(5)?,
                    buckets,
                })
            },
        )
        .unwrap();
    let broken: i64 = db.query_row(
        "SELECT count(*) FROM job_meta child LEFT JOIN job_meta parent ON parent.job_id=child.duplicate_of
         WHERE child.status='active' AND child.duplicate_of IS NOT NULL
             AND (parent.job_id IS NULL OR parent.status<>'active' OR parent.duplicate_of IS NOT NULL)",
        [], |r|r.get(0)
    ).unwrap();
    db.commit().unwrap();
    eprintln!("as_of={as_of} rows={} active_unique={} published_168h={} older={} undated={} future={} stale={} closed={} duplicate_active={} duplicate_stale={} broken_primary={broken}",
        totals.rows, totals.active, buckets[0], buckets[1], buckets[2], buckets[3],
        totals.stale, totals.closed, totals.duplicate_active, totals.duplicate_stale);
    assert_eq!(broken, 0);
    assert_eq!(totals.active, buckets.iter().sum::<i64>());
    assert_eq!(u64::try_from(totals.active).unwrap(), total);
    assert_eq!(
        totals.active
            + totals.stale
            + totals.closed
            + totals.duplicate_active
            + totals.duplicate_stale,
        totals.rows
    );
    totals
}

async fn check_portfolio<T: super::http::Fetcher + 'static>(
    provider: T,
    into_replay: impl FnOnce(T) -> FakeFetcher,
) -> PortfolioTotals {
    let f = setup();
    f.library
        .execute(
            "UPDATE sync_sources SET enabled=id IN ('remoteok','jobicy','jobtech')",
            [],
        )
        .unwrap();
    let query = SearchQuery {
        sources: PORTFOLIO.map(str::to_owned).to_vec(),
        ..f.query.clone()
    };
    workspace::save_saved_search(
        &f.user,
        &SavedSearchInput {
            id: Some(f.search_id.clone()),
            name: "Three public feeds".into(),
            query: query.clone(),
            notify: true,
        },
    )
    .unwrap();
    let first = Arc::new(provider);
    let timing = std::time::Instant::now();
    let report = selected_portfolio(&f, first.clone()).await.unwrap();
    let elapsed_us = timing.elapsed().as_micros();
    // Drop every HTTP client before replay. Saved inputs are never sent
    // to any provider and are discarded when this temporary fixture ends.
    let replay = Arc::new(into_replay(
        Arc::try_unwrap(first).unwrap_or_else(|_| panic!("unfinished tasks")),
    ));
    eprintln!(
        "portfolio start={} finish={} full_sync_us={elapsed_us} ok={} failed={} status={}",
        report.started_at,
        report.finished_at,
        report.sources_ok,
        report.sources_failed,
        report.status
    );
    let totals = audit_portfolio(&f.library, &report, &report.finished_at);
    let search = std::time::Instant::now();
    let found = search_catalog(&f.library, &query, LIBRARY_CATALOG_VERSION).unwrap();
    let search_us = search.elapsed().as_micros();
    let clock = std::time::Instant::now();
    evaluate_saved_searches(&f.user, &f.library).unwrap();
    let alerts = workspace::unread_alert_count(&f.user).unwrap();
    eprintln!(
        "first_search_us={search_us} alerts={alerts} alert_us={}",
        clock.elapsed().as_micros()
    );
    assert_eq!(found.total, Some(u64::try_from(totals.active).unwrap()));
    assert_eq!(i64::from(alerts), totals.active);
    assert_eq!(
        selected_portfolio(&f, replay.clone())
            .await
            .expect_err("rate guard"),
        "sources_cooldown"
    );
    assert!(replay.requested().is_empty());
    // Reset only the disposable fixture's request window and initial cursor.
    // No accessible network client remains; only captured JSON is available.
    f.library
        .execute(
            "UPDATE sync_sources SET last_attempt_at=NULL, cursor=NULL WHERE enabled=1",
            [],
        )
        .unwrap();
    let second = selected_portfolio(&f, replay.clone()).await.unwrap();
    let after = audit_portfolio(&f.library, &second, &report.finished_at);
    let new_alerts = evaluate_saved_searches(&f.user, &f.library).unwrap();
    eprintln!("memory_only_replay pages={} added={} updated={} closed={} new_alert_groups={} cooldown=blocked",
        replay.requested().len(),second.counts.added,second.counts.updated,second.counts.closed,new_alerts.len());
    assert!(new_alerts.is_empty());
    assert_eq!(second.counts, super::SyncCounts::default());
    assert_eq!(after, totals);
    assert_eq!(
        report.sources_ok, 3,
        "incomplete portfolio; see per-source errors"
    );
    assert_eq!(second.sources_ok, 3);
    totals
}

#[tokio::test]
#[ignore = "bounded opt-in: single authorized three-source portfolio, one temporary library"]
async fn public_portfolio_cycle() {
    assert_eq!(
        std::env::var("GMJ_TEST_PUBLIC_PORTFOLIO").as_deref(),
        Ok("jobicy,jobtech,remoteok")
    );
    let earliest =
        std::env::var("GMJ_TEST_JOBICY_NOT_BEFORE_UTC").expect("authorized Jobicy UTC boundary");
    assert!(earliest.ends_with('Z'));
    let jobicy_not_before = crate::timeutil::parse_iso8601(&earliest).unwrap();
    let clients = PORTFOLIO.map(|kind| CycleCapture {
        kind: kind.to_owned(),
        client: HttpFetcher::new().unwrap(),
        pages: Default::default(),
    });
    check_portfolio(
        PortfolioCapture {
            feeds: clients,
            jobicy_not_before,
        },
        PortfolioCapture::into_replay,
    )
    .await;
}

#[tokio::test]
async fn offline_portfolio_counts_cross_source_duplicates_and_keeps_one_publication_clock() {
    let mut primary = job(1);
    primary["jobGeo"] = json!("Worldwide");
    let provider=FakeFetcher::default()
        .route(JOBICY_API,Ok(page(vec![primary])))
        .route(super::REMOTEOK_API,Ok(json!([
            {"legal":"metadata"},
            {"id":111,"position":"Rust developer 1","company":"Example 1","location":"Worldwide",
                "date":now_rfc3339(),"url":"https://remoteok.com/remote-jobs/111"},
            {"id":222,"position":"Community lead","company":"Second","location":"Worldwide",
                "url":"https://remoteok.com/remote-jobs/222"}
        ])))
        .route("https://jobsearch.api.jobtechdev.se/search?limit=100&offset=0&sort=pubdate-desc",
            Ok(json!({"hits":[{"id":"333","employer":{"name":"Third"},"headline":"Data analyst",
                "publication_date":unix_to_rfc3339(now_unix()-8*86_400)}]})));
    let totals = check_portfolio(provider, |mut captured| {
        assert_eq!(captured.requested().len(), 3, "no FX or other requests");
        captured.requests.get_mut().unwrap().clear();
        captured
    })
    .await;
    assert_eq!(totals.rows, 4);
    assert_eq!(totals.duplicate_active, 1);
    assert_eq!(totals.buckets, [1, 1, 1, 0]);
}

#[tokio::test]
#[ignore = "manual one-cycle opt-in; respect provider cooldowns across isolated runs"]
async fn public_cycle() {
    use std::time::Instant;
    let kind = std::env::var("GMJ_TEST_PUBLIC_CYCLE").expect("choose one authorized source");
    assert!(matches!(kind.as_str(), "remoteok" | "jobicy" | "jobtech"));
    let mut f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled = id = ?1", [&kind])
        .unwrap();
    let query = SearchQuery {
        sources: vec![kind.clone()],
        ..f.query.clone()
    };
    workspace::save_saved_search(
        &f.user,
        &SavedSearchInput {
            id: Some(f.search_id.clone()),
            name: "One public feed".into(),
            query: query.clone(),
            notify: true,
        },
    )
    .unwrap();
    let source = super::load_sources(&f.path).unwrap().pop().unwrap();
    let live = Arc::new(CycleCapture {
        kind: kind.clone(),
        client: HttpFetcher::new().expect("http"),
        pages: Default::default(),
    });
    let timer = Instant::now();
    let report = super::run_selected(
        f.path.clone(),
        live.clone(),
        "manual",
        Arc::new(AtomicBool::new(false)),
        Arc::new(|_| {}),
        Some(vec![kind.clone()]),
    )
    .await
    .expect("selected source");
    let elapsed_us = timer.elapsed().as_micros();
    let pages = Arc::try_unwrap(live)
        .unwrap_or_else(|_| panic!("tasks still running"))
        .pages
        .into_inner()
        .unwrap();
    eprintln!("source={kind} start={} finish={} pages={} bytes={} network_us={} decode_us={} full_cycle_us={elapsed_us} result={}",
        report.started_at, report.finished_at, pages.offline.routes.len(), pages.bytes, pages.network_us,
        pages.decode_us, report.status);
    let health = crate::services::Services::source_info(&f.library)
        .unwrap()
        .into_iter()
        .find(|s| s.kind == kind)
        .unwrap();
    assert_eq!(health.last_error, None);
    assert_eq!(report.status, "completed");
    assert_eq!((report.sources_ok, report.sources_failed), (1, 0));
    let success = health
        .last_success_at
        .as_deref()
        .expect("successful source");
    let buckets = active_dates(&f.library, &report.finished_at);
    eprintln!("as_of={} last_success={success} active_primary_published_168h={} older={} undated={} future={}",
        report.finished_at, buckets[0], buckets[1], buckets[2], buckets[3]);
    assert_eq!(
        u64::try_from(buckets.into_iter().sum::<i64>()).unwrap(),
        health.active_jobs
    );
    let clock = Instant::now();
    let found = search_catalog(&f.library, &query, LIBRARY_CATALOG_VERSION).unwrap();
    let search_us = clock.elapsed().as_micros();
    let clock = Instant::now();
    evaluate_saved_searches(&f.user, &f.library).expect("alert");
    let alerts = workspace::unread_alert_count(&f.user).unwrap();
    let alert_us = clock.elapsed().as_micros();
    let (dupes, inconsistent, closed, latest): (i64, i64, i64, Option<String>) = f
        .library
        .query_row(
            "SELECT count(m.duplicate_of),
                coalesce(sum(p.id IS NOT NULL AND (p.description_text IS NOT j.description_text OR
                    p.location_text IS NOT j.location_text)), 0),
                coalesce(sum(m.status='closed'),0), max(j.posted_at)
         FROM job_meta m JOIN jobs j ON m.job_id=j.id LEFT JOIN jobs p ON p.id=m.duplicate_of",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
        )
        .unwrap();
    eprintln!("received={:?} added={} updated={} active={} stale={} closed={closed} dupes={dupes} inconsistent={inconsistent} latest={latest:?} alerts={alerts} search_us={search_us} alert_us={alert_us}",
        health.last_fetched, report.counts.added, report.counts.updated, health.active_jobs, health.stale_jobs);
    assert_eq!(found.total, Some(health.active_jobs));
    assert_eq!(health.active_jobs, u64::from(alerts));
    assert_eq!(inconsistent, 0);
    assert!(!found.items.is_empty());
    // The live fetcher was dropped above. These repeat checks cannot perform
    // requests even if the provider sent another page or changed its cursor.
    let replay = Arc::new(pages.offline);
    assert!(matches!(
        run(&f.path, &replay).await.expect_err("cooldown").as_str(),
        "sources_cooldown" | "jobicy_cooldown"
    ));
    assert!(replay.requested().is_empty());
    let clock = Instant::now();
    let mapped = super::fetch_source(replay.as_ref(), &f.path, &source, &AtomicBool::new(false))
        .await
        .unwrap();
    let offline_map_us = clock.elapsed().as_micros();
    let replayed =
        super::write_result(&mut f.library, &source, &mapped, &report.finished_at).unwrap();
    assert_eq!(replayed, super::SyncCounts::default());
    assert!(evaluate_saved_searches(&f.user, &f.library)
        .unwrap()
        .is_empty());
    eprintln!("replay_pages={} parsed={} offline_map_us={offline_map_us} added=0 updated=0 alerts=0 cooldown=blocked",
        replay.requested().len(), mapped.jobs.len());
}

#[tokio::test]
#[ignore = "explicit opt-in: one bounded JobSearch GET, no personal search data"]
async fn public_jobtech_smoke() {
    assert_eq!(
        std::env::var("GMJ_TEST_JOBTECH_PUBLIC_GET").as_deref(),
        Ok("yes")
    );
    measure_public_page(
        "jobtech",
        "https://jobsearch.api.jobtechdev.se/search?limit=100&offset=0&sort=pubdate-desc",
    )
    .await;
}

#[tokio::test]
#[ignore = "explicit opt-in: one bounded Remotive GET, no profile"]
async fn public_remotive_smoke() {
    assert_eq!(
        std::env::var("GMJ_TEST_REMOTIVE_PUBLIC_GET").as_deref(),
        Ok("yes")
    );
    measure_public_page("remotive", "https://remotive.com/api/remote-jobs?limit=100").await;
}

async fn measure_public_page(kind: &str, url: &str) {
    use std::time::Instant;
    let mut f = setup();
    f.library
        .execute("UPDATE sync_sources SET enabled = id = ?1", [kind])
        .unwrap();
    let source = super::load_sources(&f.path).unwrap().pop().expect("source");
    let fetcher = HttpFetcher::new().expect("HTTP");
    let start = Instant::now();
    let response = fetcher.download(url).await;
    let network_us = start.elapsed().as_micros();
    let observed = now_rfc3339();
    let (status, body) = match response {
        Ok(page) => page,
        Err((error, _)) => panic!(
            "UTC={observed} url={url} failure={} network_us={network_us}",
            error.code()
        ),
    };
    eprintln!(
        "UTC={observed} url={url} HTTP={status} body_bytes={} network_us={network_us}",
        body.len()
    );
    let start = Instant::now();
    let raw: Value = serde_json::from_slice(&body).expect("JSON response");
    let decode_us = start.elapsed().as_micros();
    let start = Instant::now();
    let name = if kind == "jobtech" { "hits" } else { "jobs" };
    let items = raw[name].as_array().expect("items array");
    let provider_total = raw.pointer("/total/value").and_then(Value::as_u64);
    let jobs = items
        .iter()
        .filter_map(if kind == "jobtech" {
            super::sources::parse_jobtech
        } else {
            super::sources::parse_remotive
        })
        .collect::<Vec<_>>();
    let parse_us = start.elapsed().as_micros();
    let latest = jobs.iter().filter_map(|job| job.posted_at.as_deref()).max();
    let dated = jobs.iter().filter(|job| job.posted_at.is_some()).count();
    let local_times = items
        .iter()
        .filter_map(|item| item["publication_date"].as_str())
        .filter(|value| value.len() == 19)
        .count();
    eprintln!("provider_total={provider_total:?} received={} parsed={} latest_normalized={latest:?} dated={dated} no_tz_suffix={local_times} decode_us={decode_us} parse_us={parse_us}", items.len(), jobs.len());
    assert!((1..=100).contains(&items.len()) && !jobs.is_empty());
    let result = super::SourceResult {
        jobs,
        fetched: Some(items.len()),
        ..Default::default()
    };
    let start = Instant::now();
    let first = super::write_result(&mut f.library, &source, &result, &observed).expect("import");
    let write_us = start.elapsed().as_micros();
    let start = Instant::now();
    let expired = library::apply_lifecycle(&f.library, now_unix(), &[]).expect("age");
    let lifecycle_us = start.elapsed().as_micros();
    let query = SearchQuery {
        sources: vec![kind.into()],
        freshness: Freshness::Active,
        ..SearchQuery::default()
    };
    let start = Instant::now();
    let page = search_catalog(&f.library, &query, LIBRARY_CATALOG_VERSION).expect("active search");
    let search_us = start.elapsed().as_micros();
    let (duplicates, mismatches): (i64,i64) = f.library.query_row(
        "SELECT count(*), coalesce(sum(j.description_text <> p.description_text OR j.location_text <> p.location_text),0)
         FROM job_meta m JOIN jobs j ON j.id=m.job_id JOIN jobs p ON p.id=m.duplicate_of
         WHERE m.status = 'active'", [], |row| Ok((row.get(0)?, row.get(1)?))
    ).unwrap();
    let replay = super::write_result(&mut f.library, &source, &result, &observed).expect("replay");
    eprintln!("added={} active_primary={:?} duplicates={duplicates} inconsistent={mismatches} expired={expired} replay_added={} write_us={write_us} lifecycle_us={lifecycle_us} first_search_us={search_us}",
        first.added, page.total, replay.added);
    assert_eq!(mismatches, 0);
    assert_eq!(replay.added, 0);
    assert!(!page.items.is_empty());
    let health = crate::services::Services::source_info(&f.library)
        .expect("metrics")
        .into_iter()
        .find(|s| s.kind == kind)
        .unwrap();
    assert_eq!(health.last_fetched, Some(items.len() as u64));
    assert_eq!(page.total, Some(health.active_jobs));
    assert!(health.last_success_at.is_some() && health.next_eligible_at.is_some());
}

#[tokio::test]
#[ignore = "explicit opt-in: one public Himalayas page, no profile, no credentials"]
async fn public_himalayas_smoke() {
    use std::time::Instant;
    assert_eq!(
        std::env::var("GMJ_TEST_HIMALAYAS_PUBLIC_GET").as_deref(),
        Ok("yes")
    );
    let mut f = setup();
    let url = "https://himalayas.app/jobs/api?limit=20";
    f.library
        .execute("UPDATE sync_sources SET enabled = id = 'himalayas'", [])
        .unwrap();
    let source = super::load_sources(&f.path).unwrap().pop().expect("source");
    let fetcher = HttpFetcher::new().expect("http");
    let start = Instant::now();
    let (status, body) = fetcher.download(url).await.expect("single anonymous GET");
    let network_us = start.elapsed().as_micros();
    let observed = now_rfc3339();
    eprintln!(
        "UTC={observed} url={url} HTTP={status} response_bytes={} network_us={network_us}",
        body.len()
    );
    let start = Instant::now();
    let raw: Value = serde_json::from_slice(&body).expect("json");
    let decode_us = start.elapsed().as_micros();
    let start = Instant::now();
    let (jobs, next) = super::sources::parse_himalayas(&raw);
    let parse_us = start.elapsed().as_micros();
    let received = raw["jobs"].as_array().expect("job list").len();
    let total = raw.get("totalCount").and_then(Value::as_u64);
    assert!(jobs.iter().all(|j| j.posted_at.is_none()));
    let updated = raw["jobs"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|j| j["pubDate"].as_i64())
        .filter_map(crate::timeutil::unix_any_to_rfc3339)
        .max();
    eprintln!("received={received} provider_total={total:?} more={} parsed={} latest_update={updated:?} json_decode_us={decode_us} parser_us={parse_us}", next.is_some(), jobs.len());
    assert!((1..=20).contains(&received));
    assert_eq!(received, jobs.len());
    assert!(jobs
        .iter()
        .all(|job| job.source_url.starts_with("https://himalayas.app/")));
    let result = super::SourceResult {
        jobs,
        ..Default::default()
    };
    let start = Instant::now();
    let imported =
        super::write_result(&mut f.library, &source, &result, &observed).expect("upsert");
    let db_write_us = start.elapsed().as_micros();
    let start = Instant::now();
    let expired = library::apply_lifecycle(&f.library, now_unix(), &[]).expect("age");
    let lifecycle_us = start.elapsed().as_micros();
    let query = SearchQuery {
        sources: vec!["himalayas".into()],
        freshness: Freshness::Active,
        ..SearchQuery::default()
    };
    let page = search_catalog(&f.library, &query, LIBRARY_CATALOG_VERSION).unwrap();
    let active = page.items.len();
    let duplicates: i64 = f
        .library
        .query_row(
            "SELECT count(*) FROM job_meta WHERE duplicate_of IS NOT NULL AND status='active'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    let mut linked = 0;
    for summary in &page.items {
        let detail = get_job_detail(&f.library, &summary.id).unwrap();
        assert_eq!(detail.posted_at, None, "provider update is not publication");
        let original = raw["jobs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|v| v["guid"].as_str() == Some(detail.source_url.as_str()))
            .expect("original");
        assert_eq!(
            detail.apply_url.as_deref(),
            original["applicationLink"].as_str()
        );
        if detail.apply_url.is_some() {
            linked += 1;
        }
        assert!(detail.lifecycle.unwrap().source_synced_at.is_some());
    }
    let replay = super::write_result(&mut f.library, &source, &result, &observed).unwrap();
    eprintln!("added={} active_primary={active} duplicates={duplicates} expired={expired} exact_apply={linked} replay_added={} db_write_us={db_write_us} lifecycle_us={lifecycle_us}", imported.added, replay.added);
    assert_eq!(imported.added, received as u64);
    assert_eq!(replay.added, 0);
    assert!(active > 0);
}

#[tokio::test]
#[ignore = "explicit opt-in: one anonymous public GET to Jobicy, no profile or credentials"]
async fn public_jobicy_smoke() {
    assert_eq!(
        std::env::var("GMJ_TEST_JOBICY_PUBLIC_GET").as_deref(),
        Ok("yes")
    );
    let f = setup();
    let fetcher = HttpFetcher::new().expect("http client");
    let mut sample = fetcher
        .attempt("https://jobicy.com/api/jobs?count=10")
        .await
        .expect("one unkeyed public sample");
    let rows = sample["jobs"].as_array().expect("public response").len();
    assert!((1..=10).contains(&rows));
    // Cap this explicit check to a single page. All additional passes replay
    // that response from memory; the actual ingest/search/alerts path is used.
    sample["nextCursor"] = Value::Null;
    sample["hasMore"] = Value::Bool(false);
    let provider = Arc::new(FakeFetcher::default().route(JOBICY_API, Ok(sample)));
    let report = run(&f.path, &provider).await.unwrap();
    assert_eq!(report.status, "completed");
    assert_eq!(report.counts.added, rows as u64);
    assert_eq!(provider.requested(), [JOBICY_API]);
    let results = search_catalog(&f.library, &f.query, LIBRARY_CATALOG_VERSION).expect("read");
    assert!(!results.items.is_empty());
    for job in &results.items {
        let detail = get_job_detail(&f.library, &job.id).expect("detail");
        let lifecycle = detail.lifecycle.unwrap();
        assert_eq!(job.status, Some(JobStatus::Active));
        assert_eq!(detail.attribution, "Jobicy");
        assert!(detail.source_url.starts_with("https://jobicy.com/jobs/"));
        assert!(
            detail.posted_at.is_some()
                && lifecycle.source_synced_at.is_some()
                && lifecycle.last_seen_at.is_some()
        );
        assert!(job.id.as_i64().unwrap() >= (1_i64 << 52));
    }
    let alerts = evaluate_saved_searches(&f.user, &f.library).expect("record");
    let ids = workspace::alert_job_ids(&f.user, &f.search_id, true).expect("alert ids");
    assert_eq!(ids.len(), results.items.len());
    assert_eq!(alerts, [("Jobicy".to_owned(), ids.len())]);
    let blocked = run(&f.path, &provider).await.expect_err("limit");
    assert_eq!(blocked, "jobicy_cooldown");
    permit_replay(&f.library);
    let replay = run(&f.path, &provider).await.unwrap();
    assert_eq!(replay.status, "completed");
    assert_eq!(replay.counts.added, 0);
    assert_eq!(replay.counts.updated, 0);
    assert!(evaluate_saved_searches(&f.user, &f.library)
        .unwrap()
        .is_empty());
    eprintln!("UTC={} Jobicy returned={} ingested={} active={} alerts={} in-memory replay added=0 updated=0 new-alerts=0; cooldown=blocked",
        report.finished_at, rows, report.counts.added, results.items.len(), ids.len());
}
