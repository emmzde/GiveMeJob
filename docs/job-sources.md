# Job sources and freshness

Availability, terms and provider limits change over time. The caps below are client-side limits, not a promised inventory.

## First run

A clean installation contains **zero jobs**, not a copy of an old catalog. Jobicy is preselected. Pick the sources you want in **Settings → Sources & sync**. A checkbox changes your selection without contacting the provider. Start a manual sync, or explicitly enable scheduled checks while the app is running. Adding an employer board is different: that action tests the address against its public API.

The six feeds below need no account, commercial token, résumé or personal search phrase. The client requests the feeds directly from the device. It does not post applications. Opening the original job takes you to the source; check the employer's current listing before applying.

| Source | What a pass requests | Minimum interval | Attribution and terms |
| --- | --- | --- | --- |
| **Jobicy** · remote | Public seven-day feed, delayed by three hours. Sequential pages of up to 100 jobs; at most 100 pages. Older stored public IDs can be rechecked in batches of 100. | 1 h | [Public API and usage policy](https://jobicy.com/jobs-rss-feed). Keep the Jobicy link and credit. No commercial direct-link purchases. An unknown ID is stale, not proof of closure. |
| **Himalayas** · remote | A sample of the newest jobs and a continuation through older pages. At most 60 pages of 20. `pubDate` is an update time, so publication is shown as unknown and excluded from publication-date filters. | 2 h | [Terms §113](https://himalayas.app/terms) · [API](https://himalayas.app/docs/remote-jobs-api). Show a visible source link. Use the original `applicationLink` unmodified. Do not forward jobs to other services. Expired listing content is removed, not the user's private notes or application history. |
| **Remote OK** · remote | One public [JSON feed](https://remoteok.com/faq) request, capped at 32 MiB. A rolling feed is not a complete board. | 1 h | [Usage terms](https://remoteok.com/legal). Credit Remote OK and link to the original job wherever its listing is displayed. |
| **Platsbanken** · Sweden | [JobSearch](https://data.jobtechdev.se/dataservice/jobsearch/) refreshes up to 500 recent entries and walks older pages. Up to 20 × 100 per pass in total. This is a sample, not the entire Swedish market. | 15 min | CC0. Link to the original Arbetsförmedlingen listing. [API parameters](https://jobsearch.api.jobtechdev.se/swagger.json). No separate telephone, street or contact fields imported. Where a timestamp lacks a zone, the client assumes Swedish local time (CET/CEST); explicit offsets take precedence. |
| **Remotive** · remote | One unfiltered public response, delayed by 24 h. The client checks that the nonempty array, advertised count and parsed jobs agree before treating missing jobs as closed. | 6 h | [Public API](https://github.com/remotive-com/remote-jobs-api). Keep the Remotive attribution and original job link. No forwarding to third-party boards or signup gate. |
| **Работа России** · Russia | Three windows of up to 100 jobs **modified** during the last 72 hours or since the previous pass with overlap. Modification is not publication. Not all changes fit into this sample. | 6 h | [Работа России](https://trudvsem.ru/) · [Open data](https://trudvsem.ru/opendata/datasets) · [API](https://trudvsem.ru/opendata/api) · [Conditions of reuse](https://data.gov.ru/information-usage). Keep the public source link and do not distort the data. Separate contact and registration fields are not imported. |

### Employer boards and older installations

[Greenhouse](https://docs.greenhouse.io/job-board.html), [Lever](https://github.com/lever/postings-api) and [Ashby](https://developers.ashbyhq.com/docs/public-job-posting-api) are adapters for **individual authorized boards**, not access to every employer. Only add addresses you have permission to use. Ashby unlisted jobs are excluded. Greenhouse uses `first_published`; an edit in `updated_at` is not counted as a new job. Board refreshes have a 15-minute minimum interval. API errors and malformed lists cannot close the entire board.

Clean profiles contain no preloaded employer boards or Arbeitnow feed. An upgrade can retain previous boards and previously downloaded local data. Legacy auto-added sources other than Jobicy start disabled on migration; user-added boards are preserved. A retained [Arbeitnow](https://www.arbeitnow.com/terms) configuration is not general permission to republish its material. A July archive is historical data, not a successful live sync.

## Reading the results

- **Received** counts items in the last successful provider response or batch. **Active** counts locally visible primary listings, after deduplication and freshness checks. Repeated pages, records already present, duplicates and expired posts mean these counts can differ.
- The posted or updated date comes from the source. It is not replaced with the import time. Last attempt, last successful sync, last observed opening and the next eligible check are separate facts.
- Missing from one limited feed is not the same as closed. Without another observation, a listing becomes stale after 14 days (24 hours for Himalayas). A known expiry date or an explicit provider closure can make it unavailable sooner. A previous early closure can be missed between checks.
- A schedule is not an always-running service. Attempts, including failures, are spaced by the source minimum. HTTP 429 stops the affected feed; a later server `Retry-After` deadline (seconds or an HTTP date) takes precedence. JobSearch's [official guide](https://gitlab.com/arbetsformedlingen/job-ads/jobsearch-apis/-/blob/main/docs/GettingStartedJobSearchEN.md) describes HTTP 429 but does not mandate hourly polling. The client chooses a conservative 15-minute minimum and at most one request per second. A selected sync cannot enable another source. Jobicy's hourly guard also applies to manual refreshes.
- Repeated posts with the same provider ID update in place. Different postings with the same title at the same employer are not merged merely because they share a country. Alerts use the active primary results of saved searches; replaying an unchanged batch does not issue duplicate notifications.

## Measured on 12 December 2026

A 2.0.0 debug build synced all six feeds into an empty profile. The counts are what one pass returned on that day, not what you will get.

| Source | Active jobs after the first pass |
| --- | ---: |
| Platsbanken | 1,993 |
| Jobicy | 1,642 |
| Himalayas | 1,200 |
| Remote OK | 100 |
| Работа России | 99 |
| Remotive | 12 |
| **Total** | **5,046** |

The first pass took about 70 seconds on a home connection. Работа России publishes changes with a delay of several hours, so its two newest time windows are usually empty.
