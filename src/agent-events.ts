import { z } from "zod";

import type { OutputItem, Usage } from "./agent-event-schema.js";
import { eventSchema } from "./agent-event-schema.js";
import type { PerplexityPart, PerplexitySource } from "./perplexity-result.js";
import {
  convertProviderMetadata,
  convertUsage,
  fetchedPageSource,
  searchResultSource,
} from "./perplexity-result.js";

function textId(itemId?: string | null, outputIndex?: number | null, contentIndex?: number | null) {
  const id = itemId ?? String(outputIndex ?? "text");
  return contentIndex === undefined || contentIndex === null || contentIndex === 0
    ? id
    : `${id}:${String(contentIndex)}`;
}

export async function* interpretAgentEvents(
  events: AsyncIterable<unknown>,
): AsyncGenerator<PerplexityPart> {
  const texts = new Map<string, { text: string; ended: boolean }>();
  const numberedSources = new Map<string, PerplexitySource>();
  const unnumberedSources = new Map<string, PerplexitySource>();
  const searchQueries: string[] = [];
  let activeReasoning = false;
  let usage: Usage | null | undefined;
  let completed = false;

  function* emitTextDelta(id: string, delta: string): Generator<PerplexityPart> {
    let state = texts.get(id);
    if (state?.ended) {
      return;
    }
    if (!state) {
      state = { text: "", ended: false };
      texts.set(id, state);
    }
    state.text += delta;
    yield { type: "text-delta", text: delta };
  }

  function* finishText(id: string, text?: string | null): Generator<PerplexityPart> {
    const state = texts.get(id);
    if (state?.ended) {
      return;
    }
    const emitted = state?.text ?? "";
    if (text && text.startsWith(emitted) && text.length > emitted.length) {
      yield* emitTextDelta(id, text.slice(emitted.length));
    }
    const finalState = texts.get(id);
    if (finalState) {
      finalState.ended = true;
    }
  }

  function addSource(source: PerplexitySource): void {
    if (numberedSources.has(source.url)) {
      return;
    }
    if (typeof source.providerMetadata?.perplexity.resultId === "number") {
      unnumberedSources.delete(source.url);
      numberedSources.set(source.url, source);
    } else if (!unnumberedSources.has(source.url)) {
      unnumberedSources.set(source.url, source);
    }
  }

  function collectQueries(queries?: string[] | null): void {
    for (const query of queries ?? []) {
      if (!searchQueries.includes(query)) {
        searchQueries.push(query);
      }
    }
  }

  function* finishItem(item: OutputItem, outputIndex?: number | null): Generator<PerplexityPart> {
    if (item.type === "message") {
      for (const [contentIndex, part] of (item.content ?? []).entries()) {
        if (part.type === "output_text") {
          yield* finishText(textId(item.id, outputIndex, contentIndex), part.text);
        }
        for (const annotation of part.annotations ?? []) {
          if (annotation.url !== undefined) {
            addSource({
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
      collectQueries(item.queries);
      for (const result of item.results ?? []) {
        addSource(searchResultSource(result));
      }
    }
    if (item.type === "fetch_url_results") {
      for (const page of item.contents ?? []) {
        addSource(fetchedPageSource(page));
      }
    }
  }

  function* thought(text?: string | null): Generator<PerplexityPart> {
    if (activeReasoning && text) {
      yield { type: "reasoning-delta", text };
    }
  }

  for await (const raw of events) {
    const parsed = eventSchema.safeParse(raw);
    if (!parsed.success) {
      throw new Error(`Unexpected event from the Perplexity API: ${z.prettifyError(parsed.error)}`);
    }
    const event = parsed.data;

    switch (event.type) {
      case "response.output_text.delta": {
        if (event.delta) {
          yield* emitTextDelta(
            textId(event.item_id, event.output_index, event.content_index),
            event.delta,
          );
        }
        break;
      }
      case "response.output_text.done": {
        yield* finishText(
          textId(event.item_id, event.output_index, event.content_index),
          event.text,
        );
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
          addSource(searchResultSource(result));
        }
        break;
      }
      case "response.reasoning.fetch_url_results": {
        yield* thought(event.thought);
        for (const page of event.contents ?? []) {
          addSource(fetchedPageSource(page));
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
    sources: [...numberedSources.values(), ...unnumberedSources.values()],
    usage: convertUsage(usage),
    providerMetadata: convertProviderMetadata(usage, searchQueries),
  };
}
