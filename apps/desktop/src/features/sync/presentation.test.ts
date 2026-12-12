import { describe, expect, it } from "vitest";

import { syncSummary } from "@/features/sync/hooks";
import { jobText, sourceAvailableAfter } from "@/features/sync/presentation";
import { t } from "@/lib/i18n";
import type { SyncStatus } from "@/lib/system";

const attempt = "2026-12-12T13:20:00Z";
const now = Date.parse(attempt) + 59 * 60_000;

describe("source health", () => {
  it("spaces attempts (including errors) without throttling unrelated boards", () => {
    const source = { kind: "jobicy", lastAttemptAt: attempt, lastSuccessAt: "2026-12-10T09:04:00Z" };
    expect(sourceAvailableAfter(source, now)).toBe("2026-12-12T14:20:00.000Z");
    expect(sourceAvailableAfter(source, now + 60_000)).toBeNull();
    expect(sourceAvailableAfter({ ...source, kind: "greenhouse" }, now)).toBeNull();
    expect(sourceAvailableAfter({ ...source, lastAttemptAt: null, lastSuccessAt: null }, now)).toBeNull();
  });

  it("never recycles a previous success for an unavailable or deferred request", () => {
    const status: SyncStatus = {
      running: false, auto: false, error: null, lastSuccessAt: attempt, visibleJobs: 12,
      nextAutoAt: null, progress: null, lastRun: {
        status: "completed", startedAt: attempt, finishedAt: attempt, trigger: "manual",
        added: 12, updated: 0, closed: 0, sourcesFailed: 0, sourcesOk: 1,
      },
    };
    expect(syncSummary(status).tone).toBe("good");
    expect(syncSummary({ ...status, error: "jobicy_cooldown" }).title).toBe(jobText("cooldown"));
    expect(syncSummary({ ...status, error: "sync_no_sources" }).title).toBe(jobText("noSources"));
    expect(syncSummary({ ...status, error: "alerts_failed" }).tone).toBe("bad");
    expect(syncSummary({ ...status, lastRun: null }).title).toBe(t("syncNever"));
  });
});
