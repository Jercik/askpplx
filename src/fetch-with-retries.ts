import { describeCause } from "./describe-cause.js";

const maxRetries = 2;
const baseDelayMs = 1000;
const maxRetryAfterSeconds = 60;

function isRetryable(status: number): boolean {
  return status === 408 || status === 409 || status === 429 || status >= 500;
}

function retryAfterSeconds(response: Response): number {
  const header = response.headers.get("retry-after");
  if (header === null) {
    return Number.NaN;
  }
  const seconds = Number(header);
  if (Number.isFinite(seconds)) {
    return seconds;
  }
  return (Date.parse(header) - Date.now()) / 1000;
}

function backoffMs(attempt: number): number {
  return baseDelayMs * 2 ** attempt;
}

async function delay(milliseconds: number): Promise<void> {
  await new Promise((resolve) => {
    setTimeout(resolve, milliseconds);
  });
}

export async function fetchWithRetries(url: string, init: RequestInit): Promise<Response> {
  for (let attempt = 0; ; attempt += 1) {
    const hasRetriesLeft = attempt < maxRetries;
    let response: Response;
    try {
      response = await fetch(url, init);
    } catch (error) {
      if (!hasRetriesLeft) {
        throw new Error(`Cannot connect to the Perplexity API: ${describeCause(error)}`, {
          cause: error,
        });
      }
      await delay(backoffMs(attempt));
      continue;
    }

    if (response.ok || !hasRetriesLeft || !isRetryable(response.status)) {
      return response;
    }
    const retryAfter = retryAfterSeconds(response);
    if (retryAfter > maxRetryAfterSeconds) {
      return response;
    }
    await response.body?.cancel().catch(() => undefined);
    await delay(Number.isFinite(retryAfter) ? Math.max(retryAfter, 0) * 1000 : backoffMs(attempt));
  }
}
