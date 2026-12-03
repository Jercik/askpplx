import { expect, test } from "vitest";

import { normalizeLineEndings } from "./normalize-line-endings.js";

async function* chunksOf(...chunks: string[]): AsyncGenerator<string> {
  yield* chunks;
}

test.each([
  { name: "keeps LF line endings", chunks: ["a\nb\n"], expected: ["a\nb\n"] },
  { name: "turns CR and CRLF into LF", chunks: ["a\r\rb\r\nc"], expected: ["a\n\nb\nc"] },
  {
    name: "ends the line at a chunk-final CR before the next chunk arrives",
    chunks: ["a\r", "b"],
    expected: ["a\n", "b"],
  },
  {
    name: "keeps a CR that follows a chunk-final CR as a second line ending",
    chunks: ["a\r", "\rb"],
    expected: ["a\n", "\nb"],
  },
  { name: "joins a CRLF split across chunks", chunks: ["a\r", "\nb"], expected: ["a\n", "b"] },
  {
    name: "joins a CRLF split by an empty chunk",
    chunks: ["a\r", "", "\nb"],
    expected: ["a\n", "b"],
  },
])("$name", async ({ chunks, expected }) => {
  await expect(Array.fromAsync(normalizeLineEndings(chunksOf(...chunks)))).resolves.toStrictEqual(
    expected,
  );
});
