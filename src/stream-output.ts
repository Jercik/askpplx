import {
  citationNumber,
  type PerplexityFinish,
  type PerplexityPart,
  type PerplexitySource,
} from "./perplexity-result.js";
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
  const lines = sources.map((source) => {
    const number = citationNumber(source);
    return number === undefined ? `- ${source.url}` : `[${String(number)}] ${source.url}`;
  });
  return `\n\nSources:\n${lines.join("\n")}`;
}

async function drainAnswer(
  parts: AsyncIterable<PerplexityPart>,
  showThinking: boolean,
  onChunk: (chunk: string) => void,
): Promise<PerplexityFinish> {
  for await (const part of parts) {
    if (part.type === "text-delta") {
      onChunk(part.text);
    } else if (part.type === "finish") {
      return part.result;
    } else if (showThinking) {
      if (part.type === "reasoning-start") {
        onChunk("<think>");
      } else if (part.type === "reasoning-delta") {
        onChunk(part.text);
      } else if (part.type === "reasoning-end") {
        onChunk("</think>");
      }
    }
  }
  throw new Error("The Perplexity stream ended without a final result");
}

export async function handleStreamingOutput(
  parts: AsyncIterable<PerplexityPart>,
  options: { showThinking: boolean },
  deps: StreamDependencies,
): Promise<PerplexityFinish> {
  const finish = await drainAnswer(parts, options.showThinking, deps.write);
  deps.write(`${formatSources(finish.sources)}\n`);
  return finish;
}

export async function collectStreamToResult(
  parts: AsyncIterable<PerplexityPart>,
  options: { showThinking: boolean },
): Promise<AskPerplexityResult> {
  let text = "";
  const finish = await drainAnswer(parts, options.showThinking, (chunk) => {
    text += chunk;
  });
  return { text, ...finish };
}
