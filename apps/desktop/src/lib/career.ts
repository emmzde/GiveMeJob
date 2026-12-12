import { z } from "zod";

import { jobDetailSchema, jobSummarySchema, senioritySchema } from "@/lib/catalog";
import type { JobId, RemoteMode, Seniority } from "@/lib/catalog";
import { call, nullSchema } from "@/lib/ipc";
import { matchBreakdownSchema } from "@/lib/match";
import { applicationSchema } from "@/lib/workspace";

const resumeFormatSchema = z.enum(["pdf", "docx", "txt"]);
const parsedResumeSchema = z.object({
  headline: z.string().nullable(),
  skills: z.array(z.object({ name: z.string(), category: z.string(), mentions: z.number() })),
  experience: z.array(
    z.object({
      title: z.string().nullable(),
      company: z.string().nullable(),
      start: z.string(),
      end: z.string().nullable(),
      current: z.boolean(),
      months: z.number(),
    }),
  ),
  education: z.array(
    z.object({
      level: z.string().nullable(),
      degree: z.string().nullable(),
      institution: z.string().nullable(),
      year: z.number().nullable(),
    }),
  ),
  languages: z.array(z.string()),
  totalExperienceYears: z.number().nullable(),
  seniority: senioritySchema.nullable(),
  roles: z.array(z.string()),
  sections: z.array(z.string()),
  warnings: z.array(z.string()),
  wordCount: z.number(),
});
export const storedResumeSchema = z.object({
  id: z.string(),
  fileName: z.string(),
  format: resumeFormatSchema,
  importedAt: z.string(),
  parsed: parsedResumeSchema,
  text: z.string(),
});
const resumeSummarySchema = z.object({
  id: z.string(),
  fileName: z.string(),
  format: resumeFormatSchema,
  importedAt: z.string(),
  isPrimary: z.boolean(),
  skillCount: z.number(),
  wordCount: z.number(),
});
export const checkStatusSchema = z.enum(["pass", "warn", "fail"]);
export const resumeAnalysisSchema = z.object({
  score: z.number(),
  checks: z.array(z.object({ code: z.string(), status: checkStatusSchema, value: z.string().nullable() })),
});

const countShareSchema = z.object({ key: z.string(), count: z.number(), share: z.number() });
const salaryStatsSchema = z.object({
  sampleSize: z.number(),
  p10: z.number(),
  p25: z.number(),
  median: z.number(),
  p75: z.number(),
  p90: z.number(),
  mean: z.number(),
  sources: z.array(countShareSchema),
  currencies: z.array(countShareSchema),
});
const skillDemandSchema = z.object({
  skill: z.string(),
  category: z.string().nullable(),
  count: z.number(),
  share: z.number(),
  recentShare: z.number().nullable(),
});
const groupSalarySchema = z.object({
  key: z.string(),
  count: z.number(),
  sampleSize: z.number().int().nonnegative().optional(),
  salary: salaryStatsSchema.nullable(),
});

// Kept optional in reports: older, locally stored Studio outlooks predate
// these observations and must remain readable without fabricating freshness.
const evidenceSchema = z.object({
  snapshotJobs: z.number().int().nonnegative(),
  snapshotAt: z.string().nullable(),
  staleJobs: z.number().int().nonnegative(),
  datedJobs: z.number().int().nonnegative(),
  earliestPostedAt: z.string().nullable(),
  latestPostedAt: z.string().nullable(),
});
export const marketOverviewSchema = z.object({
  evidence: evidenceSchema.optional(),
  recentJobs: z.number().int().nonnegative().optional(),
  total: z.number(),
  withSalary: z.number(),
  skills: z.array(skillDemandSchema),
  softSkills: z.array(skillDemandSchema),
  salary: salaryStatsSchema.nullable(),
  bySeniority: z.array(groupSalarySchema),
  byCountry: z.array(groupSalarySchema),
  workModes: z.array(countShareSchema),
  employmentTypes: z.array(countShareSchema),
  topCompanies: z.array(countShareSchema),
  topTitles: z.array(countShareSchema),
  sources: z.array(countShareSchema),
  weekly: z.array(z.object({ weekStart: z.string(), count: z.number() })),
  generatedAt: z.string(),
});
const gapSkillSchema = z.object({
  skill: z.string(),
  category: z.string().nullable(),
  jobCount: z.number(),
  share: z.number(),
  salaryPremium: z.number().nullable(),
  salarySample: z.number(),
  comparisonSample: z.number().int().nonnegative().optional(),
  pairsWith: z.array(z.string()),
});
export const skillGapSchema = z.object({
  targetRoles: z.array(z.string()),
  targetJobs: z.number(),
  evidence: evidenceSchema.optional(),
  coverageSample: z.number().int().nonnegative().optional(),
  salarySample: z.number().int().nonnegative().optional(),
  strengths: z.array(gapSkillSchema),
  gaps: z.array(gapSkillSchema),
  plan: z.array(z.object({ phase: z.number(), skill: gapSkillSchema, reason: z.string() })),
  coverageNow: z.number(),
  coverageAfterPlan: z.number(),
  generatedAt: z.string(),
});
export const careerReportSchema = z.object({
  roleFits: z.array(
    z.object({
      title: z.string(),
      jobCount: z.number(),
      fitShare: z.number(),
      salary: salaryStatsSchema.nullable(),
      sampleSize: z.number().int().nonnegative().optional(),
    }),
  ),
  salaryForTarget: salaryStatsSchema.nullable(),
  expectedSalaryPercentile: z.number().nullable(),
  gap: skillGapSchema,
});
const recommendationSchema = z.object({
  snapshotAt: z.string().nullable().optional(),
  sampleSize: z.number().int().nonnegative().optional(),
  job: jobSummarySchema,
  score: z.number().int().min(0).max(100).nullable(),
  matched: z.array(z.string()),
  missing: z.array(z.string()),
  blockers: z.number(),
});
const comparedJobSchema = z.object({
  job: jobDetailSchema,
  breakdown: matchBreakdownSchema.nullable(),
  application: applicationSchema.nullable(),
});

