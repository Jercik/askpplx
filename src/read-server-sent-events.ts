export async function* readServerSentEvents(
  body: ReadableStream<Uint8Array>,
): AsyncGenerator<string> {
  const decoder = new TextDecoder();
  let buffered = "";
  for await (const bytes of body) {
    buffered += decoder.decode(bytes, { stream: true });
    const events = buffered.split(/\r?\n\r?\n/u);
    buffered = events.pop() ?? "";
    for (const event of events) {
      yield* dataOf(event);
    }
  }
  yield* dataOf(buffered + decoder.decode());
}

function* dataOf(event: string): Generator<string> {
  const lines = event
    .split(/\r?\n/u)
    .filter((line) => line.startsWith("data:"))
    .map((line) => line.slice("data:".length).replace(/^ /u, ""));
  if (lines.length > 0) {
    yield lines.join("\n");
  }
}
