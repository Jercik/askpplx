import { afterEach, expect, test, vi } from "vitest";

import type { PerplexityPart } from "./perplexity-result.js";
import { streamPerplexity } from "./ask-perplexity.js";

afterEach(() => {
  vi.unstubAllGlobals();
  vi.useRealTimers();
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

function failing(message: string): Response {
  return Response.json({ error: { message } }, { status: 503 });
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

test("yields each answer text delta as its own part", async () => {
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

test("yields text before the response has finished", async () => {
  const encoder = new TextEncoder();
  let controller: ReadableStreamDefaultController<Uint8Array> | undefined;
  const body = new ReadableStream<Uint8Array>({
    start(streamController) {
      controller = streamController;
    },
  });
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(body)));
  const send = (event: unknown) => {
    controller?.enqueue(encoder.encode(`data: ${JSON.stringify(event)}\n\n`));
  };

  const parts = streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" });
  const first = parts.next();
  send({ type: "response.output_text.delta", item_id: "m", delta: "Early" });

  await expect(first).resolves.toStrictEqual({
    done: false,
    value: { type: "text-delta", text: "Early" },
  });

  send(completed);
  controller?.close();
  await expect(parts.next()).resolves.toMatchObject({ value: { type: "finish" } });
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
      .mockResolvedValue(new Response("upstream down", { status: 400, statusText: "Bad Request" })),
  );

  await expect(
    collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" })),
  ).rejects.toThrow("400 Bad Request: upstream down");
});

test("retries a rate-limited request after the delay the API asks for", async () => {
  vi.useFakeTimers();
  const fetchMock = vi
    .fn()
    .mockResolvedValueOnce(
      new Response("slow down", { status: 429, headers: { "Retry-After": "3" } }),
    )
    .mockResolvedValueOnce(eventStream(completed));
  vi.stubGlobal("fetch", fetchMock);

  const collected = collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" }));
  await vi.advanceTimersByTimeAsync(2999);
  expect(fetchMock).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(1);

  await expect(collected).resolves.toHaveLength(1);
  expect(fetchMock).toHaveBeenCalledTimes(2);
});

test("retries a rate-limited request at the time an HTTP-date Retry-After names", async () => {
  vi.useFakeTimers();
  vi.setSystemTime(new Date("2026-01-01T00:00:00Z"));
  const fetchMock = vi
    .fn()
    .mockResolvedValueOnce(
      new Response("slow down", {
        status: 429,
        headers: { "Retry-After": "Thu, 01 Jan 2026 00:00:07 GMT" },
      }),
    )
    .mockResolvedValueOnce(eventStream(completed));
  vi.stubGlobal("fetch", fetchMock);

  const collected = collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" }));
  await vi.advanceTimersByTimeAsync(6999);
  expect(fetchMock).toHaveBeenCalledTimes(1);
  await vi.advanceTimersByTimeAsync(1);

  await expect(collected).resolves.toHaveLength(1);
  expect(fetchMock).toHaveBeenCalledTimes(2);
});

test("gives up after two retries and reports the last failure", async () => {
  vi.useFakeTimers();
  const fetchMock = vi
    .fn()
    .mockResolvedValueOnce(failing("first"))
    .mockResolvedValueOnce(failing("second"))
    .mockResolvedValueOnce(failing("third"));
  vi.stubGlobal("fetch", fetchMock);

  const collected = collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" }));

  await Promise.all([
    expect(collected).rejects.toThrow("third"),
    vi.advanceTimersByTimeAsync(1000 + 2000),
  ]);
  expect(fetchMock).toHaveBeenCalledTimes(3);
});

test("reports a rate limit at once when Retry-After asks for more than a minute", async () => {
  const fetchMock = vi
    .fn()
    .mockResolvedValue(
      Response.json(
        { error: { message: "rate limited" } },
        { status: 429, headers: { "Retry-After": "180" } },
      ),
    );
  vi.stubGlobal("fetch", fetchMock);

  await expect(
    collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" })),
  ).rejects.toThrow("rate limited");
  expect(fetchMock).toHaveBeenCalledTimes(1);
});

test("retries after a failure response whose body cannot be discarded", async () => {
  vi.useFakeTimers();
  const brokenBody = new ReadableStream<Uint8Array>({
    pull(controller) {
      controller.error(new Error("body broke"));
    },
  });
  const fetchMock = vi
    .fn()
    .mockResolvedValueOnce(new Response(brokenBody, { status: 503 }))
    .mockResolvedValueOnce(eventStream(completed));
  vi.stubGlobal("fetch", fetchMock);

  const collected = collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" }));
  await vi.advanceTimersByTimeAsync(1000);

  await expect(collected).resolves.toHaveLength(1);
  expect(fetchMock).toHaveBeenCalledTimes(2);
});

test("does not retry a request the API rejected as invalid", async () => {
  const fetchMock = vi
    .fn()
    .mockResolvedValue(Response.json({ error: { message: "Invalid API key" } }, { status: 401 }));
  vi.stubGlobal("fetch", fetchMock);

  await expect(
    collect(streamPerplexity({ apiKey: "bad", model: "fast", prompt: "Hi" })),
  ).rejects.toThrow("Invalid API key");
  expect(fetchMock).toHaveBeenCalledTimes(1);
});

test("reports the cause when the connection fails on every attempt", async () => {
  vi.useFakeTimers();
  const fetchMock = vi
    .fn()
    .mockRejectedValue(
      new TypeError("fetch failed", { cause: new Error("getaddrinfo ENOTFOUND") }),
    );
  vi.stubGlobal("fetch", fetchMock);

  const collected = collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" }));

  await Promise.all([
    expect(collected).rejects.toThrow(
      "Cannot connect to the Perplexity API: getaddrinfo ENOTFOUND",
    ),
    vi.advanceTimersByTimeAsync(1000 + 2000),
  ]);
  expect(fetchMock).toHaveBeenCalledTimes(3);
});

test("reports the cause when the connection drops while the answer streams", async () => {
  const body = new ReadableStream<Uint8Array>({
    pull(controller) {
      controller.error(new TypeError("terminated", { cause: new Error("other side closed") }));
    },
  });
  vi.stubGlobal("fetch", vi.fn().mockResolvedValue(new Response(body)));

  await expect(
    collect(streamPerplexity({ apiKey: "k", model: "fast", prompt: "Hi" })),
  ).rejects.toThrow("The connection to the Perplexity API failed: other side closed");
});

test("keeps the status and body when an error body has no recognized message", async () => {
  vi.stubGlobal(
    "fetch",
    vi
      .fn()
      .mockResolvedValue(
        Response.json(
          { detail: { message: "bad model" } },
          { status: 400, statusText: "Bad Request" },
        ),
      ),
  );

  await expect(
    collect(streamPerplexity({ apiKey: "k", model: "nope", prompt: "Hi" })),
  ).rejects.toThrow('400 Bad Request: {"detail":{"message":"bad model"}}');
});
