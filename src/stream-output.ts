import type { PerplexityPart, PerplexitySource } from "./perplexity-result.js";
import type { AskPerplexityResult } from "./ask-perplexity.js";

interface StreamDependencies {
  write: (text: string) => void;
}

export function formatSources(sources: PerplexitySource[]): string {
  if (sources.length === 0) {
    return "";
  }

  // Answers cite search results as [web:<resultId>]. Fetched pages and annotations carry no
  // result id.
  const numbered: string[] = [];
  const unnumbered: string[] = [];
  for (const source of sources) {
    if (source.sourceType !== "url") {
      continue;
    }
    const resultId = source.providerMetadata?.perplexity?.resultId;
    if (typeof resultId === "number") {
      numbered.push(`[${String(resultId)}] ${source.url}`);
    } else {
      unnumbered.push(`- ${source.url}`);
    }
  }

  const lines = [...numbered, ...unnumbered];
  if (lines.length === 0) {
    return "";
  }

  return `\n\nSources:\n${lines.join("\n")}`;
}

type Finish = Extract<PerplexityPart, { type: "finish" }>;

async function* answerChunks(
  parts: AsyncIterable<PerplexityPart>,
  showThinking: boolean,
): AsyncGenerator<string, Finish> {
  for await (const part of parts) {
    if (part.type === "text-delta") {
      yield part.text;
    } else if (part.type === "finish") {
      return part;
    } else if (showThinking) {
      if (part.type === "reasoning-start") {
        yield "<think>";
      } else if (part.type === "reasoning-delta") {
        yield part.text;
      } else {
        yield "</think>";
      }
    }
  }
  throw new Error("The Perplexity stream ended without a final result");
}

export async function handleStreamingOutput(
  parts: AsyncIterable<PerplexityPart>,
  options: { showThinking: boolean },
  deps: StreamDependencies,
): Promise<void> {
  const chunks = answerChunks(parts, options.showThinking);
  let next = await chunks.next();
  while (!next.done) {
    deps.write(next.value);
    next = await chunks.next();
  }

  deps.write(`${formatSources(next.value.sources)}\n`);
}

export async function collectStreamToResult(
  parts: AsyncIterable<PerplexityPart>,
  options: { showThinking: boolean },
): Promise<AskPerplexityResult> {
  const chunks = answerChunks(parts, options.showThinking);
  let text = "";
  let next = await chunks.next();
  while (!next.done) {
    text += next.value;
    next = await chunks.next();
  }

  const { sources, usage, providerMetadata } = next.value;
  return { text, sources, usage, providerMetadata };
}
