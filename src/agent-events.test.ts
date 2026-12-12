import { describe, expect, it } from "vitest";

import { interpretAgentEvents } from "./agent-events.js";
import type { PerplexityPart } from "./perplexity-result.js";

async function interpret(events: unknown[]): Promise<PerplexityPart[]> {
  const parts: PerplexityPart[] = [];
  for await (const part of interpretAgentEvents(
    (async function* eventsOf() {
      yield* events;
    })(),
  )) {
    parts.push(part);
  }
  return parts;
}

const result = { id: 3, title: "Bun", url: "https://bun.example/blog", snippet: "fast" };

describe("interpretAgentEvents", () => {
  it("streams answer text and finishes with sources, usage and metadata", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", item_id: "m1", content_index: 0, delta: "Bun is " },
      { type: "response.output_text.delta", item_id: "m1", content_index: 0, delta: "fast." },
      { type: "response.output_text.done", item_id: "m1", content_index: 0, text: "Bun is fast." },
      {
        type: "response.completed",
        response: {
          output: [{ type: "search_results", queries: ["bun speed"], results: [result] }],
          usage: {
            input_tokens: 100,
            output_tokens: 40,
            input_tokens_details: { cached_tokens: 30 },
            output_tokens_details: { reasoning_tokens: 10 },
            tool_calls_details: { web_search: { invocation: 2 } },
            cost: { currency: "USD", total_cost: 0.01 },
          },
        },
      },
    ]);

    expect(parts).toStrictEqual([
      { type: "text-delta", text: "Bun is " },
      { type: "text-delta", text: "fast." },
      {
        type: "finish",
        result: {
          sources: [
            {
              type: "source",
              sourceType: "url",
              id: "3",
              url: "https://bun.example/blog",
              title: "Bun",
              providerMetadata: {
                perplexity: {
                  resultId: 3,
                  snippet: "fast",
                  date: null,
                  lastUpdated: null,
                  source: null,
                },
              },
            },
          ],
          usage: {
            inputTokens: 100,
            inputTokenDetails: { noCacheTokens: 70, cacheReadTokens: 30, cacheWriteTokens: 0 },
            outputTokens: 40,
            outputTokenDetails: { textTokens: 30, reasoningTokens: 10 },
            totalTokens: 140,
          },
          providerMetadata: {
            perplexity: {
              usage: { citationTokens: null, numSearchQueries: 2 },
              images: null,
              searchQueries: ["bun speed"],
              cost: {
                inputTokensCost: null,
                outputTokensCost: null,
                requestCost: null,
                totalCost: 0.01,
                currency: "USD",
                cacheCreationCost: null,
                cacheReadCost: null,
                toolCallsCost: null,
              },
              toolCalls: { web_search: { invocation: 2 } },
            },
          },
        },
      },
    ]);
  });

  it("emits the text the deltas missed when the item completes", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", item_id: "m1", delta: "Hel" },
      {
        type: "response.output_item.done",
        item: { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] },
      },
      { type: "response.completed", response: { output: [] } },
    ]);

    expect(parts.slice(0, 2)).toStrictEqual([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
    ]);
  });

  it("brackets reasoning thoughts and ignores thoughts outside a reasoning block", async () => {
    const parts = await interpret([
      { type: "response.reasoning.search_queries", thought: "ignored", queries: ["q"] },
      { type: "response.reasoning.started", thought: "plan " },
      { type: "response.reasoning.search_queries", thought: "search", queries: ["q"] },
      { type: "response.reasoning.stopped" },
      { type: "response.completed", response: { output: [] } },
    ]);

    expect(parts.slice(0, 4)).toStrictEqual([
      { type: "reasoning-start" },
      { type: "reasoning-delta", text: "plan " },
      { type: "reasoning-delta", text: "search" },
      { type: "reasoning-end" },
    ]);
    expect(parts[4]).toMatchObject({
      result: { providerMetadata: { perplexity: { searchQueries: ["q"] } } },
    });
  });

  it("lists sources without a result id after the numbered ones and drops duplicates", async () => {
    const [finish] = await interpret([
      {
        type: "response.output_item.done",
        item: {
          type: "message",
          content: [
            {
              type: "output_text",
              text: "x",
              annotations: [
                { url: "https://bun.example/blog", title: "Bun" },
                { url: "https://other.example/page" },
              ],
            },
          ],
        },
      },
      {
        type: "response.output_item.done",
        item: { type: "search_results", results: [result] },
      },
      { type: "response.completed", response: { output: [] } },
    ]).then((parts) => parts.filter((part) => part.type === "finish"));

    expect(finish?.result.sources).toMatchObject([
      {
        url: "https://bun.example/blog",
        providerMetadata: { perplexity: { resultId: 3, snippet: "fast" } },
      },
      { id: "https://other.example/page", url: "https://other.example/page" },
    ]);
    expect(finish?.result.sources[1]).not.toHaveProperty("providerMetadata.perplexity.resultId");
  });

  it("reports why an incomplete response stopped", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", item_id: "m1", delta: "Cut" },
      {
        type: "response.incomplete",
        response: { output: [], incomplete_details: { reason: "max_output_tokens" } },
      },
    ]);

    expect(parts[1]).toMatchObject({
      type: "finish",
      result: { incompleteReason: "max_output_tokens" },
    });
  });

  it("leaves the reason unset when the response completes", async () => {
    const [finish] = await interpret([{ type: "response.completed", response: { output: [] } }]);

    expect(finish).toHaveProperty("result");
    expect(finish).not.toHaveProperty("result.incompleteReason");
  });

  it("keeps a numbered source for every result id even when URLs repeat", async () => {
    const [finish] = await interpret([
      {
        type: "response.reasoning.search_results",
        results: [
          { id: 3, title: "A", url: "https://x.example/p" },
          { id: 12, title: "A again", url: "https://x.example/p" },
        ],
      },
      { type: "response.completed", response: { output: [] } },
    ]);

    expect(
      finish?.type === "finish" ? finish.result.sources.map((source) => source.id) : [],
    ).toStrictEqual(["3", "12"]);
  });

  it("ignores output items of other types whatever fields they carry", async () => {
    const parts = await interpret([
      {
        type: "response.output_item.done",
        item: { type: "finance_results", results: [{ symbol: "A" }] },
      },
      { type: "response.completed", response: { output: [] } },
    ]);

    expect(parts).toMatchObject([
      {
        type: "finish",
        result: { sources: [], providerMetadata: { perplexity: { searchQueries: null } } },
      },
    ]);
    expect(parts).toHaveLength(1);
  });

  it("rejects a search results item whose results lack a url", async () => {
    await expect(
      interpret([
        {
          type: "response.output_item.done",
          item: { type: "search_results", results: [{ title: "No URL" }] },
        },
      ]),
    ).rejects.toThrow("Unexpected event");
  });

  it("matches a final item without an id to the deltas that carried one", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", item_id: "m1", output_index: 0, delta: "Hi" },
      {
        type: "response.completed",
        response: { output: [{ type: "message", content: [{ type: "output_text", text: "Hi" }] }] },
      },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hi" },
    ]);
  });

  it("matches a final item with an id to the deltas that carried only an output index", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "Hi" },
      {
        type: "response.completed",
        response: {
          output: [{ type: "message", id: "m1", content: [{ type: "output_text", text: "Hi" }] }],
        },
      },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hi" },
    ]);
  });

  it("reconciles an id-only item completion with an index-only delta in the final output", async () => {
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "42" }] };
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "42" },
      { type: "response.output_item.done", item },
      { type: "response.completed", response: { output: [item] } },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "42" },
    ]);
  });

  it("emits only the missing suffix before later text when the snapshot supplies the index", async () => {
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "Hel" },
      { type: "response.output_text.done", item_id: "m1", text: "Hello" },
      { type: "response.output_text.delta", item_id: "m2", delta: " world" },
      { type: "response.incomplete", response: { output: [item] } },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
      { type: "text-delta", text: " world" },
    ]);
  });

  it("streams a completion immediately after an empty indexed delta", async () => {
    let requestedNextEvent = false;
    async function* events() {
      yield { type: "response.output_text.delta", output_index: 0, delta: "" };
      yield { type: "response.output_text.done", item_id: "m1", text: "Hello" };
      requestedNextEvent = true;
    }

    const parts = interpretAgentEvents(events());
    await expect(parts.next()).resolves.toStrictEqual({
      done: false,
      value: { type: "text-delta", text: "Hello" },
    });
    expect(requestedNextEvent).toBe(false);
    await parts.return(undefined);
  });

  it("uses the mapping in an empty delta to release the pending suffix", async () => {
    let requestedNextEvent = false;
    async function* events() {
      yield { type: "response.output_text.delta", output_index: 0, delta: "Hel" };
      yield { type: "response.output_text.done", item_id: "m1", text: "Hello" };
      yield { type: "response.output_text.delta", output_index: 0, item_id: "m1", delta: "" };
      requestedNextEvent = true;
    }

    const parts = interpretAgentEvents(events());
    await expect(parts.next()).resolves.toMatchObject({
      value: { type: "text-delta", text: "Hel" },
    });
    await expect(parts.next()).resolves.toMatchObject({
      value: { type: "text-delta", text: "lo" },
    });
    expect(requestedNextEvent).toBe(false);
    await parts.return(undefined);
  });

  it("emits queued text in order before reporting a connection error", async () => {
    const failure = new Error("Connection interrupted");
    async function* events() {
      yield { type: "response.output_text.delta", output_index: 0, delta: "A" };
      yield { type: "response.output_text.done", item_id: "m1", text: "B" };
      yield { type: "response.output_text.delta", item_id: "m2", delta: "C" };
      throw failure;
    }

    const parts = interpretAgentEvents(events());
    await expect(parts.next()).resolves.toMatchObject({ value: { type: "text-delta", text: "A" } });
    await expect(parts.next()).resolves.toMatchObject({ value: { type: "text-delta", text: "B" } });
    await expect(parts.next()).resolves.toMatchObject({ value: { type: "text-delta", text: "C" } });
    await expect(parts.next()).rejects.toBe(failure);
  });

  it("streams the missing suffix as soon as the item supplies the index", async () => {
    let requestedNextEvent = false;
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
    async function* events() {
      yield { type: "response.output_text.delta", output_index: 0, delta: "Hel" };
      yield { type: "response.output_text.done", item_id: "m1", text: "Hello" };
      yield { type: "response.output_item.done", output_index: 0, item };
      requestedNextEvent = true;
    }

    const parts = interpretAgentEvents(events());
    await expect(parts.next()).resolves.toStrictEqual({
      done: false,
      value: { type: "text-delta", text: "Hel" },
    });
    await expect(parts.next()).resolves.toStrictEqual({
      done: false,
      value: { type: "text-delta", text: "lo" },
    });
    expect(requestedNextEvent).toBe(false);
    await parts.return(undefined);
  });

  it("keeps a second completion pending until its own index is known", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "A" },
      { type: "response.output_text.delta", output_index: 1, delta: "B" },
      { type: "response.output_text.done", item_id: "m1", text: "Aa" },
      { type: "response.output_text.done", item_id: "m2", text: "Bb" },
      { type: "response.output_item.done", output_index: 0, item: { type: "message", id: "m1" } },
      { type: "response.output_text.delta", item_id: "m3", delta: "C" },
      {
        type: "response.completed",
        response: {
          output: [
            { type: "message", id: "m1" },
            { type: "message", id: "m2" },
          ],
        },
      },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "A" },
      { type: "text-delta", text: "B" },
      { type: "text-delta", text: "a" },
      { type: "text-delta", text: "b" },
      { type: "text-delta", text: "C" },
    ]);
  });

  it("recovers a suffix from an incomplete response when `response.output_text.done` omitted the text", async () => {
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "Hel" },
      { type: "response.output_text.done", item_id: "m1" },
      {
        type: "response.incomplete",
        response: { output: [item], incomplete_details: { reason: "max_output_tokens" } },
      },
    ]);

    expect(parts).toMatchObject([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
      { type: "finish", result: { incompleteReason: "max_output_tokens" } },
    ]);
  });

  it("recovers the item suffix once after `response.output_text.done` with null text", async () => {
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "Hel" },
      { type: "response.output_text.done", item_id: "m1", text: null },
      { type: "response.output_item.done", output_index: 0, item },
      { type: "response.completed", response: { output: [item] } },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
    ]);
  });

  it("ignores late deltas but accepts a longer snapshot after `response.output_text.done`", async () => {
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "Hel" },
      { type: "response.output_text.done", item_id: "m1", text: "Hel" },
      { type: "response.output_text.delta", item_id: "m1", delta: "!" },
      { type: "response.completed", response: { output: [item] } },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
    ]);
  });

  it("ignores a late first delta after `response.output_text.done` with null text", async () => {
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
    const parts = await interpret([
      { type: "response.output_text.done", item_id: "m1", text: null },
      { type: "response.output_text.delta", item_id: "m1", delta: "!" },
      { type: "response.completed", response: { output: [item] } },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hello" },
    ]);
  });

  it("matches an index-only completion to text streamed under the message ID", async () => {
    const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
    const parts = await interpret([
      { type: "response.output_text.delta", item_id: "m1", delta: "Hel" },
      { type: "response.output_text.done", output_index: 0, text: "Hello" },
      { type: "response.completed", response: { output: [item] } },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
    ]);
  });

  it.each([
    { completion: { item_id: "m1" }, late: { output_index: 0 } },
    { completion: { output_index: 0 }, late: { item_id: "m1" } },
  ])(
    "ignores a late chunk identified by $late after an empty completion identified by $completion",
    async ({ completion, late }) => {
      const item = { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] };
      const parts = await interpret([
        { type: "response.output_text.done", ...completion, text: null },
        { type: "response.output_text.delta", ...late, delta: "!" },
        { type: "response.completed", response: { output: [item] } },
      ]);

      expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
        { type: "text-delta", text: "Hello" },
      ]);
    },
  );

  it("keeps a numeric message ID separate from another message's output index", async () => {
    const parts = await interpret([
      { type: "response.output_text.done", item_id: "0", text: null },
      { type: "response.output_text.delta", output_index: 0, delta: "First" },
      { type: "response.output_text.delta", item_id: "0", content_index: 1, delta: "Second" },
      {
        type: "response.completed",
        response: {
          output: [
            { type: "message", id: "m1" },
            { type: "message", id: "0" },
          ],
        },
      },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "First" },
      { type: "text-delta", text: "Second" },
    ]);
  });

  it("keeps identical text from distinct messages when the final output supplies their ids", async () => {
    const content = [{ type: "output_text", text: "ha" }];
    const first = { type: "message", id: "m1", content };
    const second = { type: "message", id: "m2", content };
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "ha" },
      { type: "response.output_item.done", item: second },
      { type: "response.output_text.delta", item_id: "m3", delta: "!" },
      { type: "response.completed", response: { output: [first, second] } },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "ha" },
      { type: "text-delta", text: "ha" },
      { type: "text-delta", text: "!" },
    ]);
  });

  it("does not repeat text when one item was streamed under its index and under its id", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", output_index: 0, delta: "Hel" },
      { type: "response.output_text.delta", item_id: "m1", delta: "lo" },
      {
        type: "response.completed",
        response: {
          output: [
            { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello" }] },
          ],
        },
      },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
    ]);
  });

  it("keeps the order of the streamed text when the id came before the index", async () => {
    const parts = await interpret([
      { type: "response.output_text.delta", item_id: "m1", delta: "Hel" },
      { type: "response.output_text.delta", output_index: 0, delta: "lo" },
      {
        type: "response.completed",
        response: {
          output: [
            { type: "message", id: "m1", content: [{ type: "output_text", text: "Hello world" }] },
          ],
        },
      },
    ]);

    expect(parts.filter((part) => part.type === "text-delta")).toStrictEqual([
      { type: "text-delta", text: "Hel" },
      { type: "text-delta", text: "lo" },
      { type: "text-delta", text: " world" },
    ]);
  });

  it("rejects with the API's message when the response fails", async () => {
    await expect(
      interpret([{ type: "response.failed", error: { message: "quota exceeded" } }]),
    ).rejects.toThrow("quota exceeded");
  });

  it("rejects when the stream ends before the response completes", async () => {
    await expect(
      interpret([{ type: "response.output_text.delta", item_id: "m1", delta: "partial" }]),
    ).rejects.toThrow("ended the response before it completed");
  });

  it("rejects an event that does not have the expected shape", async () => {
    await expect(interpret([{ type: 7 }])).rejects.toThrow("Unexpected event");
  });
});
