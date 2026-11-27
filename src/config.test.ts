import { describe, expect, it } from "vitest";
import { maskApiKey } from "./config.js";

describe("maskApiKey", () => {
  it("returns undefined for undefined input", () => {
    expect(maskApiKey()).toBeUndefined();
  });

  it("returns undefined for empty string", () => {
    expect(maskApiKey("")).toBeUndefined();
  });

  it("returns **** for short keys (16 chars or less)", () => {
    expect(maskApiKey("short")).toBe("****");
    expect(maskApiKey("1234567890123456")).toBe("****");
  });

  it("masks long keys showing first 4 and last 4", () => {
    expect(maskApiKey("pplx-1234567890abcdef")).toBe("pplx...cdef");
  });
});
