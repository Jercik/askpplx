import { citationNumber, type PerplexitySource } from "./perplexity-result.js";

export function createSourceCollector() {
  const numbered = new Map<number, PerplexitySource>();
  const unnumbered = new Map<string, PerplexitySource>();

  return {
    add(source: PerplexitySource): void {
      const number = citationNumber(source);
      if (number !== undefined) {
        if (!numbered.has(number)) {
          numbered.set(number, source);
        }
      } else if (!unnumbered.has(source.url)) {
        unnumbered.set(source.url, source);
      }
    },

    list(): PerplexitySource[] {
      const numberedUrls = new Set([...numbered.values()].map((source) => source.url));
      return [
        ...numbered.values(),
        ...[...unnumbered.values()].filter((source) => !numberedUrls.has(source.url)),
      ];
    },
  };
}
