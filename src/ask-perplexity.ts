import { z } from "zod";

import type {
  PerplexityPart,
  PerplexityProviderMetadata,
  PerplexitySource,
  PerplexityUsage,
} from "./perplexity-result.js";
import { interpretAgentEvents } from "./agent-events.js";
import { readServerSentEvents } from "./read-server-sent-events.js";

export type SearchContextSize = "low" | "medium" | "high";

interface AskPerplexityOptions {
  apiKey: string;
  model: string;
  prompt: string;
  system?: string;
  searchContextSize?: SearchContextSize;
}

export interface AskPerplexityResult {
  text: string;
  sources: PerplexitySource[];
  usage: PerplexityUsage;
  providerMetadata: PerplexityProviderMetadata;
}

const agentUrl = "https://api.perplexity.ai/v1/agent";
const presets = new Set(["fast", "low", "medium", "high", "xhigh"]);

const errorBodySchema = z.looseObject({
  error: z.union([z.string(), z.looseObject({ message: z.string().nullish() })]).optional(),
  detail: z.union([z.string(), z.array(z.looseObject({ msg: z.string() }))]).optional(),
  message: z.string().optional(),
});

async function describeFailure(response: Response): Promise<string> {
  const fallback = `${String(response.status)} ${response.statusText}`.trim();
  const text = await response.text();
  let json: unknown;
  try {
    json = JSON.parse(text);
  } catch {
    return text.trim() === "" ? fallback : `${fallback}: ${text.trim()}`;
  }
  const body = errorBodySchema.safeParse(json);
  if (!body.success) {
    return fallback;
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
  return message ?? fallback;
}

export async function* streamPerplexity(
  options: AskPerplexityOptions,
): AsyncGenerator<PerplexityPart> {
  const response = await fetch(agentUrl, {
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
    throw new Error(await describeFailure(response));
  }
  const { body } = response;
  if (!body) {
    throw new Error("The Perplexity API returned no response body");
  }

  const events = (async function* parsedEvents() {
    for await (const data of readServerSentEvents(body)) {
      if (data !== "[DONE]") {
        yield JSON.parse(data);
      }
    }
  })();
  yield* interpretAgentEvents(events);
}
