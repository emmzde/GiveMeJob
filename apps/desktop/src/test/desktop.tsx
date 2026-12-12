import { QueryClientProvider } from "@tanstack/react-query";
import { render } from "@testing-library/react";
import { vi } from "vitest";
import { createAppQueryClient } from "@/app/queryClient";
import { App } from "@/app/App";
import { resetAppUiStore } from "@/app/store/appUiStore";
import { useToastStore } from "@/app/store/toastStore";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { defaultAppSettings } from "@/lib/system";
import fixtures from "../../../../tests/contracts/m2_ipc_contracts.json";

const valid = fixtures.valid;
const time = "2026-12-11T12:00:00Z";
const job = valid.jobDetail;
export const application = {
  id: "a".repeat(32),
  jobId: job.id,
  title: job.title,
  company: job.company,
  location: "Remote",
  stage: "saved",
  position: 0,
  archived: false,
  createdAt: time,
  updatedAt: time,
  appliedAt: null,
  closedReason: null,
  noteCount: 0,
  nextReminderAt: null,
  nextInterviewAt: null,
  source: job.source,
  sourceUrl: job.sourceUrl,
  salaryText: null,
};
export const backup = {
  path: "C:/test/sample.gmjbackup",
  fileName: "sample.gmjbackup",
  bytes: 4500,
  manifest: {
    format: "gmjbackup",
    formatVersion: 1,
    appVersion: "2.0.0",
    userSchemaVersion: 2,
    createdAt: time,
    databaseSha256: "hash",
    databaseBytes: 444,
    applications: 4,
    savedSearches: 0,
    hasProfile: false,
  },
};
export const resume = {
  id: "cv",
  fileName: "Engineer.pdf",
  format: "pdf",
  importedAt: time,
  text: "Backend Engineer with Python",
  parsed: {
    headline: "Backend Engineer",
    skills: [{ name: "Python", category: "language", mentions: 1 }],
    experience: [],
    education: [],
    languages: ["English"],
    totalExperienceYears: 4,
    seniority: "senior",
    roles: ["Engineer"],
    sections: ["skills"],
    warnings: [],
    wordCount: 408,
  },
};

export function desktop(start = true, overrides: Record<string, unknown> = {}) {
  resetAppUiStore({ welcomeCompleted: start });
  useToastStore.setState({ toasts: [] });
  const responses: Record<string, unknown> = {
    app_settings: { ...defaultAppSettings, onboardingCompleted: start },
    catalog_status: valid.catalogStatus,
    sync_status: {
      running: false,
      progress: null,
      lastRun: null,
      lastSuccessAt: null,
      nextAutoAt: null,
      visibleJobs: 2,
      auto: false,
      error: null,
    },
    get_filter_options: valid.filterOptions,
    autocomplete_skills: valid.skillSuggestions,
    autocomplete_locations: valid.locationSuggestions,
    search_jobs: {
      ...valid.searchPage,
      items: [...valid.searchPage.items, { ...valid.searchPage.items[0], id: "43", title: "Data engineer" }],
      total: 2,
    },
    get_profile: null,
    get_resume: null,
    list_resumes: [],
    resume_analysis: null,
    pick_resume: resume,
    get_job: job,
    application_for_job: null,
    list_applications: [],
    list_saved_searches: [],
    unread_alert_count: 0,
    last_update_info: null,
    list_interviews: [],
    list_reminders: [],
    list_backups: [],
    create_backup: backup,
    pick_backup: backup,
    restore_backup: backup.manifest,
    app_info: { version: "2.0.0", dataDir: null, userDbBytes: 10, libraryBytes: 42, backupsDir: null },
    list_sources: [],
    emmy_configuration: {
      available: false,
      customApi: null,
      providers: ["groq", "gemini", "openrouter", "cerebras", "anthropic"].map((provider) => ({
        provider,
        configured: false,
        byokConfigured: false,
        demoAvailable: false,
      })),
    },
    ...overrides,
  };
  const invoke = vi.fn(async (command: string, args?: Record<string, unknown>) => {
    const r = (args?.request ?? {}) as Record<string, unknown>;
    switch (command) {
      case "save_app_settings":
        return (responses.app_settings = r);
      case "track_job":
        responses.list_applications = [application];
        return (responses.application_for_job = application);
      case "update_application": {
        const next = { ...application, ...r };
        responses.list_applications = [next];
        return (responses.application_for_job = next);
      }
      case "application_detail":
        return {
          application: responses.application_for_job,
          events: [],
          notes: [],
          reminders: responses.list_reminders,
          interviews: responses.list_interviews,
        };
      case "add_reminder": {
        const reminder = { ...r, id: "rem", doneAt: null, applicationLabel: "Acme" };
        responses.list_reminders = [reminder];
        return reminder;
      }
      case "save_saved_search": {
        const saved = { ...r, id: "saved", createdAt: time, lastCheckedAt: time, unread: 0 };
        responses.list_saved_searches = [saved];
        return saved;
      }
      case "compare_jobs":
        return [job, { ...job, id: "43", title: "Data engineer" }].map((job) => ({
          job,
          breakdown: null,
          application: null,
        }));
      case "pick_resume":
        return (responses.get_resume = responses.pick_resume);
      case "get_job":
        return args?.id === "43" ? { ...job, id: "43", title: "Data engineer" } : job;
      case "save_profile":
        return (responses.get_profile = { ...r, version: 1, createdAt: time, updatedAt: time });
      case "get_match_breakdown":
        return null;
      case "get_match_breakdowns":
        return [];
    }
    if (!(command in responses)) throw Error("Unhandled IPC " + command);
    return responses[command];
  });
  setTauriAdapterOverride({ isAvailable: () => true, invoke, listen: async () => () => undefined });
  const cache = createAppQueryClient();
  const view = render(
    <QueryClientProvider client={cache}>
      <App />
    </QueryClientProvider>,
  );
  return { invoke, cache, responses, view };
}
