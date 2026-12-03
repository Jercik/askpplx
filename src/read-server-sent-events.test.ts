import { expect, test } from "vitest";

import { readServerSentEvents } from "./read-server-sent-events.js";

function bodyOf(...chunks: string[]): ReadableStream<Uint8Array> {
  const encoder = new TextEncoder();
  return new ReadableStream({
    start(controller) {
      for (const chunk of chunks) {
        controller.enqueue(encoder.encode(chunk));
      }
      controller.close();
    },
  });
}

async function collect(body: ReadableStream<Uint8Array>): Promise<string[]> {
  const data: string[] = [];
  for await (const item of readServerSentEvents(body)) {
    data.push(item);
  }
  return data;
}

test("yields the data of each event, ignoring other fields", async () => {
  const data = await collect(
    bodyOf('event: message\ndata: {"a":1}\n\n', ": comment\n\n", 'data: {"b":2}\r\n\r\n'),
  );

  expect(data).toStrictEqual(['{"a":1}', '{"b":2}']);
});

test("joins events split across chunks, including inside a multi-byte character", async () => {
  const encoded = new TextEncoder().encode('data: "zażółć"\n\n');
  const body = new ReadableStream<Uint8Array>({
    start(controller) {
      controller.enqueue(encoded.slice(0, 10));
      controller.enqueue(encoded.slice(10));
      controller.close();
    },
  });

  await expect(collect(body)).resolves.toStrictEqual(['"zażółć"']);
});

test("yields a final event that lacks the closing blank line", async () => {
  await expect(collect(bodyOf("data: last"))).resolves.toStrictEqual(["last"]);
});

test("joins the lines of a multi-line data field", async () => {
  await expect(collect(bodyOf("data: first\ndata: second\n\n"))).resolves.toStrictEqual([
    "first\nsecond",
  ]);
});

test("separates CR-only events and treats a CRLF split across chunks as one line ending", async () => {
  const events = await collect(bodyOf("data: first\r\rdata: sec\r", "\n", "data: ond\r\r"));
  expect(events).toStrictEqual(["first", "sec\nond"]);
});
