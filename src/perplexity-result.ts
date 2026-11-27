import type { FetchedPage, SearchResult, Usage } from "./agent-event-schema.js";

interface PerplexitySourceMetadata {
  resultId?: number | null;
  snippet?: string | null;
  date?: string | null;
  lastUpdated?: string | null;
  source?: string | null;
}

export interface PerplexitySource {
  type: "source";
  sourceType: "url";
  id: string;
  url: string;
  title?: string;
  providerMetadata?: { perplexity: PerplexitySourceMetadata };
}

export interface PerplexityUsage {
  inputTokens?: number;
  inputTokenDetails: {
    noCacheTokens?: number;
    cacheReadTokens?: number;
    cacheWriteTokens?: number;
  };
  outputTokens?: number;
  outputTokenDetails: { textTokens?: number; reasoningTokens?: number };
  totalTokens?: number;
}

export interface PerplexityProviderMetadata {
  perplexity: {
    usage: { citationTokens: number | null; numSearchQueries: number | null };
    images: unknown[] | null;
    searchQueries: string[] | null;
    cost: Record<string, unknown> | null;
    toolCalls: Record<string, { invocation: number | null }> | null;
  };
}

export interface PerplexityFinish {
  sources: PerplexitySource[];
  usage: PerplexityUsage;
  providerMetadata: PerplexityProviderMetadata;
  incompleteReason?: string;
}

export type PerplexityPart =
  | { type: "text-delta"; text: string }
  | { type: "reasoning-start" }
  | { type: "reasoning-delta"; text: string }
  | { type: "reasoning-end" }
  | { type: "finish"; result: PerplexityFinish };

export function citationNumber(source: PerplexitySource): number | undefined {
  const resultId = source.providerMetadata?.perplexity.resultId;
  return typeof resultId === "number" ? resultId : undefined;
}

export function searchResultSource(result: SearchResult): PerplexitySource {
  return {
    type: "source",
    sourceType: "url",
    id: result.id === undefined ? result.url : String(result.id),
    url: result.url,
    title: result.title,
    providerMetadata: {
      perplexity: {
        resultId: result.id ?? null,
        snippet: result.snippet ?? null,
        date: result.date ?? null,
        lastUpdated: result.last_updated ?? null,
        source: result.source ?? null,
      },
    },
  };
}

export function fetchedPageSource(page: FetchedPage): PerplexitySource {
  return {
    type: "source",
    sourceType: "url",
    id: page.url,
    url: page.url,
    title: page.title,
    providerMetadata: { perplexity: { snippet: page.snippet ?? null } },
  };
}

export function convertUsage(usage: Usage | null | undefined): PerplexityUsage {
  if (!usage) {
    return { inputTokenDetails: {}, outputTokenDetails: {} };
  }
  const cacheRead =
    usage.input_tokens_details?.cache_read_input_tokens ??
    usage.input_tokens_details?.cached_tokens ??
    0;
  const cacheWrite = usage.input_tokens_details?.cache_creation_input_tokens ?? 0;
  const reasoning = usage.output_tokens_details?.reasoning_tokens ?? 0;
  return {
    inputTokens: usage.input_tokens,
    inputTokenDetails: {
      noCacheTokens: Math.max(0, usage.input_tokens - cacheRead - cacheWrite),
      cacheReadTokens: cacheRead,
      cacheWriteTokens: cacheWrite,
    },
    outputTokens: usage.output_tokens,
    outputTokenDetails: {
      textTokens: Math.max(0, usage.output_tokens - reasoning),
      reasoningTokens: reasoning,
    },
    totalTokens: usage.input_tokens + usage.output_tokens,
  };
}

export function convertProviderMetadata(
  usage: Usage | null | undefined,
  searchQueries: string[],
): PerplexityProviderMetadata {
  const toolCalls = usage?.tool_calls_details;
  const cost = usage?.cost;
  return {
    perplexity: {
      usage: {
        citationTokens: null,
        numSearchQueries: toolCalls
          ? Object.entries(toolCalls)
              .filter(([name]) => name.includes("search"))
              .reduce((total, [, details]) => total + (details.invocation ?? 0), 0)
          : null,
      },
      images: null,
      searchQueries: searchQueries.length > 0 ? searchQueries : null,
      cost: cost
        ? {
            inputTokensCost: cost.input_cost ?? null,
            outputTokensCost: cost.output_cost ?? null,
            requestCost: null,
            totalCost: cost.total_cost ?? null,
            currency: cost.currency ?? null,
            cacheCreationCost: cost.cache_creation_cost ?? null,
            cacheReadCost: cost.cache_read_cost ?? null,
            toolCallsCost: cost.tool_calls_cost ?? null,
          }
        : null,
      toolCalls: toolCalls
        ? Object.fromEntries(
            Object.entries(toolCalls).map(([name, details]) => [
              name,
              { invocation: details.invocation ?? null },
            ]),
          )
        : null,
    },
  };
}
