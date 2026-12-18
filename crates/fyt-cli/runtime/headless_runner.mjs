#!/usr/bin/env node
/**
 * Feiyutai Headless Mock Host Runner (apiVersion: 1)
 * Loads spec/contract.v1.json directly (single source of truth), enforces manifest.json
 * permissions & single-named-object signatures, and replays tests/cases.json fixtures.
 */

import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);

const toolDir = process.argv[2] ? path.resolve(process.argv[2]) : process.cwd();
const manifestPath = path.join(toolDir, 'manifest.json');
const casesPath = path.join(toolDir, 'tests', 'cases.json');

function loadContract() {
  const candidates = [
    process.env.FEIYUTAI_CONTRACT_PATH,
    path.resolve(__dirname, '../../../spec/contract.v1.json'),
  ].filter(Boolean);

  for (const p of candidates) {
    if (fs.existsSync(p)) {
      return JSON.parse(fs.readFileSync(p, 'utf8'));
    }
  }
  throw new Error(
    'Unable to locate spec/contract.v1.json. Set FEIYUTAI_CONTRACT_PATH or run from repository.'
  );
}

function createFeiyuError(code, message, hint, context = undefined) {
  const err = new Error(message);
  err.code = code;
  err.hint = hint;
  if (context !== undefined) err.context = context;
  return err;
}

function hasSuspiciousRawEncoding(raw) {
  if (typeof raw !== 'string') return true;
  const lower = raw.toLowerCase();
  return (
    lower.includes('\\') ||
    lower.includes('%2e') ||
    lower.includes('%2f') ||
    lower.includes('%5c') ||
    lower.includes('/../') ||
    lower.endsWith('/..') ||
    lower.includes('/./')
  );
}

function effectivePort(u) {
  if (u.port) return u.port;
  return u.protocol === 'https:' ? '443' : u.protocol === 'http:' ? '80' : '';
}

function urlMatchesPattern(urlStr, pattern) {
  if (hasSuspiciousRawEncoding(urlStr) || hasSuspiciousRawEncoding(pattern)) {
    return false;
  }

  let parsedUrl;
  try {
    parsedUrl = new URL(urlStr);
  } catch {
    return false;
  }
  if (parsedUrl.protocol !== 'https:' && parsedUrl.protocol !== 'http:') return false;
  if (parsedUrl.username || parsedUrl.password) return false;

  const isWildcard = pattern.endsWith('*');
  const patBase = isWildcard ? pattern.slice(0, -1) : pattern;
  if (patBase.includes('*')) return false;

  let parsedPat;
  try {
    parsedPat = new URL(patBase);
  } catch {
    return false;
  }
  if (parsedPat.protocol !== 'https:' && parsedPat.protocol !== 'http:') return false;
  if (parsedPat.username || parsedPat.password) return false;

  if (parsedUrl.protocol !== parsedPat.protocol) return false;
  if (parsedUrl.hostname.toLowerCase() !== parsedPat.hostname.toLowerCase()) return false;
  if (effectivePort(parsedUrl) !== effectivePort(parsedPat)) return false;

  if (isWildcard) {
    return parsedUrl.pathname.startsWith(parsedPat.pathname);
  }
  return parsedUrl.pathname === parsedPat.pathname && parsedUrl.search === parsedPat.search;
}

function assertSingleNamedObjectArgs(mod, method, rawArgs) {
  if (rawArgs.length > 1) {
    throw createFeiyuError(
      'INVALID_ARGUMENT',
      `FeiyuHost.${mod}.${method} expects a single named parameter object, got ${rawArgs.length} arguments`,
      'Pass a single plain object parameter, e.g. FeiyuHost.ocr.recognize({ image }).'
    );
  }
  if (rawArgs.length === 1 && rawArgs[0] !== undefined) {
    const arg = rawArgs[0];
    if (arg === null || typeof arg !== 'object' || Array.isArray(arg)) {
      throw createFeiyuError(
        'INVALID_ARGUMENT',
        `FeiyuHost.${mod}.${method} parameter must be a plain object`,
        'Check feiyutai-skill/reference/feiyu.d.ts for the required parameter object shape.'
      );
    }
  }
}

