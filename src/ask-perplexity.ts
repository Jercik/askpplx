import { z } from "zod";

import type { PerplexityFinish, PerplexityPart } from "./perplexity-result.js";
import { interpretAgentEvents } from "./agent-events.js";
import { describeCause } from "./describe-cause.js";
import { fetchWithRetries } from "./fetch-with-retries.js";
import { readServerSentEvents } from "./read-server-sent-events.js";

export type SearchContextSize = "low" | "medium" | "high";

interface AskPerplexityOptions {
  apiKey: string;
  model: string;
  prompt: string;
  system?: string;
  searchContextSize?: SearchContextSize;
}

export interface AskPerplexityResult extends PerplexityFinish {
  text: string;
}

const agentUrl = "https://api.perplexity.ai/v1/agent";
export const agentPresets = ["fast", "low", "medium", "high", "xhigh"] as const;
const presets = new Set<string>(agentPresets);

const errorBodySchema = z.looseObject({
  error: z.union([z.string(), z.looseObject({ message: z.string().nullish() })]).optional(),
  detail: z.union([z.string(), z.array(z.looseObject({ msg: z.string() }))]).optional(),
  message: z.string().optional(),
});

function extractMessage(json: unknown): string | undefined {
  const body = errorBodySchema.safeParse(json);
  if (!body.success) {
    return undefined;
  }
  const { error, detail, message } = body.data;
  if (typeof error === "string") {
    return error;
  }
  if (error?.message) {
    return error.message;
  }
  if (typeof detail === "string") {
    return detail;
  }
  if (Array.isArray(detail)) {
    return detail.map((entry) => entry.msg).join(", ");
  }
  return message;
}

async function describeFailure(response: Response): Promise<string> {
  const status = `${String(response.status)} ${response.statusText}`.trim();
  const rawText = await response.text();
  const text = rawText.trim();
  let message: string | undefined;
  try {
    message = extractMessage(JSON.parse(text));
  } catch {
    message = undefined;
  }
  if (message !== undefined) {
    return message;
  }
  return text === "" ? status : `${status}: ${text}`;
}

async function* readBody(body: ReadableStream<Uint8Array>): AsyncGenerator<string> {
  try {
    yield* readServerSentEvents(body);
  } catch (error) {
    throw new Error(`The connection to the Perplexity API failed: ${describeCause(error)}`, {
      cause: error,
    });
  }
}

export async function* streamPerplexity(
  options: AskPerplexityOptions,
): AsyncGenerator<PerplexityPart> {
  const response = await fetchWithRetries(agentUrl, {
    method: "POST",
    headers: {
      "Content-Type": "application/json",
      Authorization: `Bearer ${options.apiKey}`,
    },
    body: JSON.stringify({
      ...(presets.has(options.model) ? { preset: options.model } : { model: options.model }),
      input: [
        ...(options.system === undefined
          ? []
          : [{ type: "message", role: "system", content: options.system }]),
        { type: "message", role: "user", content: options.prompt },
      ],
      tools: [
        {
          type: "web_search",
          search_context_size: options.searchContextSize ?? "high",
        },
      ],
      stream: true,
    }),
  });

  if (!response.ok) {
    const failure = await describeFailure(response);
    throw new Error(failure);
  }
  const { body } = response;
  if (!body) {
    throw new Error("The Perplexity API returned no response body");
  }

  const events = (async function* parsedEvents() {
    for await (const data of readBody(body)) {
      if (data !== "[DONE]") {
        yield JSON.parse(data);
      }
    }
  })();
  yield* interpretAgentEvents(events);
}
