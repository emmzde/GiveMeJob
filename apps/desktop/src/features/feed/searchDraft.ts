import { createSearchQuery } from "@/lib/catalog";
import type { EmploymentType, Freshness, RemoteMode, SearchQuery, SearchSort, Seniority } from "@/lib/catalog";

export interface SearchDraft {
  text: string;
  skills: readonly string[];
  locations: readonly string[];
  remoteModes: readonly RemoteMode[];
  seniorities: readonly Seniority[];
  employmentTypes: readonly EmploymentType[];
  salaryMinUsdYear: number | undefined;
  salaryKnownOnly: boolean;
  companies: readonly string[];
  sources: readonly string[];
  sort: SearchSort;
  freshness: Freshness;
  postedWithinDays: number | undefined;
}

const emptySearchDraft: SearchDraft = {
  text: "",
  skills: [],
  locations: [],
  remoteModes: [],
  seniorities: [],
  employmentTypes: [],
  salaryMinUsdYear: undefined,
  salaryKnownOnly: false,
  companies: [],
  sources: [],
  sort: "relevance",
  freshness: "open",
  postedWithinDays: undefined,
};

const emptyFilters: Omit<SearchDraft, "sort" | "text"> = {
  freshness: "open",
  postedWithinDays: undefined,
  skills: [],
  locations: [],
  remoteModes: [],
  seniorities: [],
  employmentTypes: [],
  salaryMinUsdYear: undefined,
  salaryKnownOnly: false,
  companies: [],
  sources: [],
};

function compareStrings(left: string, right: string): number {
  if (left < right) return -1;
  if (left > right) return 1;
  return 0;
}

function normalizeValues<T extends string>(values: readonly T[]): T[] {
  return [...new Set(values.map((value) => value.trim()).filter(Boolean) as T[])].sort(compareStrings);
}

export function createSearchDraft(overrides: Partial<SearchDraft> = {}): SearchDraft {
  return { ...emptySearchDraft, ...overrides };
}

/** Clears filters while preserving search text and the separately controlled sort. */
export function resetSearchFilters(draft: SearchDraft): SearchDraft {
  return { text: draft.text, sort: draft.sort, ...emptyFilters };
}

export function searchDraftToQuery(draft: SearchDraft): SearchQuery {
  return createSearchQuery({
    text: draft.text,
    skills: normalizeValues(draft.skills),
    locations: normalizeValues(draft.locations),
    remoteModes: normalizeValues(draft.remoteModes),
    seniorities: normalizeValues(draft.seniorities),
    employmentTypes: normalizeValues(draft.employmentTypes),
    salaryMinUsdYear: draft.salaryMinUsdYear,
    salaryKnownOnly: draft.salaryKnownOnly,
    companies: normalizeValues(draft.companies),
    sources: normalizeValues(draft.sources),
    sort: draft.sort,
    freshness: draft.freshness,
    ...(draft.postedWithinDays === undefined ? {} : { postedWithinDays: draft.postedWithinDays }),
  });
}
