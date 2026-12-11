import { z } from "zod";

import { call, listenTo, nullSchema } from "@/lib/ipc";

export const appSettingsSchema = z.object({
  onboardingCompleted: z.boolean(),
  syncAuto: z.boolean(),
  syncIntervalHours: z.number().int(),
  notifyNewMatches: z.boolean(),
  notifyReminders: z.boolean(),
  checkUpdates: z.boolean(),
  autoBackup: z.boolean(),
});
export const SYNC_INTERVALS = [3, 6, 12, 24, 48] as const;

const countsSchema = z.object({ added: z.number(), updated: z.number(), closed: z.number() });
export const syncProgressSchema = z.object({
  current: z.string().nullable(),
  done: z.number(),
  total: z.number(),
  counts: countsSchema,
});
export const syncStatusSchema = z.object({
  running: z.boolean(),
  progress: syncProgressSchema.nullable(),
  lastRun: z
    .object({
      status: z.string(),
      trigger: z.string(),
      startedAt: z.string(),
      finishedAt: z.string().nullable(),
      added: z.number(),
      updated: z.number(),
      closed: z.number(),
      sourcesOk: z.number(),
      sourcesFailed: z.number(),
    })
    .nullable(),
  lastSuccessAt: z.string().nullable(),
  nextAutoAt: z.string().nullable(),
  visibleJobs: z.number(),
  auto: z.boolean(),
  error: z.string().nullable(),
});
export const sourceSchema = z.object({
  id: z.string(),
  kind: z.string(),
  board: z.string().nullable(),
  label: z.string(),
  enabled: z.boolean(),
  origin: z.enum(["builtin", "seed", "user"]),
  lastSuccessAt: z.string().nullable(),
  lastError: z.string().nullable(),
  lastAdded: z.number(),
  lastClosed: z.number(),
  openJobs: z.number(),
});
const backupManifestSchema = z.object({
  format: z.string(),
  formatVersion: z.number(),
  appVersion: z.string(),
  userSchemaVersion: z.number(),
  createdAt: z.string(),
  databaseSha256: z.string(),
  databaseBytes: z.number(),
  applications: z.number(),
  savedSearches: z.number(),
  hasProfile: z.boolean(),
});
const backupFileSchema = z.object({
  path: z.string(),
  fileName: z.string(),
  bytes: z.number(),
  manifest: backupManifestSchema,
});
export const updateInfoSchema = z.object({
  currentVersion: z.string(),
  latestVersion: z.string().nullable(),
  available: z.boolean(),
  releaseUrl: z.string(),
  notes: z.string().nullable(),
  publishedAt: z.string().nullable(),
});
const appInfoSchema = z.object({
  version: z.string(),
  dataDir: z.string().nullable(),
  userDbBytes: z.number(),
  libraryBytes: z.number(),
  backupsDir: z.string().nullable(),
});

export type AppSettings = z.infer<typeof appSettingsSchema>;
export type SyncStatus = z.infer<typeof syncStatusSchema>;
export type SyncProgress = z.infer<typeof syncProgressSchema>;
export type JobSource = z.infer<typeof sourceSchema>;
export type BackupFile = z.infer<typeof backupFileSchema>;
export type UpdateInfo = z.infer<typeof updateInfoSchema>;
export type AppInfo = z.infer<typeof appInfoSchema>;

export const defaultAppSettings: AppSettings = {
  onboardingCompleted: false,
  syncAuto: false,
  syncIntervalHours: 6,
  notifyNewMatches: true,
  notifyReminders: true,
  checkUpdates: false,
  autoBackup: true,
};

const offlineSyncStatus = (): SyncStatus => ({
  running: false,
  progress: null,
  lastRun: null,
  lastSuccessAt: null,
  nextAutoAt: null,
  visibleJobs: 0,
  auto: false,
  error: null,
});

export const systemApi = {
  settings: () => call("app_settings", appSettingsSchema, undefined, () => defaultAppSettings),
  saveSettings: (settings: AppSettings) => call("save_app_settings", appSettingsSchema, { request: settings }),
  appInfo: () => call("app_info", appInfoSchema),
  openDataFolder: () => call("open_data_folder", nullSchema),
  syncStatus: () => call("sync_status", syncStatusSchema, undefined, offlineSyncStatus),
  syncStart: () => call("sync_start", syncStatusSchema),
  syncCancel: () => call("sync_cancel", nullSchema),
  listSources: () => call("list_sources", z.array(sourceSchema), undefined, () => []),
  setSourcesEnabled: (ids: string[], enabled: boolean) =>
    call("set_sources_enabled", z.array(sourceSchema), { request: { ids, enabled } }),
  addSource: (url: string) => call("add_source", sourceSchema, { request: { url } }),
  removeSource: (id: string) => call("remove_source", nullSchema, { request: { id } }),
  createBackup: () => call("create_backup", backupFileSchema.nullable()),
  listBackups: () => call("list_backups", z.array(backupFileSchema), undefined, () => []),
  pickBackup: () => call("pick_backup", backupFileSchema.nullable()),
  restoreBackup: (path: string) => call("restore_backup", backupManifestSchema, { request: { path } }),
  revealBackup: (path: string) => call("reveal_backup", nullSchema, { request: { path } }),
  exportData: (format: "json" | "csv") => call("export_data", z.string().nullable(), { request: { format } }),
  checkForUpdates: () => call("check_for_updates", updateInfoSchema),
  lastUpdateInfo: () => call("last_update_info", updateInfoSchema.nullable(), undefined, () => null),
  openReleasePage: (url: string) => call("open_release_page", nullSchema, { request: { url } }),
  onSyncProgress: (handler: (progress: SyncProgress) => void) => listenTo("sync://progress", syncProgressSchema, handler),
  onSyncFinished: (handler: (status: SyncStatus) => void) => listenTo("sync://finished", syncStatusSchema, handler),
  onLibraryChanged: (handler: () => void) => listenTo("library://changed", z.unknown(), () => handler()),
  onAlertsChanged: (handler: (unread: number) => void) => listenTo("alerts://changed", z.number(), handler),
  onReminderDue: (handler: () => void) => listenTo("reminders://due", z.unknown(), () => handler()),
  onUpdateAvailable: (handler: (info: UpdateInfo) => void) => listenTo("app://update-available", updateInfoSchema, handler),
};

export const systemKeys = {
  settings: ["system", "settings"] as const,
  appInfo: ["system", "app-info"] as const,
  syncStatus: ["system", "sync-status"] as const,
  sources: ["system", "sources"] as const,
  backups: ["system", "backups"] as const,
  update: ["system", "update"] as const,
};
