import { execFileSync } from "node:child_process";
import { mkdtempSync, rmSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import path from "node:path";
import { afterEach, expect, test } from "vitest";

let homeDirectory: string | undefined;

afterEach(() => {
  if (homeDirectory !== undefined) {
    rmSync(homeDirectory, { recursive: true, force: true });
    homeDirectory = undefined;
  }
});

const configModuleUrl = new URL("config.ts", import.meta.url).href;

function runWithFreshHome(script: string, env: NodeJS.ProcessEnv = {}): string {
  homeDirectory = mkdtempSync(path.join(tmpdir(), "askpplx-home-"));
  return execFileSync(process.execPath, ["--input-type=module", "-e", script], {
    encoding: "utf8",
    stdio: ["ignore", "pipe", "pipe"],
    env: {
      ...process.env,
      ...env,
      HOME: homeDirectory,
      XDG_CONFIG_HOME: path.join(homeDirectory, ".config"),
    },
  });
}

test("stores the API key in a file only its owner can read", () => {
  const configPath = runWithFreshHome(`
    process.umask(0o022);
    const { setPerplexityApiKey, getConfigPath } = await import(${JSON.stringify(configModuleUrl)});
    setPerplexityApiKey("pplx-test-key-0123456789");
    process.stdout.write(getConfigPath());
  `);

  expect(statSync(configPath).mode.toString(8)).toBe("100600");
});

test("reads the stored API key even when PERPLEXITY_API_KEY is set", () => {
  const storedKey = runWithFreshHome(
    `
    const { setPerplexityApiKey, getStoredPerplexityApiKey } = await import(${JSON.stringify(configModuleUrl)});
    setPerplexityApiKey("pplx-stored-key-0123456789");
    process.stdout.write(getStoredPerplexityApiKey());
  `,
    { PERPLEXITY_API_KEY: "pplx-env-key-0123456789" },
  );

  expect(storedKey).toBe("pplx-stored-key-0123456789");
});

test("clearing the API key leaves no stored key", () => {
  const storedKey = runWithFreshHome(`
    const { setPerplexityApiKey, clearPerplexityApiKey, getStoredPerplexityApiKey } = await import(${JSON.stringify(configModuleUrl)});
    setPerplexityApiKey("pplx-stored-key-0123456789");
    clearPerplexityApiKey();
    process.stdout.write(String(getStoredPerplexityApiKey()));
  `);

  expect(storedKey).toBe("undefined");
});

test("reports no stored key when no config file exists", () => {
  const storedKey = runWithFreshHome(`
    const { getPerplexityApiKey } = await import(${JSON.stringify(configModuleUrl)});
    process.stdout.write(String(getPerplexityApiKey()));
  `);

  expect(storedKey).toBe("undefined");
});

test("reads a key from a config file written by an earlier version", () => {
  const storedKey = runWithFreshHome(`
    import { mkdirSync, writeFileSync } from "node:fs";
    import path from "node:path";
    const { getPerplexityApiKey, getConfigPath } = await import(${JSON.stringify(configModuleUrl)});
    mkdirSync(path.dirname(getConfigPath()), { recursive: true });
    writeFileSync(getConfigPath(), '{\\n\\t"perplexityApiKey": "pplx-old-key-0123456789"\\n}');
    process.stdout.write(getPerplexityApiKey());
  `);

  expect(storedKey).toBe("pplx-old-key-0123456789");
});

test("reports a config file that is not JSON without quoting its content", () => {
  expect(() =>
    runWithFreshHome(`
      import { mkdirSync, writeFileSync } from "node:fs";
      import path from "node:path";
      const { getStoredPerplexityApiKey, getConfigPath } = await import(${JSON.stringify(configModuleUrl)});
      mkdirSync(path.dirname(getConfigPath()), { recursive: true });
      writeFileSync(getConfigPath(), "pplx-secret");
      getStoredPerplexityApiKey();
    `),
  ).toThrow(/is not valid JSON\./u);
});

test("keeps other keys in the file when storing and clearing the API key", () => {
  const stored = runWithFreshHome(`
    import { mkdirSync, readFileSync, writeFileSync } from "node:fs";
    import path from "node:path";
    const { setPerplexityApiKey, clearPerplexityApiKey, getConfigPath } = await import(${JSON.stringify(configModuleUrl)});
    mkdirSync(path.dirname(getConfigPath()), { recursive: true });
    writeFileSync(getConfigPath(), JSON.stringify({ other: 1 }));
    setPerplexityApiKey("pplx-stored-key-0123456789");
    const afterSet = readFileSync(getConfigPath(), "utf8");
    clearPerplexityApiKey();
    process.stdout.write(JSON.stringify([afterSet, readFileSync(getConfigPath(), "utf8")]));
  `);

  expect(JSON.parse(stored)).toStrictEqual([
    '{\n\t"other": 1,\n\t"perplexityApiKey": "pplx-stored-key-0123456789"\n}',
    '{\n\t"other": 1\n}',
  ]);
});

test.each([
  ["a set variable", "pplx-env-key-0123456789"],
  ["an empty variable", ""],
])("%s wins over the stored API key", (_description, envKey) => {
  const key = runWithFreshHome(
    `
    const { setPerplexityApiKey, getPerplexityApiKey } = await import(${JSON.stringify(configModuleUrl)});
    setPerplexityApiKey("pplx-stored-key-0123456789");
    process.stdout.write(getPerplexityApiKey());
  `,
    { PERPLEXITY_API_KEY: envKey },
  );

  expect(key).toBe(envKey);
});

test("falls back to the stored API key when the variable is not set", () => {
  const key = runWithFreshHome(`
    delete process.env.PERPLEXITY_API_KEY;
    const { setPerplexityApiKey, getPerplexityApiKey } = await import(${JSON.stringify(configModuleUrl)});
    setPerplexityApiKey("pplx-stored-key-0123456789");
    process.stdout.write(getPerplexityApiKey());
  `);

  expect(key).toBe("pplx-stored-key-0123456789");
});
