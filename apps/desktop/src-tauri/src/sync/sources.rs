//! Connectors for public job APIs. Every parser is a pure function from the API's
//! JSON to `IncomingJob`s so it can be tested without the network.
//!
//! Terms: every source asks for attribution and a link back to the original
//! posting. GiveMeJob! stores the source, attribution and original URL with each
//! vacancy and always opens the source page for applying.

use serde_json::Value;

use crate::{
    geo::{country_from_name, parse_location},
    library::ingest::{
        infer_seniority, parse_employment_type, parse_remote_mode, IncomingJob, IncomingSalary,
    },
    search::dto::{RemoteMode, Seniority},
    textutil::{html_to_text, tidy_text},
    timeutil::{normalize_iso, unix_any_to_rfc3339},
};

pub(crate) const HIMALAYAS_API: &str = "https://himalayas.app/jobs/api";
pub(crate) const ARBEITNOW_API: &str = "https://www.arbeitnow.com/api/job-board-api";
pub(crate) const REMOTEOK_API: &str = "https://remoteok.com/api";
pub(crate) const JOBICY_API: &str = "https://jobicy.com/api/jobs?count=100";
pub(crate) const JOBTECH_API: &str = "https://jobsearch.api.jobtechdev.se/search";
pub(crate) const REMOTIVE_API: &str = "https://remotive.com/api/remote-jobs";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SourceKind {
    Himalayas,
    Greenhouse,
    Lever,
    Ashby,
    Arbeitnow,
    RemoteOk,
    Jobicy,
    JobTech,
    Remotive,
    Trudvsem,
}

impl SourceKind {
    pub(crate) fn parse(value: &str) -> Option<Self> {
        Some(match value {
            "himalayas" => Self::Himalayas,
            "greenhouse" => Self::Greenhouse,
            "lever" => Self::Lever,
            "ashby" => Self::Ashby,
            "arbeitnow" => Self::Arbeitnow,
            "remoteok" => Self::RemoteOk,
            "jobicy" => Self::Jobicy,
            "jobtech" => Self::JobTech,
            "remotive" => Self::Remotive,
            "trudvsem" => Self::Trudvsem,
            _ => return None,
        })
    }

    pub(crate) fn as_str(self) -> &'static str {
        match self {
            Self::Himalayas => "himalayas",
            Self::Greenhouse => "greenhouse",
            Self::Lever => "lever",
            Self::Ashby => "ashby",
            Self::Arbeitnow => "arbeitnow",
            Self::RemoteOk => "remoteok",
            Self::Jobicy => "jobicy",
            Self::JobTech => "jobtech",
            Self::Remotive => "remotive",
            Self::Trudvsem => "trudvsem",
        }
    }

    pub(crate) fn is_board(self) -> bool {
        matches!(self, Self::Greenhouse | Self::Lever | Self::Ashby)
    }

    pub(crate) fn cooldown(self) -> i64 {
        match self {
            Self::Remotive | Self::Trudvsem => 6 * 3600,
            Self::Himalayas => 2 * 3600,
            Self::Jobicy | Self::RemoteOk | Self::Arbeitnow => 3600,
            // JobSearch documents pagination and HTTP 429, not an hourly
            // polling requirement. At most 20 paced pages per manual pass.
            Self::JobTech | Self::Greenhouse | Self::Lever | Self::Ashby => 15 * 60,
        }
    }

    pub(crate) fn coverage(self) -> &'static str {
        match self {
            Self::Greenhouse | Self::Lever | Self::Ashby => "board",
            Self::Himalayas | Self::JobTech | Self::Trudvsem => "sample",
            _ => "window",
        }
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value
        .get(key)
        .and_then(|field| match field {
            Value::String(text) => Some(text.trim().to_owned()),
            Value::Number(number) => Some(number.to_string()),
            _ => None,
        })
        .filter(|text| !text.is_empty())
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value
        .get(key)
        .and_then(|field| match field {
            Value::Number(number) => number.as_f64(),
            Value::String(text) => text.trim().replace(',', "").parse::<f64>().ok(),
            _ => None,
        })
        .filter(|number| number.is_finite() && *number > 0.0)
}

fn integer(value: &Value, key: &str) -> Option<i64> {
    value.get(key).and_then(|field| match field {
        Value::Number(number) => number.as_i64(),
        Value::String(text) => text.trim().parse::<i64>().ok(),
        _ => None,
    })
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    value
        .get(key)
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(Value::as_str)
                .map(|item| item.trim().to_owned())
                .filter(|item| !item.is_empty())
                .collect()
        })
        .unwrap_or_default()
}

fn salary_period(value: &str) -> Option<String> {
    let lower = value.to_lowercase();
    let period = if lower.contains("hour") {
        "hour"
    } else if lower.contains("week") {
        "week"
    } else if lower.contains("month") {
        "month"
    } else if lower.contains("day") || lower.contains("daily") {
        "day"
    } else if lower.contains("year") || lower.contains("annual") {
        "year"
    } else {
        return None;
    };
    Some(period.to_owned())
}

