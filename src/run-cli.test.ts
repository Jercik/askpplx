import type { Mock } from "vitest";
import { describe, expect, it, vi } from "vitest";

import type { AskPerplexityResult } from "./ask-perplexity.js";
import type { CliDependencies } from "./run-cli.js";
import { formatResult, runCli } from "./run-cli.js";

// Mock config module so no test can read the real stored configuration
vi.mock("./config.js", () => ({
  getPerplexityApiKey: vi.fn(),
}));

const DEFAULT_SYSTEM_PROMPT = "You are a helpful assistant.";

function createMockResult(overrides: Partial<AskPerplexityResult> = {}): AskPerplexityResult {
  return {
    text: "Test response",
    sources: [
      {
        type: "source",
        sourceType: "url",
        id: "1",
        url: "https://example.com",
        providerMetadata: { perplexity: { resultId: 1 } },
      },
    ],
    usage: {
      inputTokens: 10,
      outputTokens: 20,
      totalTokens: 30,
      inputTokenDetails: {},
      outputTokenDetails: {},
    },
    providerMetadata: {
      perplexity: {
        images: [],
        usage: {
          citationTokens: 5,
          numSearchQueries: 1,
        },
        searchQueries: null,
        cost: null,
        toolCalls: null,
      },
    },
    ...overrides,
  };
}

type MockPart =
  | { type: "text-delta"; text: string }
  | { type: "reasoning-start" }
  | { type: "reasoning-delta"; text: string }
  | { type: "reasoning-end" };

function textParts(chunks: string[]): MockPart[] {
  return chunks.map((text) => ({ type: "text-delta", text }));
}

function createMockStreamResult(
  parts: MockPart[] = textParts(["Streamed ", "response"]),
  failure?: Error,
  incompleteReason?: string,
) {
  const { sources, usage, providerMetadata } = createMockResult();
  return (async function* mockParts() {
    yield* parts;
    if (failure) {
      throw failure;
    }
    yield {
      type: "finish",
      result: {
        sources,
        usage,
        providerMetadata,
        ...(incompleteReason === undefined ? {} : { incompleteReason }),
      },
    };
  })();
}

type MockCliDependencies = Omit<CliDependencies, "write" | "warn"> & {
  write: Mock<(text: string) => void>;
  warn: Mock<(text: string) => void>;
};

function createMockDeps(
  overrides: Partial<
    Pick<CliDependencies, "streamPerplexity" | "loadSystemPrompt" | "getApiKey">
  > = {},
): MockCliDependencies {
  return {
    streamPerplexity: vi.fn().mockReturnValue(createMockStreamResult()),
    loadSystemPrompt: vi.fn().mockResolvedValue(DEFAULT_SYSTEM_PROMPT),
    getApiKey: vi.fn().mockReturnValue("test-api-key"),
    write: vi.fn<(text: string) => void>(),
    warn: vi.fn<(text: string) => void>(),
    ...overrides,
  };
}

