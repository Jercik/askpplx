import type { PerplexityPart } from "./perplexity-result.js";

type Reasoning = Extract<PerplexityPart, { type: `reasoning-${string}` }>;

interface Location {
  itemId: string | null | undefined;
  outputIndex: number | null | undefined;
}

type Update =
  | { type: "delta"; contentIndex: number; text: string }
  | { type: "snapshot"; contentIndex: number; text: string | null | undefined };

export interface TextItem extends Location {
  updates: Update[];
}

export type TextEvent = Reasoning | { type: "text" | "complete"; items: TextItem[] };

type MessageKey = string | number | undefined;

interface TrackedText {
  chunks: { order: number; text: string }[];
  deltasEnded: boolean;
}

function emittedText(state: TrackedText | undefined): string {
  return (state?.chunks ?? [])
    .toSorted((a, b) => a.order - b.order)
    .map((chunk) => chunk.text)
    .join("");
}

export async function* trackText(events: AsyncIterable<TextEvent>): AsyncGenerator<PerplexityPart> {
  const byContent = new Map<number, Map<MessageKey, TrackedText>>();
  const itemIds = new Map<number, string>();
  const pending: (Reasoning | (Location & Update))[] = [];
  let chunkCount = 0;

  function link({ itemId, outputIndex }: Location): void {
    if (typeof itemId !== "string" || typeof outputIndex !== "number" || itemIds.has(outputIndex)) {
      return;
    }
    itemIds.set(outputIndex, itemId);
    for (const texts of byContent.values()) {
      const indexed = texts.get(outputIndex);
      if (!indexed) {
        continue;
      }
      texts.delete(outputIndex);
      const existing = texts.get(itemId);
      if (existing) {
        indexed.chunks = indexed.chunks.concat(existing.chunks);
        indexed.deltasEnded ||= existing.deltasEnded;
      }
      texts.set(itemId, indexed);
    }
  }

  function* drain(final: boolean): Generator<PerplexityPart> {
    let ready = 0;
    for (const update of pending) {
      if (update.type !== "delta" && update.type !== "snapshot") {
        ready += 1;
        yield update;
        continue;
      }
      const { itemId, outputIndex, contentIndex } = update;
      const key =
        itemId ??
        (typeof outputIndex === "number" ? (itemIds.get(outputIndex) ?? outputIndex) : undefined);
      const texts = byContent.get(contentIndex) ?? new Map<MessageKey, TrackedText>();
      if (
        !final &&
        update.type === "snapshot" &&
        typeof key === "string" &&
        !itemIds.values().some((id) => id === key) &&
        texts.keys().some((id) => typeof id === "number")
      ) {
        break;
      }
      ready += 1;
      const state = texts.get(key);
      let chunk: string | undefined;
      if (update.type === "delta") {
        if (!state?.deltasEnded) {
          chunk = update.text;
        }
      } else {
        const emitted = emittedText(state);
        if (update.text?.startsWith(emitted)) {
          chunk = update.text.slice(emitted.length);
        }
      }
      if (!state && !chunk) {
        continue;
      }
      const current = state ?? { chunks: [], deltasEnded: false };
      byContent.set(contentIndex, texts);
      texts.set(key, current);
      if (update.type === "snapshot") {
        current.deltasEnded = true;
      }
      if (chunk) {
        current.chunks.push({ order: chunkCount, text: chunk });
        chunkCount += 1;
        yield { type: "text-delta", text: chunk };
      }
    }
    pending.splice(0, ready);
  }

  try {
    for await (const event of events) {
      if ("items" in event) {
        for (const item of event.items) {
          link(item);
          for (const update of item.updates) {
            pending.push({ itemId: item.itemId, outputIndex: item.outputIndex, ...update });
          }
        }
      } else {
        pending.push(event);
      }
      yield* drain(event.type === "complete");
    }
  } catch (error) {
    yield* drain(true);
    throw error;
  }
  yield* drain(true);
}