function checkPermission(manifest, methodSpec, mod, method, params) {
  const perms = new Set(manifest.permissions || []);
  const declaredPerm = methodSpec.permission;

  if (declaredPerm && !declaredPerm.includes('<')) {
    if (!perms.has(declaredPerm)) {
      throw createFeiyuError(
        'PERMISSION_DENIED',
        `Missing permission '${declaredPerm}' for FeiyuHost.${mod}.${method}`,
        `Add '${declaredPerm}' to manifest.json permissions or run \`fyt check --fix\`.`
      );
    }
  }

  if (mod === 'http' && method === 'request') {
    const url = params?.url;
    const allowed = [...perms].some(
      (p) => p.startsWith('http:request:') && urlMatchesPattern(url, p.slice('http:request:'.length))
    );
    if (!allowed) {
      throw createFeiyuError(
        'URL_NOT_ALLOWED',
        `URL '${url}' is not covered by manifest http:request permissions`,
        'Add matching http:request:<urlPrefix> permission to manifest.json.'
      );
    }
    const serialized = JSON.stringify(params || {});
    for (const match of serialized.matchAll(/\{\{secret:([a-zA-Z0-9_-]+)\}\}/g)) {
      const secretPerm = `secret:use:${match[1]}`;
      if (!perms.has(secretPerm)) {
        throw createFeiyuError(
          'PERMISSION_DENIED',
          `Missing permission '${secretPerm}' for secret template`,
          `Add '${secretPerm}' to manifest.json permissions.`
        );
      }
    }
  }

  if (mod === 'browser') {
    const urlPattern = params?.urlPattern;
    const sampleUrl = typeof urlPattern === 'string' && urlPattern.endsWith('*')
      ? urlPattern.slice(0, -1)
      : urlPattern;
    const allowed = [...perms].some(
      (p) =>
        p.startsWith('browser:interact:') &&
        (p.slice('browser:interact:'.length) === urlPattern ||
          urlMatchesPattern(sampleUrl, p.slice('browser:interact:'.length)))
    );
    if (!allowed) {
      throw createFeiyuError(
        'URL_NOT_ALLOWED',
        `Browser urlPattern '${urlPattern}' is not covered by manifest browser:interact permissions`,
        'Add matching browser:interact:<urlPattern> permission to manifest.json.'
      );
    }
  }

  if (mod === 'mcp' && method === 'call') {
    const server = params?.server;
    const required = `mcp:call:${server}`;
    if (!server || !perms.has(required)) {
      throw createFeiyuError(
        'PERMISSION_DENIED',
        `Missing permission '${required}' for FeiyuHost.mcp.call`,
        `Add '${required}' to manifest.json permissions.`
      );
    }
  }
}

function loadFixtureValue(toolDirPath, value) {
  if (typeof value === 'string' && value.startsWith('@fixture:')) {
    const rel = value.slice('@fixture:'.length);
    const full = path.join(toolDirPath, 'tests', 'fixtures', rel);
    return JSON.parse(fs.readFileSync(full, 'utf8'));
  }
  return value;
}

function buildMockHost(contract, manifest, rawFixtures, toolDirPath) {
  const calls = [];
  const kv = new Map();
  const queues = new Map();

  for (const [k, v] of Object.entries(rawFixtures || {})) {
    const resolved = loadFixtureValue(toolDirPath, v);
    queues.set(k, Array.isArray(resolved) ? [...resolved] : [resolved]);
  }

  const invoke = async (mod, methodSpec, rawArgs) => {
    const method = methodSpec.name;
    assertSingleNamedObjectArgs(mod, method, rawArgs);
    const params = rawArgs[0] ?? {};
    checkPermission(manifest, methodSpec, mod, method, params);
    calls.push({ api: `${mod}.${method}`, params });

    if (mod === 'storage') {
      if (method === 'get') return { value: kv.has(params.key) ? kv.get(params.key) : null };
      if (method === 'set') {
        kv.set(params.key, params.value);
        return undefined;
      }
      if (method === 'remove') {
        kv.delete(params.key);
        return undefined;
      }
      if (method === 'listKeys') {
        const prefix = params.prefix || '';
        return { keys: [...kv.keys()].filter((k) => k.startsWith(prefix)) };
      }
    }

    const apiKey = `${mod}.${method}`;
    const q = queues.get(apiKey);
    if (q && q.length > 0) {
      const next = q.length > 1 ? q.shift() : q[0];
      if (next && typeof next === 'object' && next.__throw) {
        throw createFeiyuError(
          next.__throw.code || 'HOST_INTERNAL_ERROR',
          next.__throw.message || 'Simulated error',
          next.__throw.hint || '',
          next.__throw.context
        );
      }
      return next;
    }

    if (mod === 'ui') {
      if (method === 'confirm') return { confirmed: true };
      return undefined;
    }
    if (mod === 'clipboard' && method === 'write') return undefined;
    if (mod === 'sys' && method === 'notify') return undefined;

    throw createFeiyuError(
      'HOST_INTERNAL_ERROR',
      `No fixture provided for FeiyuHost.${apiKey}`,
      `Add a "${apiKey}" entry under "fixtures" in tests/cases.json.`
    );
  };

  const host = {};
  for (const modSpec of contract.modules) {
    host[modSpec.name] = {};
    for (const methodSpec of modSpec.methods) {
      host[modSpec.name][methodSpec.name] = (...rawArgs) =>
        invoke(modSpec.name, methodSpec, rawArgs);
    }
  }
  return { host, calls };
}

