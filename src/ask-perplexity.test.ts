import { afterEach, expect, test, vi } from "vitest";

import type { PerplexityPart } from "./perplexity-result.js";
import { streamPerplexity } from "./ask-perplexity.js";

afterEach(() => {
  vi.unstubAllGlobals();
});

function eventStream(...events: unknown[]): Response {
  const body = events.map((event) => `data: ${JSON.stringify(event)}\n\n`).join("");
  return new Response(body, { headers: { "Content-Type": "text/event-stream" } });
}

async function collect(parts: AsyncIterable<PerplexityPart>): Promise<PerplexityPart[]> {
  const collected: PerplexityPart[] = [];
  for await (const part of parts) {
    collected.push(part);
  }
  return collected;
}

const completed = { type: "response.completed", response: { output: [] } };

test("posts a streaming agent request with a preset, the system prompt and web search", async () => {
  const fetchMock = vi.fn().mockResolvedValue(eventStream(completed));
  vi.stubGlobal("fetch", fetchMock);

  await collect(
    streamPerplexity({
      apiKey: "key-1",
      model: "medium",
      prompt: "What is new?",
      system: "Be brief.",
      searchContextSize: "low",
    }),
  );

  const [url, init] = fetchMock.mock.calls[0] as [string, RequestInit];
  expect(url).toBe("https://api.perplexity.ai/v1/agent");
  expect(init.method).toBe("POST");
  expect(init.headers).toStrictEqual({
    "Content-Type": "application/json",
    Authorization: "Bearer key-1",
  });
  expect(JSON.parse(init.body as string)).toStrictEqual({
    preset: "medium",
    input: [
      { type: "message", role: "system", content: "Be brief." },
      { type: "message", role: "user", content: "What is new?" },
    ],
    tools: [{ type: "web_search", search_context_size: "low" }],
    stream: true,
  });
});

test("sends a model ID that is not a preset as a model and defaults the search context to high", async () => {
  const fetchMock = vi.fn().mockResolvedValue(eventStream(completed));
  vi.stubGlobal("fetch", fetchMock);

  await collect(streamPerplexity({ apiKey: "key-1", model: "perplexity/sonar", prompt: "Hi" }));

  const [, init] = fetchMock.mock.calls[0] as [string, RequestInit];
  expect(JSON.parse(init.body as string)).toStrictEqual({
    model: "perplexity/sonar",
    input: [{ type: "message", role: "user", content: "Hi" }],
    tools: [{ type: "web_search", search_context_size: "high" }],
    stream: true,
  });
});

test("yields answer text as the events arrive", async () => {
  vi.stubGlobal(
    "fetch",
    vi
      .fn()
      .mockResolvedValue(
        eventStream(
          { type: "response.output_text.delta", item_id: "m", delta: "Hi" },
          { type: "response.output_text.delta", item_id: "m", delta: "!" },
          completed,
        ),
      ),
  );

  const parts = await collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" }));

  expect(parts.slice(0, 2)).toStrictEqual([
    { type: "text-delta", text: "Hi" },
    { type: "text-delta", text: "!" },
  ]);
});

test("rejects with the message from the API's error body", async () => {
  vi.stubGlobal(
    "fetch",
    vi.fn().mockResolvedValue(
      Response.json(
        { error: { message: "Invalid API key" } },
        {
          status: 401,
          statusText: "Unauthorized",
        },
      ),
    ),
  );

  await expect(
    collect(streamPerplexity({ apiKey: "bad", model: "fast", prompt: "Hi" })),
  ).rejects.toThrow("Invalid API key");
});

test("rejects with the status when the error body is not JSON", async () => {
  vi.stubGlobal(
    "fetch",
    vi
      .fn()
      .mockResolvedValue(new Response("upstream down", { status: 502, statusText: "Bad Gateway" })),
  );

  await expect(
    collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" })),
  ).rejects.toThrow("502 Bad Gateway: upstream down");
});
