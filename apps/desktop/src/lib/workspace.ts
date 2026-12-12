import { z } from "zod";

import { jobIdSchema, jobSummarySchema, searchCursorSchema, searchQuerySchema } from "@/lib/catalog";
import type { JobId, SearchQuery } from "@/lib/catalog";
import { call, nullSchema } from "@/lib/ipc";

export const stageSchema = z.enum(["saved", "applied", "interview", "offer", "rejected"]);
export const STAGES = stageSchema.options;
export const interviewKindSchema = z.enum(["screening", "technical", "onsite", "final", "other"]);
export const interviewOutcomeSchema = z.enum(["pending", "passed", "failed"]);

export const applicationSchema = z.object({
  id: z.string(),
  jobId: z.string().nullable(),
  title: z.string(),
  company: z.string(),
  location: z.string(),
  source: z.string().nullable(),
  sourceUrl: z.string().nullable(),
  salaryText: z.string().nullable(),
  stage: stageSchema,
  position: z.number(),
  archived: z.boolean(),
  createdAt: z.string(),
  updatedAt: z.string(),
  appliedAt: z.string().nullable(),
  closedReason: z.string().nullable(),
  noteCount: z.number().int(),
  nextReminderAt: z.string().nullable(),
  nextInterviewAt: z.string().nullable(),
});

const noteSchema = z.object({ id: z.string(), body: z.string(), createdAt: z.string(), updatedAt: z.string() });
const eventSchema = z.object({
  id: z.string(),
  kind: z.string(),
  fromStage: stageSchema.nullable(),
  toStage: stageSchema.nullable(),
  body: z.string().nullable(),
  at: z.string(),
});
export const reminderSchema = z.object({
  id: z.string(),
  applicationId: z.string().nullable(),
  applicationLabel: z.string().nullable(),
  title: z.string(),
  dueAt: z.string(),
  doneAt: z.string().nullable(),
});
export const interviewSchema = z.object({
  id: z.string(),
  applicationId: z.string(),
  applicationLabel: z.string(),
  kind: interviewKindSchema,
  startsAt: z.string(),
  durationMinutes: z.number().int(),
  location: z.string().nullable(),
  notes: z.string().nullable(),
  outcome: interviewOutcomeSchema,
});
const applicationDetailSchema = z.object({
  application: applicationSchema,
  notes: z.array(noteSchema),
  events: z.array(eventSchema),
  reminders: z.array(reminderSchema),
  interviews: z.array(interviewSchema),
});
const statsSchema = z.object({
  byStage: z.record(z.string(), z.number()),
  total: z.number(),
  applied: z.number(),
  responded: z.number(),
  reachedInterview: z.number(),
  offers: z.number(),
  rejected: z.number(),
  responseRate: z.number().nullable(),
  interviewRate: z.number().nullable(),
  offerRate: z.number().nullable(),
  medianDaysToResponse: z.number().nullable(),
  responseTimeSample: z.number().int().nonnegative().optional(),
  interviewsUpcoming: z.number(),
  weekly: z.array(z.object({ weekStart: z.string(), applied: z.number() })),
  bySource: z.array(z.object({ source: z.string(), applied: z.number(), responded: z.number() })),
});

/** Queries stored by the backend use `null` for absent optional fields. */
export const storedQuerySchema = searchQuerySchema
  .extend({
    salaryMinUsdYear: z.number().finite().min(0).nullable().optional(),
    cursor: searchCursorSchema.nullable().optional(),
  })
  .transform((query): SearchQuery => {
    const { salaryMinUsdYear, cursor, ...rest } = query;
    void cursor;
    return { ...rest, ...(salaryMinUsdYear === null || salaryMinUsdYear === undefined ? {} : { salaryMinUsdYear }) };
  });

const savedSearchSchema = z.object({
  id: z.string(),
  name: z.string(),
  query: storedQuerySchema,
  notify: z.boolean(),
  createdAt: z.string(),
  lastCheckedAt: z.string(),
  unread: z.number().int(),
});

export type Stage = z.infer<typeof stageSchema>;
export type Application = z.infer<typeof applicationSchema>;
export type ApplicationDetail = z.infer<typeof applicationDetailSchema>;
export type ApplicationEvent = z.infer<typeof eventSchema>;
export type Note = z.infer<typeof noteSchema>;
export type Reminder = z.infer<typeof reminderSchema>;
export type Interview = z.infer<typeof interviewSchema>;
export type InterviewKind = z.infer<typeof interviewKindSchema>;
export type InterviewOutcome = z.infer<typeof interviewOutcomeSchema>;
export type ApplicationStats = z.infer<typeof statsSchema>;
export type SavedSearch = z.infer<typeof savedSearchSchema>;

