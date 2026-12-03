import { normalizeLineEndings } from "./normalize-line-endings.js";

export async function* readServerSentEvents(
  body: ReadableStream<Uint8Array>,
): AsyncGenerator<string> {
  let buffered = "";
  for await (const text of normalizeLineEndings(decodeText(body))) {
    buffered += text;
    const events = buffered.split("\n\n");
    buffered = events.pop() ?? "";
    for (const event of events) {
      yield* dataOf(event);
    }
  }
  yield* dataOf(buffered);
}

async function* decodeText(body: ReadableStream<Uint8Array>): AsyncGenerator<string> {
  const decoder = new TextDecoder();
  for await (const bytes of body) {
    yield decoder.decode(bytes, { stream: true });
  }
  yield decoder.decode();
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
