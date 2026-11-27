import type { AskPerplexityResult, SearchContextSize } from "./ask-perplexity.js";
import { streamPerplexity } from "./ask-perplexity.js";
import { getPerplexityApiKey } from "./config.js";
import { loadSystemPrompt } from "./load-system-prompt.js";
import { collectStreamToResult, formatSources, handleStreamingOutput } from "./stream-output.js";

export interface CliOptions {
  model: string;
  json?: boolean;
  system?: string;
  systemText?: string;
  context?: SearchContextSize;
  showThinking?: boolean;
  stream?: boolean;
}

export interface CliDependencies {
  streamPerplexity: typeof streamPerplexity;
  loadSystemPrompt: typeof loadSystemPrompt;
  getApiKey: () => string | undefined;
  write: (text: string) => void;
  warn: (text: string) => void;
}

const defaultDependencies: CliDependencies = {
  streamPerplexity,
  loadSystemPrompt,
  getApiKey: getPerplexityApiKey,
  write: (text) => {
    process.stdout.write(text);
  },
  warn: (text) => {
    process.stderr.write(text);
  },
};

interface FormatOptions {
  json: boolean;
}

export function formatResult(result: AskPerplexityResult, options: FormatOptions): string {
  if (options.json) {
    return JSON.stringify(
      {
        text: result.text,
        sources: result.sources,
        usage: result.usage,
        providerMetadata: result.providerMetadata,
        ...(result.incompleteReason === undefined
          ? {}
          : { incompleteReason: result.incompleteReason }),
      },
      undefined,
      2,
    );
  }

  return result.text.trim() + formatSources(result.sources);
}

export async function runCli(
  prompt: string,
  options: CliOptions,
  deps: CliDependencies = defaultDependencies,
): Promise<void> {
  const apiKey = deps.getApiKey();

  if (!apiKey) {
    throw new Error(
      "Perplexity API key is required\n" +
        "Set it with: export PERPLEXITY_API_KEY='your-api-key'\n" +
        "Or store it: askpplx config --set-api-key 'your-api-key'",
    );
  }

  const systemPrompt = options.systemText ?? (await deps.loadSystemPrompt(options.system));

  const parts = deps.streamPerplexity({
    apiKey,
    model: options.model,
    prompt,
    system: systemPrompt,
    searchContextSize: options.context,
  });

  const useStreaming = options.stream !== false && !options.json;

  let incompleteReason: string | undefined;
  if (useStreaming) {
    ({ incompleteReason } = await handleStreamingOutput(
      parts,
      { showThinking: options.showThinking ?? false },
      deps,
    ));
  } else {
    const result = await collectStreamToResult(parts, {
      showThinking: options.showThinking ?? false,
    });

    deps.write(`${formatResult(result, { json: options.json ?? false })}\n`);
    incompleteReason = result.incompleteReason;
  }

  if (incompleteReason !== undefined) {
    deps.warn(`Warning: the response is incomplete (${incompleteReason}).\n`);
  }
}
