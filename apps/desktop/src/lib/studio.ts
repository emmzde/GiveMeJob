import { z } from "zod";

import type { JobId } from "@/lib/catalog";
import { call, callEmmy, nullSchema } from "@/lib/ipc";
import { resumeAnalysisSchema, careerReportSchema } from "@/lib/career";

export const documentKindSchema = z.enum([
  "resume_review",
  "tailored_resume",
  "cover_letter",
  "interview_session",
  "career_outlook",
  "learning_plan",
]);
export const letterToneSchema = z.enum(["professional", "warm", "concise"]);
export type StudioLanguage = "ru" | "en";

const provenanceSchema = z.object({ provider: z.string(), model: z.string() });
const documentSummarySchema = z.object({
  id: z.string(),
  kind: documentKindSchema,
  jobId: z.string().nullable(),
  title: z.string(),
  createdAt: z.string(),
  updatedAt: z.string(),
});
const documentSchema = documentSummarySchema.extend({ content: z.unknown() });

export const resumeReviewSchema = z.object({
  analysis: resumeAnalysisSchema,
  summary: z.string(),
  strengths: z.array(z.string()),
  issues: z.array(z.object({ severity: z.string(), section: z.string(), problem: z.string(), suggestion: z.string() })),
  quickWins: z.array(z.string()),
  provenance: provenanceSchema,
});
export const tailoredResumeSchema = z.object({
  summary: z.string(),
  summaryUnsupported: z.array(z.string()),
  bullets: z.array(
    z.object({ original: z.string(), rewritten: z.string(), reason: z.string(), unsupported: z.array(z.string()) }),
  ),
  skillsToEmphasize: z.array(z.string()),
  gapsToAddress: z.array(z.string()),
  droppedItems: z.number(),
  provenance: provenanceSchema,
});
export const coverLetterSchema = z.object({
  subject: z.string(),
  body: z.string(),
  unsupported: z.array(z.string()),
  wordCount: z.number(),
  provenance: provenanceSchema,
});
export const interviewQuestionSchema = z.object({
  id: z.string(),
  kind: z.string(),
  question: z.string(),
  whatGoodLooksLike: z.string(),
});
export const answerFeedbackSchema = z.object({
  score: z.number(),
  verdict: z.string(),
  strengths: z.array(z.string()),
  improvements: z.array(z.string()),
  strongerAnswerOutline: z.array(z.string()),
  followUp: z.string().nullable(),
  provenance: provenanceSchema,
});
export const careerOutlookSchema = z.object({
  headline: z.string(),
  outlook: z.array(z.string()),
  opportunities: z.array(z.string()),
  risks: z.array(z.string()),
  nextSteps: z.array(z.object({ title: z.string(), detail: z.string(), horizon: z.string() })),
  unverifiedNumbers: z.array(z.string()),
  provenance: provenanceSchema,
});

/** History retains the offline report used to ground the narrative. */
export const storedOutlookSchema = z.object({ outlook: careerOutlookSchema, report: careerReportSchema });

function studioResult<T extends z.ZodType>(schema: T) {
  return z.object({ document: documentSummarySchema, result: schema });
}

const interviewSessionSchema = z.object({
  document: documentSummarySchema,
  questions: z.array(interviewQuestionSchema),
  provenance: provenanceSchema,
});
/** Content stored for an interview practice session. */
export const interviewSessionContentSchema = z.object({
  jobId: z.string(),
  source: z.string().optional(),
  sourceUrl: z.string().optional(),
  language: z.enum(["ru", "en"]),
  questions: z.array(interviewQuestionSchema),
  answers: z.array(
    z.object({ questionId: z.string(), answer: z.string(), feedback: answerFeedbackSchema, answeredAt: z.string() }),
  ),
  provenance: provenanceSchema,
});

export type DocumentKind = z.infer<typeof documentKindSchema>;
export type DocumentSummary = z.infer<typeof documentSummarySchema>;
export type EmmyDocument = z.infer<typeof documentSchema>;
export type LetterTone = z.infer<typeof letterToneSchema>;
export type ResumeReview = z.infer<typeof resumeReviewSchema>;
export type TailoredResume = z.infer<typeof tailoredResumeSchema>;
export type CoverLetter = z.infer<typeof coverLetterSchema>;
export type InterviewQuestion = z.infer<typeof interviewQuestionSchema>;
export type AnswerFeedback = z.infer<typeof answerFeedbackSchema>;
export type CareerOutlook = z.infer<typeof careerOutlookSchema>;
export type InterviewSessionContent = z.infer<typeof interviewSessionContentSchema>;
export type Provenance = z.infer<typeof provenanceSchema>;

export const studioApi = {
  reviewResume: (language: StudioLanguage) =>
    callEmmy("studio_review_resume", studioResult(resumeReviewSchema), { request: { language } }),
  tailorResume: (jobId: JobId, language: StudioLanguage) =>
    callEmmy("studio_tailor_resume", studioResult(tailoredResumeSchema), { request: { jobId, language } }),
  coverLetter: (input: { jobId: JobId; language: StudioLanguage; tone: LetterTone; note: string }) =>
    callEmmy("studio_cover_letter", studioResult(coverLetterSchema), { request: input }),
  startInterview: (jobId: JobId, language: StudioLanguage, count = 6) =>
    callEmmy("studio_start_interview", interviewSessionSchema, { request: { jobId, language, count } }),
  answerQuestion: (input: { documentId: string; questionId: string; answer: string }) =>
    callEmmy("studio_answer_question", answerFeedbackSchema, { request: input }),
  careerOutlook: (language: StudioLanguage) =>
    callEmmy("studio_career_outlook", studioResult(careerOutlookSchema), { request: { language } }),
  listDocuments: (kind?: DocumentKind) =>
    call("list_documents", z.array(documentSummarySchema), { request: kind ? { kind } : {} }, () => []),
  getDocument: (id: string) => call("get_document", documentSchema, { request: { id } }),
  deleteDocument: (id: string) => call("delete_document", nullSchema, { request: { id } }),
};

export const studioKeys = {
  documents: ["studio", "documents"] as const,
  document: (id: string) => ["studio", "document", id] as const,
};
