export async function* readServerSentEvents(
  body: ReadableStream<Uint8Array>,
): AsyncGenerator<string> {
  const decoder = new TextDecoder();
  let buffered = "";
  let previousEndedWithCR = false;
  for await (const bytes of body) {
    const chunk = decoder.decode(bytes, { stream: true });
    if (chunk.length === 0) {
      continue;
    }
    const text = previousEndedWithCR && chunk.startsWith("\n") ? chunk.slice(1) : chunk;
    previousEndedWithCR = chunk.endsWith("\r");
    buffered += text.replaceAll(/\r\n?/gu, "\n");
    const events = buffered.split("\n\n");
    buffered = events.pop() ?? "";
    for (const event of events) {
      yield* dataOf(event);
    }
  }
  yield* dataOf(buffered + decoder.decode());
}

function* dataOf(event: string): Generator<string> {
  const lines = event
    .split("\n")
    .filter((line) => line.startsWith("data:"))
    .map((line) => line.slice("data:".length).replace(/^ /u, ""));
  if (lines.length > 0) {
    yield lines.join("\n");
  }
}
