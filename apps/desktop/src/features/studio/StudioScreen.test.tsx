import { fireEvent, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { desktop } from "@/test/desktop";
import { setTauriAdapterOverride } from "@/lib/tauri/adapter";
import { t } from "@/lib/i18n";

afterEach(() => setTauriAdapterOverride(null));

const generatedAt = "2026-12-11T12:00:00Z";
const report = {
  roleFits: [],
  salaryForTarget: null,
  expectedSalaryPercentile: null,
  gap: {
    targetRoles: ["Backend"],
    targetJobs: 42,
    strengths: [],
    gaps: [],
    plan: [],
    coverageNow: 0.5,
    coverageAfterPlan: 0.7,
    generatedAt,
  },
};
const summary = {
  id: "outlook",
  kind: "career_outlook",
  jobId: null,
  title: "Backend engineer",
  createdAt: generatedAt,
  updatedAt: generatedAt,
};

it("reads stored outlooks with the original market report and flags unsupported numbers", async () => {
  desktop(true, {
    list_documents: [summary],
    get_document: {
      ...summary,
      content: {
        report,
        outlook: {
          headline: "Your career options",
          outlook: [],
          opportunities: [],
          risks: [],
          nextSteps: [],
          unverifiedNumbers: ["95%"],
          provenance: { provider: "test", model: "sample" },
        },
      },
    },
  });
  fireEvent.click(await screen.findByText(t("navStudio")));
  fireEvent.click(await screen.findByRole("button", { name: t("documents") }));
  fireEvent.click(await screen.findByText("Backend engineer"));
  expect(await screen.findByText("Your career options")).toBeVisible();
  expect(screen.getByText(t("unsupported"))).toBeVisible();
  expect(screen.getByText(/Sample|Выборка/)).toHaveTextContent("42");
});

it("sends only the current interview answer and shows the matching feedback after refetch", async () => {
  const provenance = { provider: "custom", model: "local" };
  const interview = { ...summary, id: "practice", kind: "interview_session", title: "Interview exercise" };
  const session = {
    jobId: "42", source: "jobicy", sourceUrl: "https://example.test/job/42", language: "en", provenance,
    questions: [
      { id: "q1", kind: "role", question: "Why this role?", whatGoodLooksLike: "Describe motivation" },
      { id: "q2", kind: "technical", question: "Where do you cache?", whatGoodLooksLike: "Measure latency" },
    ],
    answers: [],
  };
  const feedback = {
    score: 4, verdict: "Concrete example", strengths: ["Bounded cache"], improvements: ["Name the trade-off"],
    strongerAnswerOutline: ["Add measurements"], followUp: "How often do you invalidate?", provenance,
  };
  const { invoke, responses } = desktop(true, {
    list_documents: [interview],
    get_document: { ...interview, content: session },
    studio_answer_question: feedback,
  });
  fireEvent.click(await screen.findByText(t("navStudio")));
  fireEvent.click(await screen.findByRole("button", { name: t("documents") }));
  fireEvent.click(await screen.findByText(interview.title));
  const field = await screen.findByLabelText(t("answer") + " 2");
  const answer = "I cache frequently requested immutable objects.";
  fireEvent.change(field, { target: { value: "   " } });
  fireEvent.click(screen.getAllByRole("button", { name: t("evaluate") })[1]!);
  expect(invoke.mock.calls.some(([command]) => command === "studio_answer_question")).toBe(false);
  fireEvent.change(field, { target: { value: answer } });
  responses.get_document = {
    ...interview,
    content: { ...session, answers: [{ questionId: "q2", answer, feedback, answeredAt: generatedAt }] },
  };
  fireEvent.click(screen.getAllByRole("button", { name: t("evaluate") })[1]!);
  expect(await screen.findByText("4/5 · Concrete example")).toBeVisible();
  expect(screen.getByText("Name the trade-off")).toBeVisible();
  expect(screen.getByText("How often do you invalidate?")).toBeVisible();
  expect(invoke).toHaveBeenCalledWith("studio_answer_question", {
    request: { documentId: interview.id, questionId: "q2", answer },
  });
});

it("preserves legacy interview answers but never offers to send them to a provider", async () => {
  const interview = { ...summary, id: "old", kind: "interview_session", title: "Old interview" };
  const provenance = { provider: "test", model: "offline" };
  const { invoke } = desktop(true, {
    list_documents: [interview],
    get_document: { ...interview, content: {
      jobId: "42", language: "en", provenance,
      questions: [{ id: "q1", kind: "role", question: "Your example?", whatGoodLooksLike: "Context" }],
      answers: [{ questionId: "q1", answer: "My own notes", answeredAt: generatedAt, feedback: {
        score: 4, verdict: "Specific", strengths: [], improvements: [], strongerAnswerOutline: [],
        followUp: null, provenance,
      } }],
    } },
  });
  fireEvent.click(await screen.findByText(t("navStudio")));
  fireEvent.click(await screen.findByRole("button", { name: t("documents") }));
  fireEvent.click(await screen.findByText(interview.title));
  expect(await screen.findByDisplayValue("My own notes")).toHaveAttribute("readonly");
  expect(screen.getByText("4/5 · Specific")).toBeVisible();
  expect(screen.getByRole("button", { name: t("evaluate") })).toBeDisabled();
  expect(invoke.mock.calls.some(([command]) => command === "studio_answer_question")).toBe(false);
});

it("keeps unverified letter content out of the default reading view", async () => {
  const letter = { ...summary, id: "letter", kind: "cover_letter", title: "Application draft" };
  desktop(true, {
    list_documents: [letter],
    get_document: {
      ...letter,
      content: {
        subject: "Example role", body: "Invented experience here.", unsupported: ["Kubernetes"], wordCount: 3,
        provenance: { provider: "test", model: "offline" },
      },
    },
  });
  fireEvent.click(await screen.findByText(t("navStudio")));
  fireEvent.click(await screen.findByRole("button", { name: t("documents") }));
  fireEvent.click(await screen.findByText(letter.title));
  expect(await screen.findByText(t("unsupported"))).toBeVisible();
  expect(screen.getByText("Invented experience here.")).not.toBeVisible();
});

it("reports a missing salary sample and keeps filter scope across tabs", async () => {
  const { invoke } = desktop(true, {
    market_overview: {
      total: 3,
      withSalary: 1,
      skills: [],
      softSkills: [],
      salary: null,
      bySeniority: [],
      byCountry: [],
      workModes: [],
      employmentTypes: [],
      topCompanies: [],
      topTitles: [],
      sources: [],
      weekly: [{ weekStart: generatedAt, count: 3 }],
      generatedAt,
    },
  });
  fireEvent.click(await screen.findByText(t("navInsights")));
  await screen.findByText(t("weeklyJobs"));
  fireEvent.change(screen.getByLabelText(t("jobTitle")), { target: { value: "Backend" } });
  fireEvent.click(screen.getByText(t("filtersApply")));
  fireEvent.click(screen.getByRole("tab", { name: t("salaries") }));
  expect(await screen.findByText(t("noSample"))).toBeVisible();
  expect(invoke).toHaveBeenCalledWith("market_overview", { request: expect.objectContaining({ role: "Backend" }) });
});
