export async function* normalizeLineEndings(chunks: AsyncIterable<string>): AsyncGenerator<string> {
  let previousEndedWithCR = false;
  for await (const chunk of chunks) {
    if (chunk.length === 0) {
      continue;
    }
    const text = previousEndedWithCR && chunk.startsWith("\n") ? chunk.slice(1) : chunk;
    previousEndedWithCR = chunk.endsWith("\r");
    yield text.replaceAll(/\r\n?/gu, "\n");
  }
}