function deepSubsetMatch(actual, expected) {
  if (expected === actual) return true;
  if (expected === null || actual === null || typeof expected !== 'object' || typeof actual !== 'object') {
    return false;
  }
  if (Array.isArray(expected)) {
    if (!Array.isArray(actual) || actual.length !== expected.length) return false;
    return expected.every((item, idx) => deepSubsetMatch(actual[idx], item));
  }
  return Object.entries(expected).every(([k, v]) => deepSubsetMatch(actual[k], v));
}

async function importToolModule(toolJsPath) {
  // Always load via pathToFileURL. If tool.js is a .js file without a package.json "type":"module",
  // stage a unique temp .mjs file so Node parses it cleanly as an ES Module with real file URL stack traces.
  if (toolJsPath.endsWith('.mjs')) {
    const mod = await import(pathToFileURL(toolJsPath).href);
    return { tool: mod.default || mod, cleanup: () => {} };
  }
  const tmpMjs = path.join(
    os.tmpdir(),
    `feiyutai_tool_${process.pid}_${Date.now()}_${Math.random().toString(16).slice(2)}.mjs`
  );
  fs.copyFileSync(toolJsPath, tmpMjs);
  try {
    const mod = await import(pathToFileURL(tmpMjs).href);
    return {
      tool: mod.default || mod,
      cleanup: () => {
        try {
          fs.unlinkSync(tmpMjs);
        } catch {}
      },
    };
  } catch (err) {
    try {
      fs.unlinkSync(tmpMjs);
    } catch {}
    throw err;
  }
}

async function main() {
  const contract = loadContract();
  const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  const casesSpec = JSON.parse(fs.readFileSync(casesPath, 'utf8'));
  const toolJsPath = path.join(toolDir, manifest.entry.logic);
  const { tool, cleanup } = await importToolModule(toolJsPath);

  const results = [];
  let passed = 0;
  let failed = 0;

  try {
    for (const tc of casesSpec.cases || []) {
      const { host, calls } = buildMockHost(contract, manifest, tc.fixtures, toolDir);
      globalThis.FeiyuHost = host;
      globalThis.window = { FeiyuHost: host };

      try {
        let actual;
        if (tc.action) {
          if (!tool.actions || typeof tool.actions[tc.action] !== 'function') {
            throw new Error(`Action '${tc.action}' not exported in tool.js`);
          }
          actual = await tool.actions[tc.action].call(tool, tc.input || {});
        } else if (tc.trigger) {
          if (!tool.triggers || typeof tool.triggers[tc.trigger] !== 'function') {
            throw new Error(`Trigger '${tc.trigger}' not exported in tool.js`);
          }
          actual = await tool.triggers[tc.trigger].call(tool, tc.input || {});
        } else {
          throw new Error('Test case must specify either "action" or "trigger"');
        }

        if (tc.expectErrorCode) {
          throw new Error(`Expected error code '${tc.expectErrorCode}', but succeeded`);
        }
        if (tc.expect !== undefined && !deepSubsetMatch(actual, tc.expect)) {
          throw new Error(
            `Output mismatch.\nExpected subset: ${JSON.stringify(tc.expect)}\nActual: ${JSON.stringify(actual)}`
          );
        }
        if (Array.isArray(tc.expectCalls)) {
          const actualApis = calls.map((c) => c.api);
          for (const expectedApi of tc.expectCalls) {
            if (!actualApis.includes(expectedApi)) {
              throw new Error(`Expected IPC call '${expectedApi}' not found in [${actualApis.join(', ')}]`);
            }
          }
        }

        passed += 1;
        results.push({ name: tc.name, ok: true, calls: calls.map((c) => c.api) });
      } catch (err) {
        if (tc.expectErrorCode && err?.code === tc.expectErrorCode) {
          passed += 1;
          results.push({ name: tc.name, ok: true, expectedError: err.code, calls: calls.map((c) => c.api) });
        } else {
          failed += 1;
          results.push({
            name: tc.name,
            ok: false,
            error: err?.message || String(err),
            code: err?.code || null,
            calls: calls.map((c) => c.api),
          });
        }
      }
    }
  } finally {
    cleanup();
  }

  const report = { ok: failed === 0, passed, failed, results };
  console.log(JSON.stringify(report, null, 2));
  process.exit(failed === 0 ? 0 : 3);
}

main().catch((err) => {
  console.error(JSON.stringify({ ok: false, error: err?.message || String(err) }));
  process.exit(1);
});