fn salary(
    min: Option<f64>,
    max: Option<f64>,
    currency: Option<String>,
    period: Option<String>,
) -> Option<IncomingSalary> {
    if min.is_none() && max.is_none() {
        return None;
    }
    let currency = currency
        .map(|value| value.trim().to_ascii_uppercase())
        .filter(|value| value.len() == 3 && value.bytes().all(|byte| byte.is_ascii_alphabetic()));
    Some(IncomingSalary {
        min,
        max,
        currency,
        period: period.or_else(|| Some("year".to_owned())),
    })
}

fn himalayas_seniority(values: &[String], title: &str) -> Option<Seniority> {
    for value in values {
        let lower = value.to_lowercase();
        let parsed = if lower.contains("entry") || lower.contains("junior") {
            Some(Seniority::Junior)
        } else if lower.contains("mid") {
            Some(Seniority::Middle)
        } else if lower.contains("senior") {
            Some(Seniority::Senior)
        } else if lower.contains("manager") {
            Some(Seniority::Manager)
        } else if lower.contains("director") {
            Some(Seniority::Director)
        } else if lower.contains("executive") {
            Some(Seniority::Executive)
        } else if lower.contains("intern") {
            Some(Seniority::Intern)
        } else {
            None
        };
        if parsed.is_some() {
            return parsed;
        }
    }
    infer_seniority(title)
}

