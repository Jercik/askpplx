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
      providerMetadata: { perplexity: { searchQueries: ["q"] } },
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

    expect(finish).toMatchObject({ type: "finish" });
    expect(
      finish?.type === "finish" ? finish.sources.map((source) => source.url) : [],
    ).toStrictEqual(["https://bun.example/blog", "https://other.example/page"]);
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
