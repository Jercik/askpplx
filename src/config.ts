import { mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import path from "node:path";

import envPaths from "env-paths";
import { z } from "zod";

const configFileMode = 0o600;

const configSchema = z.looseObject({ perplexityApiKey: z.string().optional() });
type Config = z.infer<typeof configSchema>;

export function getConfigPath(): string {
  return path.join(envPaths("askpplx", { suffix: "" }).config, "config.json");
}

function readConfig(): Config {
  const configPath = getConfigPath();
  let text: string;
  try {
    text = readFileSync(configPath, "utf8");
  } catch (error) {
    if (error instanceof Error && "code" in error && error.code === "ENOENT") {
      return {};
    }
    throw error;
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch {
    throw new Error(`The config file ${configPath} is not valid JSON.`);
  }
  const result = configSchema.safeParse(parsed);
  if (!result.success) {
    throw new Error(`The config file ${configPath} is invalid: ${z.prettifyError(result.error)}`);
  }
  return result.data;
}

function writeConfig(config: Config): void {
  const configPath = getConfigPath();
  mkdirSync(path.dirname(configPath), { recursive: true });
  const temporaryPath = `${configPath}.${String(process.pid)}.tmp`;
  writeFileSync(temporaryPath, JSON.stringify(config, undefined, "\t"), { mode: configFileMode });
  renameSync(temporaryPath, configPath);
}

/**
 * Get API key: env var takes precedence over stored config.
 * Note: An empty PERPLEXITY_API_KEY="" explicitly disables stored config.
 */
export function getPerplexityApiKey(): string | undefined {
  return process.env.PERPLEXITY_API_KEY ?? getStoredPerplexityApiKey();
}

export function getStoredPerplexityApiKey(): string | undefined {
  return readConfig().perplexityApiKey;
}

/** Store API key in persistent config. */
export function setPerplexityApiKey(apiKey: string): void {
  writeConfig({ ...readConfig(), perplexityApiKey: apiKey });
}

/** Remove stored API key from config. */
export function clearPerplexityApiKey(): void {
  const { perplexityApiKey: _removed, ...remaining } = readConfig();
  writeConfig(remaining);
}

/**
 * Mask API key for display: shows first 4 and last 4 characters for keys longer than 16 chars.
 * For keys of length 16 or less, returns "****".
 * Returns undefined if key is undefined or empty.
 */
export function maskApiKey(key?: string): string | undefined {
  if (!key) {
    return undefined;
  }
  if (key.length <= 16) {
    return "****";
  }
  return `${key.slice(0, 4)}...${key.slice(-4)}`;
}
