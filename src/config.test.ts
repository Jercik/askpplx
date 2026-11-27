import { describe, expect, it } from "vitest";
import { getPerplexityApiKey, maskApiKey } from "./config.js";

const originalApiKey = process.env.PERPLEXITY_API_KEY;

function withCleanConfigState(run: () => void): void {
  delete process.env.PERPLEXITY_API_KEY;

  try {
    run();
  } finally {
    if (originalApiKey === undefined) {
      delete process.env.PERPLEXITY_API_KEY;
    } else {
      process.env.PERPLEXITY_API_KEY = originalApiKey;
    }
  }
}

describe("config", () => {
  describe("getPerplexityApiKey", () => {
    it("env var takes precedence over stored key", () => {
      withCleanConfigState(() => {
        process.env.PERPLEXITY_API_KEY = "env-key";

        expect(getPerplexityApiKey()).toBe("env-key");
      });
    });

    it("empty env var takes precedence (explicit override)", () => {
      withCleanConfigState(() => {
        process.env.PERPLEXITY_API_KEY = "";

        expect(getPerplexityApiKey()).toBe("");
      });
    });
  });

  describe("maskApiKey", () => {
    it("returns undefined for undefined input", () => {
      withCleanConfigState(() => {
        expect(maskApiKey()).toBeUndefined();
      });
    });

    it("returns undefined for empty string", () => {
      withCleanConfigState(() => {
        expect(maskApiKey("")).toBeUndefined();
      });
    });

    it("returns **** for short keys (16 chars or less)", () => {
      withCleanConfigState(() => {
        expect(maskApiKey("short")).toBe("****");
        expect(maskApiKey("1234567890123456")).toBe("****");
      });
    });

    it("masks long keys showing first 4 and last 4", () => {
      withCleanConfigState(() => {
        expect(maskApiKey("pplx-1234567890abcdef")).toBe("pplx...cdef");
      });
    });
  });
});