/// Himalayas: remote-only feed, newest first, cursor pagination, 60-day listings.
pub(crate) fn parse_himalayas(page: &Value) -> (Vec<IncomingJob>, Option<String>) {
    let next = text(page, "nextCursor");
    let jobs = page
        .get("jobs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let guid = text(item, "guid")?;
                    let original = reqwest::Url::parse(&guid).ok()?;
                    if original.scheme() != "https"
                        || original.host_str() != Some("himalayas.app")
                        || !original.username().is_empty()
                        || original.password().is_some()
                        || original.port().is_some()
                    {
                        return None;
                    }
                    let title = text(item, "title")?;
                    let company = text(item, "companyName")?;
                    let restrictions = strings(item, "locationRestrictions");
                    let country = restrictions
                        .iter()
                        .find_map(|value| country_from_name(value));
                    let location_text = if restrictions.is_empty() {
                        "Worldwide".to_owned()
                    } else {
                        restrictions.join(", ")
                    };
                    let mut tags = strings(item, "categories")
                        .into_iter()
                        .map(|tag| tag.replace('-', " "))
                        .collect::<Vec<_>>();
                    tags.extend(strings(item, "parentCategories"));
                    Some(IncomingJob {
                        source: "himalayas",
                        source_job_id: guid.clone(),
                        seniority: himalayas_seniority(&strings(item, "seniority"), &title),
                        employment_type: text(item, "employmentType")
                            .and_then(|value| parse_employment_type(&value)),
                        salary: salary(
                            number(item, "minSalary"),
                            number(item, "maxSalary"),
                            text(item, "currency"),
                            text(item, "salaryPeriod").and_then(|value| salary_period(&value)),
                        ),
                        description: html_to_text(&text(item, "description").unwrap_or_default()),
                        // Himalayas defines pubDate as the last update, not
                        // the publication date. It must not qualify as a new post.
                        posted_at: None,
                        expires_at: integer(item, "expiryDate").and_then(unix_any_to_rfc3339),
                        apply_url: text(item, "applicationLink"),
                        source_url: guid,
                        attribution: "Himalayas".to_owned(),
                        remote_mode: Some(RemoteMode::Remote),
                        country: country.map(str::to_owned),
                        city: None,
                        location_text,
                        title,
                        company,
                        tags,
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (jobs, next)
}

pub(crate) fn greenhouse_list_url(board: &str, content: bool) -> String {
    format!(
        "https://boards-api.greenhouse.io/v1/boards/{board}/jobs{}",
        if content { "?content=true" } else { "" }
    )
}

fn greenhouse_remote(item: &Value, location: &str) -> Option<RemoteMode> {
    let metadata = item
        .get("metadata")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| {
            let name = text(entry, "name")?.to_lowercase();
            (name.contains("location type")
                || name.contains("workplace")
                || name.contains("remote"))
            .then(|| text(entry, "value"))
            .flatten()
        })
        .collect::<Vec<_>>()
        .join(" ");
    parse_remote_mode(&metadata).or_else(|| parse_remote_mode(location))
}

/// A Greenhouse job with content (from `?content=true` or the single-job endpoint).
pub(crate) fn parse_greenhouse_job(
    board: &str,
    company_label: &str,
    item: &Value,
) -> Option<IncomingJob> {
    let id = text(item, "id")?;
    let title = text(item, "title")?;
    let location = item
        .get("location")
        .and_then(|location| text(location, "name"))
        .unwrap_or_default();
    let parsed = parse_location(&location);
    let company = text(item, "company_name").unwrap_or_else(|| company_label.to_owned());
    let url = text(item, "absolute_url")?;
    Some(IncomingJob {
        source: "greenhouse",
        source_job_id: format!("{}:{id}", board.to_lowercase()),
        seniority: infer_seniority(&title),
        employment_type: None,
        salary: None,
        description: html_to_text(&text(item, "content").unwrap_or_default()),
        posted_at: text(item, "first_published").and_then(|value| normalize_iso(&value)),
        expires_at: text(item, "application_deadline").and_then(|value| normalize_iso(&value)),
        apply_url: Some(url.clone()),
        source_url: url,
        attribution: format!("{company} via Greenhouse"),
        remote_mode: greenhouse_remote(item, &location)
            .or(parsed.remote.then_some(RemoteMode::Remote)),
        country: parsed.country,
        city: parsed.city,
        location_text: location,
        title,
        company,
        tags: item
            .get("departments")
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|department| text(department, "name"))
            .collect(),
    })
}

pub(crate) fn lever_url(board: &str) -> String {
    format!("https://api.lever.co/v0/postings/{board}?mode=json")
}

pub(crate) fn parse_lever(board: &str, company_label: &str, listing: &Value) -> Vec<IncomingJob> {
    listing
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = text(item, "id")?;
                    let title = text(item, "text")?;
                    let categories = item.get("categories").cloned().unwrap_or(Value::Null);
                    let location = text(&categories, "location").unwrap_or_default();
                    let parsed = parse_location(&location);
                    let country = text(item, "country")
                        .filter(|code| code.len() == 2)
                        .map(|code| code.to_ascii_uppercase())
                        .or(parsed.country);
                    let mut description = text(item, "descriptionPlain").unwrap_or_default();
                    for list in item
                        .get("lists")
                        .and_then(Value::as_array)
                        .into_iter()
                        .flatten()
                    {
                        let heading = text(list, "text").unwrap_or_default();
                        let body = html_to_text(&text(list, "content").unwrap_or_default());
                        description.push_str(&format!("\n\n{heading}\n{body}"));
                    }
                    if let Some(additional) = text(item, "additionalPlain") {
                        description.push_str(&format!("\n\n{additional}"));
                    }
                    let range = item.get("salaryRange").cloned().unwrap_or(Value::Null);
                    let url = text(item, "hostedUrl")?;
                    let workplace = text(item, "workplaceType").unwrap_or_default();
                    Some(IncomingJob {
                        source: "lever",
                        source_job_id: format!("{}:{id}", board.to_lowercase()),
                        seniority: infer_seniority(&title),
                        employment_type: text(&categories, "commitment")
                            .and_then(|value| parse_employment_type(&value)),
                        salary: salary(
                            number(&range, "min"),
                            number(&range, "max"),
                            text(&range, "currency"),
                            text(&range, "interval").and_then(|value| salary_period(&value)),
                        ),
                        description: tidy_text(&description),
                        posted_at: integer(item, "createdAt").and_then(unix_any_to_rfc3339),
                        expires_at: None,
                        apply_url: text(item, "applyUrl"),
                        source_url: url,
                        attribution: format!("{company_label} via Lever"),
                        remote_mode: parse_remote_mode(&workplace)
                            .or_else(|| parse_remote_mode(&location)),
                        country,
                        city: parsed.city,
                        location_text: location,
                        title,
                        company: company_label.to_owned(),
                        tags: [text(&categories, "team"), text(&categories, "department")]
                            .into_iter()
                            .flatten()
                            .collect(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn ashby_url(board: &str) -> String {
    format!("https://api.ashbyhq.com/posting-api/job-board/{board}?includeCompensation=true")
}

pub(crate) fn parse_ashby(board: &str, company_label: &str, listing: &Value) -> Vec<IncomingJob> {
    listing
        .get("jobs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter(|item| {
                    item.get("isListed")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                })
                .filter_map(|item| {
                    let id = text(item, "id")?;
                    let title = text(item, "title")?;
                    let location = text(item, "location").unwrap_or_default();
                    let address = item
                        .get("address")
                        .and_then(|address| address.get("postalAddress"))
                        .cloned()
                        .unwrap_or(Value::Null);
                    let parsed = parse_location(&location);
                    let country = text(&address, "addressCountry")
                        .and_then(|value| country_from_name(&value).map(str::to_owned))
                        .or(parsed.country);
                    let city = text(&address, "addressLocality").or(parsed.city);
                    let workplace = text(item, "workplaceType").unwrap_or_default();
                    let remote_mode = parse_remote_mode(&workplace).or_else(|| {
                        item.get("isRemote")
                            .and_then(Value::as_bool)
                            .and_then(|remote| remote.then_some(RemoteMode::Remote))
                    });
                    let component = item
                        .get("compensation")
                        .and_then(|compensation| compensation.get("summaryComponents"))
                        .and_then(Value::as_array)
                        .and_then(|components| {
                            components.iter().find(|component| {
                                text(component, "compensationType").as_deref() == Some("Salary")
                            })
                        })
                        .cloned()
                        .unwrap_or(Value::Null);
                    let url = text(item, "jobUrl")?;
                    Some(IncomingJob {
                        source: "ashby",
                        source_job_id: format!("{}:{id}", board.to_lowercase()),
                        seniority: infer_seniority(&title),
                        employment_type: text(item, "employmentType")
                            .and_then(|value| parse_employment_type(&value)),
                        salary: salary(
                            number(&component, "minValue"),
                            number(&component, "maxValue"),
                            text(&component, "currencyCode"),
                            text(&component, "interval").and_then(|value| salary_period(&value)),
                        ),
                        description: text(item, "descriptionPlain")
                            .map(|value| tidy_text(&value))
                            .or_else(|| {
                                text(item, "descriptionHtml").map(|value| html_to_text(&value))
                            })
                            .unwrap_or_default(),
                        posted_at: text(item, "publishedAt")
                            .and_then(|value| normalize_iso(&value)),
                        expires_at: None,
                        apply_url: text(item, "applyUrl"),
                        source_url: url,
                        attribution: format!("{company_label} via Ashby"),
                        remote_mode,
                        country,
                        city,
                        location_text: location,
                        title,
                        company: company_label.to_owned(),
                        tags: [text(item, "department"), text(item, "team")]
                            .into_iter()
                            .flatten()
                            .collect(),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Arbeitnow: German job board feed. `links.next` controls pagination only.
pub(crate) fn parse_arbeitnow(page: &Value) -> (Vec<IncomingJob>, bool) {
    let has_next = page
        .get("links")
        .and_then(|links| links.get("next"))
        .is_some_and(|next| next.as_str().is_some_and(|value| !value.is_empty()));
    let jobs = page
        .get("data")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let slug = text(item, "slug")?;
                    let title = text(item, "title")?;
                    let location = text(item, "location").unwrap_or_default();
                    let mut parsed = parse_location(&location);
                    if parsed.country.is_none() && !location.is_empty() && !parsed.remote {
                        // Arbeitnow lists German employers; bare city names are German.
                        parsed.country = Some("DE".to_owned());
                    }
                    let remote = item.get("remote").and_then(Value::as_bool).unwrap_or(false);
                    let job_types = strings(item, "job_types");
                    Some(IncomingJob {
                        source: "arbeitnow",
                        source_job_id: slug,
                        seniority: infer_seniority(&title).or_else(|| {
                            job_types
                                .iter()
                                .any(|value| value.to_lowercase().contains("berufserfahren"))
                                .then_some(Seniority::Middle)
                        }),
                        employment_type: job_types
                            .iter()
                            .find_map(|value| parse_employment_type(value)),
                        salary: None,
                        description: html_to_text(&text(item, "description").unwrap_or_default()),
                        posted_at: integer(item, "created_at").and_then(unix_any_to_rfc3339),
                        expires_at: None,
                        apply_url: text(item, "url"),
                        source_url: text(item, "url")?,
                        attribution: "Arbeitnow".to_owned(),
                        remote_mode: Some(if remote {
                            RemoteMode::Remote
                        } else {
                            RemoteMode::Onsite
                        }),
                        country: parsed.country,
                        city: parsed.city,
                        location_text: location,
                        title,
                        company: text(item, "company_name")?,
                        tags: strings(item, "tags"),
                    })
                })
                .collect()
        })
        .unwrap_or_default();
    (jobs, has_next)
}

pub(crate) fn arbeitnow_page_url(page: u32) -> String {
    format!("{ARBEITNOW_API}?page={page}")
}

/// JobSearch currently returns Swedish wall-clock times without an offset.
/// An explicit offset always wins. The local fallback uses EU summer time
/// (Directive 2000/84/EC) and never the user's machine timezone.
fn jobtech_time(value: &str) -> Option<String> {
    use crate::timeutil::{parse_iso8601, unix_to_rfc3339, DAY_SECONDS};
    let local = parse_iso8601(value)?;
    if value.len() <= 10 || value.get(10..)?.contains(['+', '-', 'Z', 'z']) {
        return Some(unix_to_rfc3339(local));
    }
    let year = value.get(..4)?;
    let last_sunday = |month: &str| {
        let end = parse_iso8601(&format!("{year}-{month}-31"))?;
        // 1970-01-01 fell on Thursday; Sunday is zero.
        let weekday = (end / DAY_SECONDS + 4).rem_euclid(7);
        Some(end - weekday * DAY_SECONDS)
    };
    let march = last_sunday("03")?;
    let october = last_sunday("10")?;
    if (march + 7200..march + 10800).contains(&local) {
        // No such local time during the spring jump.
        return None;
    }
    // Choose the later (standard-time) occurrence for an ambiguous
    // October deadline rather than removing an open vacancy an hour early.
    let summer = (march + 10800..october + 7200).contains(&local);
    Some(unix_to_rfc3339(local - if summer { 7200 } else { 3600 }))
}

/// Platsbanken JobSearch (CC0). Map only public vacancy and location data;
/// never copy the API's separate contacts, phone, email or street fields.
pub(crate) fn parse_jobtech(item: &Value) -> Option<IncomingJob> {
    if item.get("removed").and_then(Value::as_bool) == Some(true) {
        return None;
    }
    let id = text(item, "id")?;
    if !id.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let title = text(item, "headline")?;
    let company =
        text(&item["employer"], "name").or_else(|| text(&item["employer"], "workplace"))?;
    let location = &item["workplace_address"];
    let city = text(location, "city").or_else(|| text(location, "municipality"));
    let country_name = text(location, "country");
    let country = text(location, "country_code")
        .filter(|code| code.len() == 2 && code.bytes().all(|c| c.is_ascii_alphabetic()))
        .map(|code| code.to_ascii_uppercase())
        .or_else(|| {
            country_name.as_deref().and_then(|name| match name {
                "Sverige" => Some("SE".to_owned()),
                _ => country_from_name(name).map(str::to_owned),
            })
        });
    let location_text = [
        city.clone().or_else(|| text(location, "region")),
        country_name,
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(", ");
    let posted_at = text(item, "publication_date").and_then(|value| jobtech_time(&value));
    let expires_at = ["last_publication_date", "application_deadline"]
        .into_iter()
        .filter_map(|key| text(item, key).and_then(|value| jobtech_time(&value)))
        .min();
    let hours = text(&item["working_hours_type"], "label")
        .unwrap_or_default()
        .to_lowercase();
    let employment_type = if hours.contains("heltid") {
        Some(crate::search::dto::EmploymentType::FullTime)
    } else if hours.contains("deltid") {
        Some(crate::search::dto::EmploymentType::PartTime)
    } else {
        text(&item["employment_type"], "label").and_then(|value| parse_employment_type(&value))
    };
    let source_url = format!("https://arbetsformedlingen.se/platsbanken/annonser/{id}");
    Some(IncomingJob {
        source: "jobtech",
        source_job_id: id,
        seniority: infer_seniority(&title),
        title,
        company,
        city,
        country,
        location_text,
        employment_type,
        remote_mode: text(&item["workplace_model"], "label")
            .and_then(|value| parse_remote_mode(&value)),
        description: text(&item["description"], "text").unwrap_or_default(),
        salary: None,
        posted_at,
        expires_at,
        apply_url: Some(source_url.clone()),
        source_url,
        attribution: "Arbetsförmedlingen · Platsbanken (CC0)".to_owned(),
        tags: text(&item["occupation"], "label").into_iter().collect(),
    })
}

/// Remotive retains the original linking path. The salary field is free text
/// and is intentionally not converted to a numeric salary or guessed currency.
pub(crate) fn parse_remotive(item: &Value) -> Option<IncomingJob> {
    let title = text(item, "title")?;
    let url = text(item, "url")?;
    let parsed = reqwest::Url::parse(&url).ok()?;
    if parsed.scheme() != "https"
        || !matches!(parsed.host_str(), Some("remotive.com" | "www.remotive.com"))
    {
        return None;
    }
    let location = text(item, "candidate_required_location").unwrap_or_default();
    let mut description = html_to_text(&text(item, "description").unwrap_or_default());
    if let Some(salary) = text(item, "salary") {
        description = format!("{salary}\n\n{description}");
    }
    let mut tags = strings(item, "tags");
    tags.extend(text(item, "category"));
    Some(IncomingJob {
        source: "remotive",
        source_job_id: text(item, "id")?,
        seniority: infer_seniority(&title),
        title,
        company: text(item, "company_name")?,
        employment_type: text(item, "job_type").and_then(|value| parse_employment_type(&value)),
        salary: None,
        description,
        posted_at: text(item, "publication_date").and_then(|value| normalize_iso(&value)),
        expires_at: None,
        apply_url: Some(url.clone()),
        source_url: url,
        attribution: "Remotive".to_owned(),
        remote_mode: Some(RemoteMode::Remote),
        country: parse_location(&location).country,
        city: None,
        location_text: location,
        tags,
    })
}

/// Remote OK: the first array element is the legal notice.
pub(crate) fn parse_remoteok(listing: &Value) -> Vec<IncomingJob> {
    listing
        .as_array()
        .map(|items| {
            items
                .iter()
                .filter(|item| item.get("id").is_some() && item.get("position").is_some())
                .filter_map(|item| {
                    let id = text(item, "id")?;
                    let title = text(item, "position")?;
                    let location = text(item, "location").unwrap_or_else(|| "Worldwide".to_owned());
                    let parsed = parse_location(&location);
                    let url = text(item, "url")?;
                    let link = reqwest::Url::parse(&url).ok()?;
                    if link.scheme() != "https"
                        || !matches!(link.host_str(), Some("remoteok.com" | "www.remoteok.com"))
                        || !link.path().starts_with("/remote-jobs/")
                    {
                        return None;
                    }
                    Some(IncomingJob {
                        source: "remoteok",
                        source_job_id: id,
                        seniority: infer_seniority(&title),
                        employment_type: None,
                        salary: salary(
                            number(item, "salary_min"),
                            number(item, "salary_max"),
                            Some("USD".to_owned()),
                            Some("year".to_owned()),
                        ),
                        description: html_to_text(&text(item, "description").unwrap_or_default()),
                        posted_at: text(item, "date").and_then(|value| normalize_iso(&value)),
                        expires_at: None,
                        apply_url: Some(url.clone()),
                        source_url: url,
                        attribution: "Remote OK".to_owned(),
                        remote_mode: Some(RemoteMode::Remote),
                        country: parsed.country,
                        city: None,
                        location_text: location,
                        title,
                        company: text(item, "company")?,
                        tags: strings(item, "tags"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

pub(crate) fn parse_jobicy(listing: &Value) -> Vec<IncomingJob> {
    listing
        .get("jobs")
        .and_then(Value::as_array)
        .map(|items| {
            items
                .iter()
                .filter_map(|item| {
                    let id = text(item, "id")?;
                    let title = text(item, "jobTitle")?;
                    let geo = text(item, "jobGeo").unwrap_or_else(|| "Anywhere".to_owned());
                    let country = geo
                        .split(',')
                        .find_map(|part| country_from_name(part.trim()));
                    let level = text(item, "jobLevel").unwrap_or_default();
                    Some(IncomingJob {
                        source: "jobicy",
                        source_job_id: id,
                        seniority: infer_seniority(&level).or_else(|| infer_seniority(&title)),
                        employment_type: strings(item, "jobType")
                            .iter()
                            .find_map(|value| parse_employment_type(value)),
                        salary: salary(
                            number(item, "salaryMin").or_else(|| number(item, "annualSalaryMin")),
                            number(item, "salaryMax").or_else(|| number(item, "annualSalaryMax")),
                            text(item, "salaryCurrency"),
                            text(item, "salaryPeriod").and_then(|value| salary_period(&value)),
                        ),
                        description: html_to_text(
                            &text(item, "jobDescription").unwrap_or_default(),
                        ),
                        posted_at: text(item, "pubDate").and_then(|value| normalize_iso(&value)),
                        expires_at: text(item, "expiryDate")
                            .and_then(|value| normalize_iso(&value)),
                        apply_url: text(item, "url"),
                        source_url: text(item, "url")?,
                        attribution: "Jobicy".to_owned(),
                        remote_mode: Some(RemoteMode::Remote),
                        country: country.map(str::to_owned),
                        city: None,
                        location_text: geo,
                        title,
                        company: text(item, "companyName")?,
                        tags: strings(item, "jobIndustry"),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Detects a supported public ATS board from a careers URL the user pasted.
pub(crate) fn detect_board(input: &str) -> Option<(SourceKind, String)> {
    let trimmed = input.trim();
    let url = reqwest::Url::parse(trimmed)
        .or_else(|_| reqwest::Url::parse(&format!("https://{trimmed}")))
        .ok()?;
    let host = url.host_str()?.to_lowercase();
    let segments = url
        .path_segments()
        .map(|segments| {
            segments
                .filter(|segment| !segment.is_empty())
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let valid = |token: &str| {
        !token.is_empty()
            && token.len() <= 80
            && token
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '.')
    };
    let (kind, token) = if matches!(
        host.as_str(),
        "job-boards.greenhouse.io" | "boards.greenhouse.io" | "boards-api.greenhouse.io"
    ) {
        if let Some(value) = url
            .query_pairs()
            .find(|(key, _)| key == "for")
            .map(|(_, value)| value.into_owned())
        {
            (SourceKind::Greenhouse, value)
        } else {
            let token = if segments.first() == Some(&"v1") && segments.get(1) == Some(&"boards") {
                segments.get(2)
            } else {
                segments.first()
            };
            (SourceKind::Greenhouse, (*token?).to_owned())
        }
    } else if matches!(host.as_str(), "jobs.lever.co" | "api.lever.co") {
        let token = if host.starts_with("api.") {
            segments.get(2)
        } else {
            segments.first()
        };
        (SourceKind::Lever, (*token?).to_owned())
    } else if matches!(host.as_str(), "jobs.ashbyhq.com" | "api.ashbyhq.com") {
        let token = if host.starts_with("api.") {
            segments.get(2)
        } else {
            segments.first()
        };
        (SourceKind::Ashby, (*token?).to_owned())
    } else {
        return None;
    };
    valid(&token).then(|| (kind, token.to_lowercase()))
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::{
        detect_board, parse_arbeitnow, parse_ashby, parse_greenhouse_job, parse_himalayas,
        parse_jobicy, parse_lever, parse_remoteok, SourceKind,
    };
    use crate::search::dto::{EmploymentType, RemoteMode, Seniority};

    #[test]
    fn jobtech_local_time_uses_standard_and_summer_offsets_but_keeps_explicit_zones() {
        let at = |text: &str| super::jobtech_time(text);
        assert_eq!(
            at("2026-12-12T16:10:17").as_deref(),
            Some("2026-12-12T15:10:17Z")
        );
        assert_eq!(
            at("2026-06-12T16:10:17").as_deref(),
            Some("2026-06-12T14:10:17Z")
        );
        assert_eq!(
            at("2026-06-12T16:10:17Z").as_deref(),
            Some("2026-06-12T16:10:17Z")
        );
        assert_eq!(
            at("2026-06-12T16:10:17-03:00").as_deref(),
            Some("2026-06-12T19:10:17Z")
        );
        assert_eq!(at("2026-03-29T02:30:00"), None);
        assert_eq!(
            at("2026-10-25T02:30:00").as_deref(),
            Some("2026-10-25T01:30:00Z")
        );
    }

    #[test]
    fn himalayas_page_maps_salary_location_and_expiry() {
        let page = json!({
            "nextCursor": "abc",
            "jobs": [{
                "title": "Senior Rust Engineer", "companyName": "Birdeye", "employmentType": "Full Time",
                "minSalary": 120000, "maxSalary": 150000, "salaryPeriod": "annual", "currency": "USD",
                "seniority": ["Senior"], "locationRestrictions": ["United States"],
                "categories": ["Backend-Developer"], "parentCategories": ["Engineering"],
                "description": "<p>Rust and PostgreSQL</p>", "pubDate": 1797010219, "expiryDate": 1802194219,
                "applicationLink": "https://himalayas.app/x?utm=1",
                "guid": "https://himalayas.app/companies/birdeye/jobs/senior-rust-engineer"
            }]
        });
        let (jobs, next) = parse_himalayas(&page);
        assert_eq!(next.as_deref(), Some("abc"));
        let job = &jobs[0];
        assert!(
            job.posted_at.is_none(),
            "pubDate is an update, not a publication"
        );
        assert_eq!(
            job.source_job_id,
            "https://himalayas.app/companies/birdeye/jobs/senior-rust-engineer"
        );
        assert_eq!(job.country.as_deref(), Some("US"));
        assert_eq!(job.seniority, Some(Seniority::Senior));
        assert_eq!(job.employment_type, Some(EmploymentType::FullTime));
        assert_eq!(job.expires_at.as_deref(), Some("2027-02-09T17:30:19Z"));
        assert_eq!(
            job.salary
                .as_ref()
                .and_then(|s| s.period.clone())
                .as_deref(),
            Some("year")
        );
        assert_eq!(job.description, "Rust and PostgreSQL");
    }

    #[test]
    fn greenhouse_update_is_not_a_publication() {
        let mut row = json!({"id": 2001, "title": "Backend Engineer",
            "absolute_url":"https://job-boards.greenhouse.io/example/jobs/2001",
            "updated_at": "2026-12-11T14:15:00Z"});
        let parse = |item: &serde_json::Value| {
            parse_greenhouse_job("example", "Example", item)
                .unwrap()
                .posted_at
        };
        assert_eq!(parse(&row), None);
        row["first_published"] = json!("2026-05-12T10:00:00Z");
        assert_eq!(parse(&row).as_deref(), Some("2026-05-12T10:00:00Z"));
    }

    #[test]
    fn greenhouse_content_parses_large_listing_ids() {
        let job = parse_greenhouse_job("Anthropic", "Anthropic", &json!({
            "id": 5456619008_i64, "title": "Accountant", "absolute_url": "https://job-boards.greenhouse.io/anthropic/jobs/5456619008",
            "location": {"name": "San Francisco, CA"}, "company_name": "Anthropic",
            "first_published": "2026-10-19T11:17:24-04:00", "content": "&lt;p&gt;Excel &amp;amp; SQL&lt;/p&gt;",
            "metadata": [{"name": "Location Type", "value": "On-Site"}]
        })).expect("job");
        assert_eq!(job.source_job_id, "anthropic:5456619008");
        assert_eq!(job.country.as_deref(), Some("US"));
        assert_eq!(job.remote_mode, Some(RemoteMode::Onsite));
        assert_eq!(job.posted_at.as_deref(), Some("2026-10-19T15:17:24Z"));
        assert_eq!(job.description, "Excel & SQL");
    }

    #[test]
    fn lever_and_ashby_listings_parse() {
        let lever = parse_lever(
            "Binance",
            "Binance",
            &json!([{
                "id": "7c5d", "text": "Compliance Manager", "country": "SG", "workplaceType": "hybrid",
                "categories": {"commitment": "Full-time", "location": "Singapore"}, "createdAt": 1785824225174_i64,
                "descriptionPlain": "Intro", "lists": [{"text": "Requirements", "content": "<li>SQL</li>"}],
                "hostedUrl": "https://jobs.lever.co/binance/7c5d", "applyUrl": "https://jobs.lever.co/binance/7c5d/apply",
                "salaryRange": {"min": 5000, "max": 7000, "currency": "SGD", "interval": "per-month-salary"}
            }]),
        );
        assert_eq!(lever[0].source_job_id, "binance:7c5d");
        assert_eq!(lever[0].remote_mode, Some(RemoteMode::Hybrid));
        assert_eq!(
            lever[0]
                .salary
                .as_ref()
                .and_then(|s| s.period.clone())
                .as_deref(),
            Some("month")
        );
        assert!(lever[0].description.contains("Requirements\n• SQL"));

        let ashby = parse_ashby(
            "openai",
            "OpenAI",
            &json!({"jobs": [{
            "id": "8fb1", "title": "Technical Program Manager", "employmentType": "FullTime", "location": "San Francisco",
            "isListed": true, "isRemote": false, "workplaceType": "Hybrid",
            "address": {"postalAddress": {"addressCountry": "United States", "addressLocality": "San Francisco"}},
            "jobUrl": "https://jobs.ashbyhq.com/openai/8fb1", "applyUrl": "https://jobs.ashbyhq.com/openai/8fb1/application",
            "descriptionPlain": "Drive programs", "publishedAt": "2026-11-05T02:20:02.702+00:00",
            "compensation": {"summaryComponents": [{"compensationType": "Salary", "interval": "1 YEAR", "currencyCode": "USD", "minValue": 207000, "maxValue": 285000}]}
        }, {"id": "hidden", "title": "Unlisted", "isListed": false, "jobUrl": "https://jobs.ashbyhq.com/openai/hidden"}]}),
        );
        assert_eq!(ashby.len(), 1);
        assert_eq!(ashby[0].country.as_deref(), Some("US"));
        assert_eq!(
            ashby[0].salary.as_ref().and_then(|s| s.max),
            Some(285_000.0)
        );
    }

    #[test]
    fn feeds_parse_and_report_pagination() {
        let (jobs, has_next) = parse_arbeitnow(&json!({
            "data": [{"slug": "dev-cologne-1", "company_name": "Moyn", "title": "Entwickler (m/w/d)", "description": "<p>PHP</p>",
                      "remote": false, "url": "https://www.arbeitnow.com/jobs/companies/moyn/dev-cologne-1", "tags": ["PHP"],
                      "job_types": ["Unbefristeter Arbeitsvertrag"], "location": "Cologne", "created_at": 1797004862}],
            "links": {"next": null}
        }));
        assert!(!has_next);
        assert_eq!(jobs[0].country.as_deref(), Some("DE"));
        assert_eq!(jobs[0].remote_mode, Some(RemoteMode::Onsite));

        let remote = parse_remoteok(
            &json!([{"legal": "terms"}, {"id": "1138853", "position": "Senior PMM", "company": "Coder",
            "date": "2026-12-10T16:00:17+00:00", "location": "US Only", "salary_min": 146000, "salary_max": 0,
            "url": "https://remoteOK.com/remote-jobs/1138853", "apply_url": "https://remoteOK.com/remote-jobs/1138853", "tags": ["marketing"]}]),
        );
        assert_eq!(remote.len(), 1);
        assert_eq!(remote[0].country.as_deref(), Some("US"));
        assert_eq!(remote[0].salary.as_ref().and_then(|s| s.max), None);

        let jobicy = parse_jobicy(
            &json!({"jobs": [{"id": 168526, "url": "https://jobicy.com/jobs/168526", "jobTitle": "Director of Self Serve",
            "companyName": "Paddle", "jobGeo": "Canada,  Ireland", "jobLevel": "Director", "jobType": ["Full-Time"],
            "jobDescription": "<p>Lead</p>", "pubDate": "2026-12-11T13:37:01+00:00", "expiryDate": "2027-01-10T23:59:59+00:00"}]}),
        );
        assert_eq!(jobicy[0].seniority, Some(Seniority::Director));
        assert_eq!(jobicy[0].country.as_deref(), Some("CA"));
        assert_eq!(
            jobicy[0].expires_at.as_deref(),
            Some("2027-01-10T23:59:59Z")
        );
    }

    #[test]
    fn careers_urls_resolve_to_boards() {
        assert_eq!(
            detect_board("https://job-boards.greenhouse.io/anthropic/jobs/1"),
            Some((SourceKind::Greenhouse, "anthropic".to_owned()))
        );
        assert_eq!(
            detect_board("boards.greenhouse.io/embed/job_app?for=stripe&token=1"),
            Some((SourceKind::Greenhouse, "stripe".to_owned()))
        );
        assert_eq!(
            detect_board("https://jobs.lever.co/palantir"),
            Some((SourceKind::Lever, "palantir".to_owned()))
        );
        assert_eq!(
            detect_board("https://jobs.ashbyhq.com/Linear/abc"),
            Some((SourceKind::Ashby, "linear".to_owned()))
        );
        assert_eq!(detect_board("https://example.com/careers"), None);
    }
}