export interface ApplicationPatch {
  stage?: Stage;
  position?: number;
  archived?: boolean;
  title?: string;
  company?: string;
  location?: string;
  salaryText?: string;
  closedReason?: string;
}

export interface InterviewInput {
  id?: string;
  applicationId: string;
  kind: InterviewKind;
  startsAt: string;
  durationMinutes: number;
  location?: string;
  notes?: string;
  outcome?: InterviewOutcome;
}

export const workspaceApi = {
  listApplications: (includeArchived = false) =>
    call("list_applications", z.array(applicationSchema), { request: { includeArchived } }, () => []),
  trackJob: (jobId: JobId, stage?: Stage) =>
    call("track_job", applicationSchema, { request: { jobId: jobIdSchema.parse(jobId), ...(stage ? { stage } : {}) } }),
  createApplication: (input: { title: string; company: string; location?: string; sourceUrl?: string; stage?: Stage }) =>
    call("create_application", applicationSchema, { request: { jobId: null, ...input } }),
  updateApplication: (id: string, patch: ApplicationPatch) =>
    call("update_application", applicationSchema, { request: { id, ...patch } }),
  deleteApplication: (id: string) => call("delete_application", nullSchema, { request: { id } }),
  applicationDetail: (id: string) => call("application_detail", applicationDetailSchema, { request: { id } }),
  applicationForJob: (jobId: JobId) =>
    call("application_for_job", applicationSchema.nullable(), { request: { jobId } }, () => null),
  stats: () => call("application_stats", statsSchema),
  addNote: (applicationId: string, body: string) => call("add_note", noteSchema, { request: { applicationId, body } }),
  updateNote: (id: string, body: string) => call("update_note", nullSchema, { request: { id, body } }),
  deleteNote: (id: string) => call("delete_note", nullSchema, { request: { id } }),
  listReminders: (includeDone = false) =>
    call("list_reminders", z.array(reminderSchema), { request: { includeDone } }, () => []),
  addReminder: (input: { applicationId?: string; title: string; dueAt: string }) =>
    call("add_reminder", reminderSchema, { request: input }),
  setReminderDone: (id: string, done: boolean) => call("set_reminder_done", nullSchema, { request: { id, done } }),
  deleteReminder: (id: string) => call("delete_reminder", nullSchema, { request: { id } }),
  listInterviews: (range: { from?: string; to?: string } = {}) =>
    call("list_interviews", z.array(interviewSchema), { request: range }, () => []),
  saveInterview: (input: InterviewInput) => call("save_interview", interviewSchema, { request: input }),
  deleteInterview: (id: string) => call("delete_interview", nullSchema, { request: { id } }),
  exportInterviews: () => call("export_interviews_ics", z.string().nullable()),
  listSavedSearches: () => call("list_saved_searches", z.array(savedSearchSchema), undefined, () => []),
  saveSavedSearch: (input: { id?: string; name: string; query: SearchQuery; notify: boolean }) =>
    call("save_saved_search", savedSearchSchema, {
      request: { ...input, query: { ...searchQuerySchema.parse(input.query), cursor: undefined } },
    }),
  deleteSavedSearch: (id: string) => call("delete_saved_search", nullSchema, { request: { id } }),
  savedSearchAlerts: (savedSearchId: string, unreadOnly = false) =>
    call("saved_search_alerts", z.array(jobSummarySchema), { request: { savedSearchId, unreadOnly } }, () => []),
  markAlertsRead: (savedSearchId?: string) =>
    call("mark_alerts_read", z.number().int(), { request: savedSearchId ? { savedSearchId } : {} }),
  unreadAlertCount: () => call("unread_alert_count", z.number().int(), undefined, () => 0),
  checkSavedSearches: () => call("check_saved_searches", z.number().int()),
};

export const workspaceKeys = {
  applications: ["workspace", "applications"] as const,
  application: (id: string) => ["workspace", "application", id] as const,
  applicationForJob: (jobId: JobId | null) => ["workspace", "application-for-job", jobId] as const,
  stats: ["workspace", "stats"] as const,
  reminders: ["workspace", "reminders"] as const,
  interviews: ["workspace", "interviews"] as const,
  savedSearches: ["workspace", "saved-searches"] as const,
  alertLists: ["workspace", "alerts"] as const,
  alerts: (id: string) => [...workspaceKeys.alertLists, id] as const,
  unread: ["workspace", "unread"] as const,
};