describe("formatResult", () => {
  it("preserves indentation and trailing whitespace in plain text", () => {
    const result = createMockResult({ text: "\tprintf first\n\tprintf second \n", sources: [] });

    expect(formatResult(result, { json: false })).toBe("\tprintf first\n\tprintf second \n");
  });

  it("returns text with sources when json is false", () => {
    const result = createMockResult({ text: "Hello world" });

    const output = formatResult(result, { json: false });

    expect(output).toBe("Hello world\n\nSources:\n[1] https://example.com");
  });

  it("numbers each source by the search result id the answer cites and lists the unnumbered ones as they come", () => {
    const result = createMockResult({
      text: "Bun is fast [web:3], Deno is secure [web:7].",
      sources: [
        {
          type: "source",
          sourceType: "url",
          id: "3",
          url: "https://bun.example/blog",
          providerMetadata: { perplexity: { resultId: 3 } },
        },
        {
          type: "source",
          sourceType: "url",
          id: "7",
          url: "https://deno.example/security",
          providerMetadata: { perplexity: { resultId: 7 } },
        },
        {
          type: "source",
          sourceType: "url",
          id: "fetched-page",
          url: "https://fetched.example/page",
          providerMetadata: { perplexity: { snippet: "fetched text" } },
        },
      ],
    });

    const output = formatResult(result, { json: false });

    expect(output).toBe(
      "Bun is fast [web:3], Deno is secure [web:7].\n\nSources:\n" +
        "[3] https://bun.example/blog\n" +
        "[7] https://deno.example/security\n" +
        "- https://fetched.example/page",
    );
  });

  it("returns text without sources section when no sources", () => {
    const result = createMockResult({ text: "Hello world", sources: [] });

    const output = formatResult(result, { json: false });

    expect(output).toBe("Hello world");
  });

  it("returns JSON string when json is true", () => {
    const result = createMockResult({ text: "Hello world" });

    const output = formatResult(result, { json: true });

    expect(JSON.parse(output)).toStrictEqual({
      text: "Hello world",
      sources: [
        {
          type: "source",
          sourceType: "url",
          id: "1",
          url: "https://example.com",
          providerMetadata: { perplexity: { resultId: 1 } },
        },
      ],
      usage: {
        inputTokens: 10,
        outputTokens: 20,
        totalTokens: 30,
        inputTokenDetails: {},
        outputTokenDetails: {},
      },
      providerMetadata: {
        perplexity: {
          images: [],
          usage: {
            citationTokens: 5,
            numSearchQueries: 1,
          },
          searchQueries: null,
          cost: null,
          toolCalls: null,
        },
      },
    });
  });
});

