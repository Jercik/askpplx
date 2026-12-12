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

interface TrackedText {
  chunks: { order: number; text: string }[];
  deltasEnded: boolean;
}

interface Message {
  linked: boolean;
  contents: Map<number, TrackedText>;
}

function messageFor<Key>(messages: Map<Key, Message>, key: Key): Message {
  let message = messages.get(key);
  if (!message) {
    message = { linked: false, contents: new Map() };
    messages.set(key, message);
  }
  return message;
}

function needsLink(update: Update, message: Message, candidates: MapIterator<Message>): boolean {
  if (message.linked || !update.text) {
    return false;
  }
  const possibleMatches = candidates
    .filter((other) => !other.linked)
    .map((other) => other.contents.get(update.contentIndex))
    .filter((state) => state !== undefined);
  if (update.type === "snapshot") {
    return possibleMatches.some((state) => state.chunks.length > 0);
  }
  const alreadyClosed = message.contents.get(update.contentIndex)?.deltasEnded;
  return !alreadyClosed && possibleMatches.some((state) => state.deltasEnded);
}

function emittedText(state: TrackedText): string {
  return state.chunks
    .toSorted((a, b) => a.order - b.order)
    .map((chunk) => chunk.text)
    .join("");
}

export async function* trackText(events: AsyncIterable<TextEvent>): AsyncGenerator<PerplexityPart> {
  const byId = new Map<string, Message>();
  const byIndex = new Map<number, Message>();
  const anonymous: Message = { linked: false, contents: new Map() };
  const pending: (Reasoning | (Location & Update))[] = [];
  let chunkCount = 0;

  function link({ itemId, outputIndex }: Location): void {
    if (typeof itemId !== "string" || typeof outputIndex !== "number") {
      return;
    }
    const indexed = byIndex.get(outputIndex);
    if (indexed?.linked) {
      return;
    }
    const message = messageFor(byId, itemId);
    if (indexed) {
      for (const [contentIndex, state] of indexed.contents) {
        const existing = message.contents.get(contentIndex);
        if (existing) {
          state.chunks = state.chunks.concat(existing.chunks);
          state.deltasEnded ||= existing.deltasEnded;
        }
        message.contents.set(contentIndex, state);
      }
    }
    message.linked = true;
    byIndex.set(outputIndex, message);
  }

  function readyMessage(update: Location & Update, final: boolean): Message | undefined {
    if (typeof update.itemId === "string") {
      const message = messageFor(byId, update.itemId);
      return !final && needsLink(update, message, byIndex.values()) ? undefined : message;
    }
    if (typeof update.outputIndex === "number") {
      const message = messageFor(byIndex, update.outputIndex);
      return !final && needsLink(update, message, byId.values()) ? undefined : message;
    }
    return anonymous;
  }

  function* drain(final: boolean): Generator<PerplexityPart> {
    let ready = 0;
    for (const update of pending) {
      if (update.type !== "delta" && update.type !== "snapshot") {
        ready += 1;
        yield update;
        continue;
      }
      const message = readyMessage(update, final);
      if (!message) {
        break;
      }
      ready += 1;
      const state = message.contents.get(update.contentIndex) ?? { chunks: [], deltasEnded: false };
      message.contents.set(update.contentIndex, state);
      let chunk: string | undefined;
      if (update.type === "delta") {
        if (!state.deltasEnded) {
          chunk = update.text;
        }
      } else {
        state.deltasEnded = true;
        const emitted = emittedText(state);
        if (update.text?.startsWith(emitted)) {
          chunk = update.text.slice(emitted.length);
        }
      }
      if (chunk) {
        state.chunks.push({ order: chunkCount, text: chunk });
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
