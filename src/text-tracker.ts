export interface TextLocation {
  itemId?: string | null;
  outputIndex?: number | null;
  contentIndex?: number | null;
}

interface TrackedText {
  chunks: { order: number; text: string }[];
  ended: boolean;
}

function emittedText(state: TrackedText | undefined): string {
  return (state?.chunks ?? [])
    .toSorted((a, b) => a.order - b.order)
    .map((chunk) => chunk.text)
    .join("");
}

export function createTextTracker() {
  const texts = new Map<string, TrackedText>();
  let chunkCount = 0;
  const itemIdsByOutputIndex = new Map<number, string>();

  function rememberItemId({ itemId, outputIndex }: TextLocation): void {
    if (
      itemId === undefined ||
      itemId === null ||
      outputIndex === undefined ||
      outputIndex === null ||
      itemIdsByOutputIndex.has(outputIndex)
    ) {
      return;
    }
    itemIdsByOutputIndex.set(outputIndex, itemId);
    const indexKey = String(outputIndex);
    const moved = [...texts].filter(([key]) => key === indexKey || key.startsWith(`${indexKey}:`));
    for (const [key, state] of moved) {
      texts.delete(key);
      const target = itemId + key.slice(indexKey.length);
      const existing = texts.get(target);
      texts.set(
        target,
        existing
          ? {
              chunks: [...state.chunks, ...existing.chunks],
              ended: state.ended || existing.ended,
            }
          : state,
      );
    }
  }

  function resolveId({ itemId, outputIndex, contentIndex }: TextLocation): string {
    const knownItemId =
      outputIndex === undefined || outputIndex === null
        ? undefined
        : itemIdsByOutputIndex.get(outputIndex);
    const id = itemId ?? knownItemId ?? String(outputIndex ?? "text");
    return contentIndex === undefined || contentIndex === null || contentIndex === 0
      ? id
      : `${id}:${String(contentIndex)}`;
  }

  function idOf(location: TextLocation): string {
    rememberItemId(location);
    return resolveId(location);
  }

  function append(id: string, delta: string): string | undefined {
    let state = texts.get(id);
    if (state?.ended) {
      return undefined;
    }
    if (!state) {
      state = { chunks: [], ended: false };
      texts.set(id, state);
    }
    state.chunks.push({ order: chunkCount, text: delta });
    chunkCount += 1;
    return delta;
  }

  return {
    delta(location: TextLocation, delta: string): string | undefined {
      return append(idOf(location), delta);
    },

    finish(location: TextLocation, text?: string | null): string | undefined {
      const id = idOf(location);
      const state = texts.get(id);
      if (state?.ended) {
        return undefined;
      }
      const emitted = emittedText(state);
      const missing =
        text && text.startsWith(emitted) && text.length > emitted.length
          ? append(id, text.slice(emitted.length))
          : undefined;
      const finalState = texts.get(id);
      if (finalState) {
        finalState.ended = true;
      }
      return missing;
    },
  };
}
