import { describe, expect, it } from "vitest";

import contractFixtures from "../../../../tests/contracts/m2_ipc_contracts.json";

import {
  autocompleteLocations,
  autocompleteRequestSchema,
  autocompleteSkills,
  catalogStatusSchema,
  createCatalogApi,
  createSearchQuery,
  filterOptionsSchema,
  getCatalogStatus,
  getFilterOptions,
  getLocalJob,
  getSearchFacets,
  ipcErrorSchema,
  jobDetailSchema,
  jobIdSchema,
  jobSearchPageSchema,
  locationSuggestionsSchema,
  openApplication,
  openOriginalJob,
  searchCursorSchema,
  searchFacetsSchema,
  searchLocalJobs,
  searchQuerySchema,
  skillSuggestionsSchema,
} from "@/lib/catalog";
import type { TauriAdapter } from "@/lib/tauri/adapter";

describe("catalog IPC boundary", () => {
  it("resolves the application on the desktop using only the trusted job ID", async () => {
    const calls: Array<[string, Record<string, unknown> | undefined]> = [];
    const adapter: TauriAdapter = {
      isAvailable: () => true,
      listen: async () => () => undefined,
      invoke: async (command, args) => { calls.push([command, args]); return null; },
    };
    const api = createCatalogApi(adapter);
    await api.openApplication(jobIdSchema.parse("71"));
    expect(calls).toEqual([["open_application", { jobId: "71" }]]);
  });

  it("routes IPC through an injectable adapter and validates its response", async () => {
    const calls: Array<{ command: string; args: Record<string, unknown> | undefined }> = [];
    const adapter: TauriAdapter = {
      isAvailable: () => true,
      invoke: (command, args) => {
        calls.push({ command, args });
        return Promise.resolve(contractFixtures.valid.searchPage);
      },
      listen: () => Promise.resolve(() => undefined),
    };
    const api = createCatalogApi(adapter);
    const request = createSearchQuery({ text: "rust" });

    await expect(api.searchLocalJobs(request)).resolves.toEqual(
      contractFixtures.valid.searchPage,
    );
    expect(calls).toEqual([{ command: "search_jobs", args: { request } }]);
  });

  it("uses exact filter-options and autocomplete IPC envelopes", async () => {
    const calls: Array<{ command: string; args: Record<string, unknown> | undefined }> = [];
    const adapter: TauriAdapter = {
      isAvailable: () => true,
      invoke: (command, args) => {
        calls.push({ command, args });
        if (command === "get_filter_options") {
          return Promise.resolve(contractFixtures.valid.filterOptions);
        }
        if (command === "autocomplete_skills") {
          return Promise.resolve(contractFixtures.valid.skillSuggestions);
        }
        return Promise.resolve(contractFixtures.valid.locationSuggestions);
      },
      listen: () => Promise.resolve(() => undefined),
    };
    const api = createCatalogApi(adapter);

    await api.getFilterOptions();
    await api.autocompleteSkills("Python", 20);
    await api.autocompleteLocations("Berlin", 20);

    expect(calls).toEqual([
      { command: "get_filter_options", args: undefined },
      {
        command: "autocomplete_skills",
        args: { request: { query: "Python", limit: 20 } },
      },
      {
        command: "autocomplete_locations",
        args: { request: { query: "Berlin", limit: 20 } },
      },
    ]);
  });

  it("uses validated browser fallbacks outside Tauri", async () => {
    await expect(getCatalogStatus()).resolves.toMatchObject({
      state: "missing",
      totalJobs: 0,
    });
    await expect(searchLocalJobs(createSearchQuery({ text: "python" }))).resolves.toEqual({
      items: [],
      nextCursor: null,
      total: 0,
    });
    await expect(getSearchFacets()).resolves.toEqual({
      skills: [],
      locations: [],
      sources: [],
    });
    await expect(getFilterOptions()).resolves.toMatchObject({
      sources: [],
      remoteModes: ["remote", "hybrid", "onsite"],
    });
    await expect(autocompleteSkills("Python")).resolves.toEqual([]);
    await expect(autocompleteLocations("Berlin")).resolves.toEqual([]);
    const id = jobIdSchema.parse("1");
    await expect(getLocalJob(id)).rejects.toEqual({ code: "catalog_missing" });
    await expect(openOriginalJob(id)).rejects.toEqual({ code: "catalog_missing" });
    await expect(openApplication(id)).rejects.toEqual({ code: "catalog_missing" });
  });

  it("creates a normalized typed search query with an optional bounded cursor", () => {
    expect(
      createSearchQuery({
        text: "  Python backend  ",
        skills: ["Python (computer programming)"],
        locations: ["US"],
        remoteModes: ["remote"],
        seniorities: ["senior"],
        employmentTypes: ["full_time"],
        salaryMinUsdYear: 100_000,
        salaryKnownOnly: true,
        sources: ["greenhouse"],
        sort: "salary",
        cursor: searchCursorSchema.parse("opaque-cursor"),
      }),
    ).toMatchObject({
      text: "Python backend",
      sort: "salary",
      cursor: "opaque-cursor",
    });
  });

  it("accepts only positive decimal string job IDs on the wire", () => {
    expect(jobIdSchema.parse("78719")).toBe("78719");
    expect(() => jobIdSchema.parse(78719)).toThrow();
    expect(() => jobIdSchema.parse("078719")).toThrow();
    expect(() => jobIdSchema.parse("+1")).toThrow();
  });

  it("parses every shared valid Rust/TypeScript fixture", () => {
    expect(catalogStatusSchema.safeParse(contractFixtures.valid.catalogStatus).success).toBe(true);
    expect(searchQuerySchema.safeParse(contractFixtures.valid.searchQuery).success).toBe(true);
    expect(jobSearchPageSchema.safeParse(contractFixtures.valid.searchPage).success).toBe(true);
    expect(jobDetailSchema.safeParse(contractFixtures.valid.jobDetail).success).toBe(true);
    expect(searchFacetsSchema.safeParse(contractFixtures.valid.facets).success).toBe(true);
    expect(
      autocompleteRequestSchema.safeParse(contractFixtures.valid.autocompleteRequest).success,
    ).toBe(true);
    expect(filterOptionsSchema.safeParse(contractFixtures.valid.filterOptions).success).toBe(true);
    expect(skillSuggestionsSchema.safeParse(contractFixtures.valid.skillSuggestions).success).toBe(
      true,
    );
    expect(
      locationSuggestionsSchema.safeParse(contractFixtures.valid.locationSuggestions).success,
    ).toBe(true);
    for (const error of contractFixtures.valid.ipcErrors) {
      expect(ipcErrorSchema.safeParse(error).success).toBe(true);
    }
  });

  it("rejects invalid autocomplete requests before IPC", async () => {
    for (const fixture of contractFixtures.invalidAutocompleteRequests) {
      expect(autocompleteRequestSchema.safeParse(fixture.value).success, fixture.name).toBe(false);
    }
    await expect(autocompleteSkills("Python", 21)).rejects.toThrow();
  });

  it("rejects shared unknown fields, enums, array overflow, cursor overflow, and salary errors", () => {
    for (const fixture of contractFixtures.invalidSearchQueries) {
      expect(searchQuerySchema.safeParse(fixture.value).success, fixture.name).toBe(false);
    }
  });

  it("counts astral Unicode values by scalars at the shared boundary", () => {
    for (const fixture of contractFixtures.unicodeLengthCases) {
      const value = {
        ...contractFixtures.valid.searchQuery,
        text: fixture.scalar.repeat(fixture.count),
      };
      expect(searchQuerySchema.safeParse(value).success, fixture.name).toBe(fixture.valid);
    }
  });

  it("enforces the shared Unicode-scalar limit for job descriptions", () => {
    for (const fixture of contractFixtures.descriptionLengthCases) {
      const value = {
        ...contractFixtures.valid.jobDetail,
        description: fixture.scalar.repeat(fixture.count),
      };
      expect(jobDetailSchema.safeParse(value).success, fixture.name).toBe(fixture.valid);
    }
  });

  it("requires the current snapshot original URL to use HTTPS", () => {
    expect(
      jobDetailSchema.safeParse({
        ...contractFixtures.valid.jobDetail,
        sourceUrl: "http://example.com/jobs/42",
      }).success,
    ).toBe(false);
  });

  it("keeps every response object strict, including nested objects", () => {
    for (const fixture of contractFixtures.invalidResponses) {
      const result = (() => {
        switch (fixture.schema) {
          case "catalogStatus":
            return catalogStatusSchema.safeParse(fixture.value);
          case "searchPage":
            return jobSearchPageSchema.safeParse(fixture.value);
          case "jobDetail":
            return jobDetailSchema.safeParse(fixture.value);
          case "facets":
            return searchFacetsSchema.safeParse(fixture.value);
          case "filterOptions":
            return filterOptionsSchema.safeParse(fixture.value);
          case "skillSuggestions":
            return skillSuggestionsSchema.safeParse(fixture.value);
          case "locationSuggestions":
            return locationSuggestionsSchema.safeParse(fixture.value);
          case "ipcError":
            return ipcErrorSchema.safeParse(fixture.value);
          default:
            throw new Error(`Unknown fixture schema: ${fixture.schema}`);
        }
      })();
      expect(result.success, fixture.name).toBe(false);
    }
  });

  it("rejects invalid calls before crossing IPC", async () => {
    expect(() =>
      searchQuerySchema.parse({
        ...createSearchQuery(),
        sort: "match",
      }),
    ).toThrow();
    await expect(searchLocalJobs({ ...createSearchQuery(), limit: 0 })).rejects.toThrow();
  });
});
