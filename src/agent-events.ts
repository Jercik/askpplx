import { z } from "zod";

import type { OutputItem, Usage } from "./agent-event-schema.js";
import {
  eventSchema,
  fetchResultsItemSchema,
  messageItemSchema,
  searchResultsItemSchema,
} from "./agent-event-schema.js";
import type { PerplexityPart } from "./perplexity-result.js";
import { createSourceCollector } from "./source-collector.js";
import { createTextTracker, type TextLocation } from "./text-tracker.js";
import {
  convertProviderMetadata,
  convertUsage,
  fetchedPageSource,
  searchResultSource,
} from "./perplexity-result.js";

function parseOrThrow<Schema extends z.ZodType>(schema: Schema, value: unknown): z.infer<Schema> {
  const parsed = schema.safeParse(value);
  if (!parsed.success) {
    throw new Error(`Unexpected event from the Perplexity API: ${z.prettifyError(parsed.error)}`);
  }
  return parsed.data;
}

function* textPart(text: string | undefined): Generator<PerplexityPart> {
  if (text !== undefined) {
    yield { type: "text-delta", text };
  }
}

function locationOf(event: {
  item_id?: string | null;
  output_index?: number | null;
  content_index?: number | null;
}): TextLocation {
  return {
    itemId: event.item_id,
    outputIndex: event.output_index,
    contentIndex: event.content_index,
  };
}

export async function* interpretAgentEvents(
  events: AsyncIterable<unknown>,
): AsyncGenerator<PerplexityPart> {
  const texts = createTextTracker();
  const sources = createSourceCollector();
  const searchQueries: string[] = [];
  let activeReasoning = false;
  let usage: Usage | null | undefined;
  let completed = false;
  let incompleteReason: string | undefined;

  function collectQueries(queries?: string[] | null): void {
    for (const query of queries ?? []) {
      if (!searchQueries.includes(query)) {
        searchQueries.push(query);
      }
    }
  }

  function* finishItem(item: OutputItem, outputIndex?: number | null): Generator<PerplexityPart> {
    if (item.type === "message") {
      const message = parseOrThrow(messageItemSchema, item);
      for (const [contentIndex, part] of (message.content ?? []).entries()) {
        if (part.type === "output_text") {
          yield* textPart(texts.finish({ itemId: item.id, outputIndex, contentIndex }, part.text));
        }
        for (const annotation of part.annotations ?? []) {
          if (annotation.url !== undefined) {
            sources.add({
              type: "source",
              sourceType: "url",
              id: annotation.url,
              url: annotation.url,
              title: annotation.title,
            });
          }
        }
      }
    }
    if (item.type === "search_results") {
      const searchResults = parseOrThrow(searchResultsItemSchema, item);
      collectQueries(searchResults.queries);
      for (const result of searchResults.results ?? []) {
        sources.add(searchResultSource(result));
      }
    }
    if (item.type === "fetch_url_results") {
      for (const page of parseOrThrow(fetchResultsItemSchema, item).contents ?? []) {
        sources.add(fetchedPageSource(page));
      }
    }
  }

  function* thought(text?: string | null): Generator<PerplexityPart> {
    if (activeReasoning && text) {
      yield { type: "reasoning-delta", text };
    }
  }

  for await (const raw of events) {
    const event = parseOrThrow(eventSchema, raw);

    switch (event.type) {
      case "response.output_text.delta": {
        if (event.delta) {
          yield* textPart(texts.delta(locationOf(event), event.delta));
        }
        break;
      }
      case "response.output_text.done": {
        yield* textPart(texts.finish(locationOf(event), event.text));
        break;
      }
      case "response.reasoning.started": {
        if (activeReasoning) {
          yield { type: "reasoning-end" };
        }
        activeReasoning = true;
        yield { type: "reasoning-start" };
        yield* thought(event.thought);
        break;
      }
      case "response.reasoning.search_queries": {
        yield* thought(event.thought);
        collectQueries(event.queries);
        break;
      }
      case "response.reasoning.fetch_url_queries": {
        yield* thought(event.thought);
        break;
      }
      case "response.reasoning.search_results": {
        yield* thought(event.thought);
        for (const result of event.results ?? []) {
          sources.add(searchResultSource(result));
        }
        break;
      }
      case "response.reasoning.fetch_url_results": {
        yield* thought(event.thought);
        for (const page of event.contents ?? []) {
          sources.add(fetchedPageSource(page));
        }
        break;
      }
      case "response.reasoning.stopped": {
        yield* thought(event.thought);
        if (activeReasoning) {
          activeReasoning = false;
          yield { type: "reasoning-end" };
        }
        break;
      }
      case "response.output_item.done": {
        if (event.item) {
          yield* finishItem(event.item, event.output_index);
        }
        break;
      }
      case "response.completed":
      case "response.incomplete": {
        for (const [outputIndex, item] of (event.response?.output ?? []).entries()) {
          yield* finishItem(item, outputIndex);
        }
        usage = event.response?.usage;
        if (event.type === "response.incomplete") {
          incompleteReason = event.response?.incomplete_details?.reason ?? "unknown reason";
        }
        completed = true;
        break;
      }
      case "response.failed": {
        throw new Error(event.error?.message ?? "Perplexity response failed");
      }
    }
  }

  if (!completed) {
    throw new Error("The Perplexity API ended the response before it completed");
  }
  if (activeReasoning) {
    yield { type: "reasoning-end" };
  }
  yield {
    type: "finish",
    result: {
      sources: sources.list(),
      usage: convertUsage(usage),
      providerMetadata: convertProviderMetadata(usage, searchQueries),
      ...(incompleteReason === undefined ? {} : { incompleteReason }),
    },
  };
}