describe("runCli", () => {
  describe("non-streaming mode", () => {
    it("calls streamPerplexity with correct parameters", async () => {
      const deps = createMockDeps();

      await runCli("test prompt", { model: "low", stream: false }, deps);

      expect(deps.streamPerplexity).toHaveBeenCalledWith({
        apiKey: "test-api-key",
        model: "low",
        prompt: "test prompt",
        system: DEFAULT_SYSTEM_PROMPT,
        searchContextSize: undefined,
      });
    });

    it("passes searchContextSize when context option provided", async () => {
      const deps = createMockDeps();

      await runCli("test prompt", { model: "fast", context: "low", stream: false }, deps);

      expect(deps.streamPerplexity).toHaveBeenCalledWith(
        expect.objectContaining({ searchContextSize: "low" }),
      );
    });

    it("outputs text with sources", async () => {
      const deps = createMockDeps({
        streamPerplexity: vi
          .fn()
          .mockReturnValue(createMockStreamResult(textParts(["API response"]))),
      });

      await runCli("test prompt", { model: "fast", stream: false }, deps);

      expect(deps.write).toHaveBeenCalledWith(
        "API response\n\nSources:\n[1] https://example.com\n",
      );
    });
  });

  describe("reasoning", () => {
    const reasoningParts: MockPart[] = [
      { type: "reasoning-start" },
      { type: "reasoning-delta", text: "pondering" },
      { type: "reasoning-end" },
      ...textParts(["Answer"]),
    ];

    it("omits reasoning parts by default when streaming", async () => {
      const deps = createMockDeps({
        streamPerplexity: vi.fn().mockReturnValue(createMockStreamResult(reasoningParts)),
      });

      await runCli("test prompt", { model: "fast" }, deps);

      const written = deps.write.mock.calls.map(([text]) => text).join("");
      expect(written).toBe("Answer\n\nSources:\n[1] https://example.com\n");
    });

    it("writes reasoning inside think tags with showThinking when streaming", async () => {
      const deps = createMockDeps({
        streamPerplexity: vi.fn().mockReturnValue(createMockStreamResult(reasoningParts)),
      });

      await runCli("test prompt", { model: "fast", showThinking: true }, deps);

      const written = deps.write.mock.calls.map(([text]) => text).join("");
      expect(written).toBe("<think>pondering</think>Answer\n\nSources:\n[1] https://example.com\n");
    });

    it("omits reasoning from JSON text by default", async () => {
      const deps = createMockDeps({
        streamPerplexity: vi.fn().mockReturnValue(createMockStreamResult(reasoningParts)),
      });

      await runCli("test prompt", { model: "fast", json: true }, deps);

      const [output] = deps.write.mock.calls[0] ?? [];
      expect(JSON.parse(output ?? "")).toMatchObject({ text: "Answer" });
    });

    it("includes think-tagged reasoning in JSON text with showThinking", async () => {
      const deps = createMockDeps({
        streamPerplexity: vi.fn().mockReturnValue(createMockStreamResult(reasoningParts)),
      });

      await runCli("test prompt", { model: "fast", json: true, showThinking: true }, deps);

      const [output] = deps.write.mock.calls[0] ?? [];
      expect(JSON.parse(output ?? "")).toMatchObject({ text: "<think>pondering</think>Answer" });
    });

    it("rejects when the stream reports an error", async () => {
      const deps = createMockDeps({
        streamPerplexity: vi
          .fn()
          .mockReturnValue(createMockStreamResult([], new Error("upstream failed"))),
      });

      await expect(runCli("test prompt", { model: "fast" }, deps)).rejects.toThrow(
        "upstream failed",
      );
    });
  });

  describe("streaming mode", () => {
    it("writes streamed chunks in order, then the sources section", async () => {
      const deps = createMockDeps();

      await runCli("test prompt", { model: "fast" }, deps);

      expect(deps.write.mock.calls).toStrictEqual([
        ["Streamed "],
        ["response"],
        ["\n\nSources:\n[1] https://example.com\n"],
      ]);
    });
  });

  describe("incomplete responses", () => {
    it.each([
      ["streaming", {}],
      ["non-streaming", { stream: false }],
    ])("warns on stderr after the answer when %s", async (_mode, modeOptions) => {
      const deps = createMockDeps({
        streamPerplexity: vi
          .fn()
          .mockReturnValue(
            createMockStreamResult(textParts(["Cut off"]), undefined, "max_output_tokens"),
          ),
      });

      await runCli("test prompt", { model: "fast", ...modeOptions }, deps);

      expect(deps.warn.mock.calls).toStrictEqual([
        ["Warning: the response is incomplete (max_output_tokens).\n"],
      ]);
      const lastWrite = Math.max(...deps.write.mock.invocationCallOrder);
      expect(deps.warn.mock.invocationCallOrder[0]).toBeGreaterThan(lastWrite);
    });

    it("adds the reason to the JSON result", async () => {
      const deps = createMockDeps({
        streamPerplexity: vi
          .fn()
          .mockReturnValue(
            createMockStreamResult(textParts(["Cut off"]), undefined, "max_output_tokens"),
          ),
      });

      await runCli("test prompt", { model: "fast", json: true }, deps);

      expect(JSON.parse(deps.write.mock.calls.map(([text]) => text).join(""))).toMatchObject({
        text: "Cut off",
        incompleteReason: "max_output_tokens",
      });
    });

    it("does not warn when the response completes", async () => {
      const deps = createMockDeps();

      await runCli("test prompt", { model: "fast" }, deps);

      expect(deps.warn).not.toHaveBeenCalled();
    });
  });

  describe("common behavior", () => {
    it("loads default system prompt when no custom path provided", async () => {
      const deps = createMockDeps();

      await runCli("test prompt", { model: "fast", stream: false }, deps);

      expect(deps.loadSystemPrompt).toHaveBeenCalledWith(undefined);
    });

    it("loads custom system prompt when path provided", async () => {
      const customPrompt = "Custom system prompt";
      const deps = createMockDeps({
        loadSystemPrompt: vi.fn().mockResolvedValue(customPrompt),
      });

      await runCli(
        "test prompt",
        { model: "fast", system: "/path/to/prompt.md", stream: false },
        deps,
      );

      expect(deps.loadSystemPrompt).toHaveBeenCalledWith("/path/to/prompt.md");
      expect(deps.streamPerplexity).toHaveBeenCalledWith(
        expect.objectContaining({ system: customPrompt }),
      );
    });

    it("rejects when the API key is missing", async () => {
      const deps = createMockDeps({
        getApiKey: vi.fn(),
      });

      await expect(runCli("test prompt", { model: "fast" }, deps)).rejects.toThrow(
        "Perplexity API key is required\n" +
          "Set it with: export PERPLEXITY_API_KEY='your-api-key'\n" +
          "Or store it: askpplx config --set-api-key 'your-api-key'",
      );
    });
  });
});