export type StoredResume = z.infer<typeof storedResumeSchema>;
export type ParsedResume = z.infer<typeof parsedResumeSchema>;
export type ResumeSummary = z.infer<typeof resumeSummarySchema>;
export type ResumeAnalysis = z.infer<typeof resumeAnalysisSchema>;
export type MarketOverview = z.infer<typeof marketOverviewSchema>;
export type SalaryStats = z.infer<typeof salaryStatsSchema>;
export type SkillDemand = z.infer<typeof skillDemandSchema>;
export type CountShare = z.infer<typeof countShareSchema>;
export type SkillGapReport = z.infer<typeof skillGapSchema>;
export type GapSkill = z.infer<typeof gapSkillSchema>;
export type CareerReport = z.infer<typeof careerReportSchema>;
export type Recommendation = z.infer<typeof recommendationSchema>;
export type ComparedJob = z.infer<typeof comparedJobSchema>;

export interface MarketFilter {
  role: string;
  skills: string[];
  locations: string[];
  remoteModes: RemoteMode[];
  seniorities: Seniority[];
  postedWithinDays?: number;
}

export const careerApi = {
  pickResume: () => call("pick_resume", storedResumeSchema.nullable()),
  importResumeFile: (path: string) => call("import_resume_file", storedResumeSchema, { request: { path } }),
  getResume: () => call("get_resume", storedResumeSchema.nullable(), undefined, () => null),
  listResumes: () => call("list_resumes", z.array(resumeSummarySchema), undefined, () => []),
  setPrimaryResume: (id: string) => call("set_primary_resume", nullSchema, { request: { id } }),
  deleteResume: (id: string) => call("delete_resume", nullSchema, { request: { id } }),
  resumeAnalysis: () => call("resume_analysis", resumeAnalysisSchema.nullable(), undefined, () => null),
  marketOverview: (filter: MarketFilter) => call("market_overview", marketOverviewSchema, { request: filter }),
  skillGap: () => call("skill_gap", skillGapSchema.nullable(), undefined, () => null),
  careerReport: () => call("career_report", careerReportSchema.nullable(), undefined, () => null),
  recommendations: (limit = 30) =>
    call("recommendations", z.array(recommendationSchema), { request: { limit } }, () => []),
  compareJobs: (jobIds: JobId[]) => call("compare_jobs", z.array(comparedJobSchema), { request: { jobIds } }),
};

export const careerKeys = {
  resume: ["career", "resume"] as const,
  resumes: ["career", "resumes"] as const,
  analysis: ["career", "analysis"] as const,
  market: (filter: MarketFilter) => ["career", "market", filter] as const,
  gap: (profileVersion: number | null) => ["career", "gap", profileVersion] as const,
  report: (profileVersion: number | null) => ["career", "report", profileVersion] as const,
  recommendations: (profileVersion: number | null) => ["career", "recommendations", profileVersion] as const,
  compare: (jobIds: readonly string[]) => ["career", "compare", jobIds] as const,
};
