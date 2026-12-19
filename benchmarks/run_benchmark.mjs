#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');

function parseArgs(argv) {
  const args = {
    fyt: path.join(repoRoot, 'target', 'debug', process.platform === 'win32' ? 'fyt.exe' : 'fyt'),
    solutionsDir: path.join(__dirname, 'solutions'),
    minRate: 80,
    out: null,
  };
  for (let i = 0; i < argv.length; i++) {
    if (argv[i] === '--fyt' && argv[i + 1]) args.fyt = path.resolve(argv[++i]);
    else if (argv[i] === '--solutions-dir' && argv[i + 1]) args.solutionsDir = path.resolve(argv[++i]);
    else if (argv[i] === '--min-rate' && argv[i + 1]) args.minRate = Number(argv[++i]);
    else if (argv[i] === '--out' && argv[i + 1]) args.out = path.resolve(argv[++i]);
  }
  return args;
}

function runFytJson(fytBin, subcmd, toolDir) {
  const proc = spawnSync(fytBin, [subcmd, toolDir, '--json'], {
    encoding: 'utf8',
    cwd: repoRoot,
  });
  let parsed = null;
  try {
    parsed = JSON.parse((proc.stdout || '').trim());
  } catch {
    parsed = { ok: false, rawStdout: proc.stdout, rawStderr: proc.stderr };
  }
  return {
    exitCode: proc.status ?? 1,
    ok: proc.status === 0 && Boolean(parsed?.ok ?? (parsed?.failed === 0)),
    data: parsed,
  };
}

function checkCapabilities(toolDir, requiredCapabilities) {
  const manifestPath = path.join(toolDir, 'manifest.json');
  const toolJsPath = path.join(toolDir, 'tool.js');
  if (!fs.existsSync(manifestPath) || !fs.existsSync(toolJsPath)) {
    return { ok: false, missing: requiredCapabilities };
  }
  const manifest = fs.readFileSync(manifestPath, 'utf8');
  const js = fs.readFileSync(toolJsPath, 'utf8');
  const combined = `${manifest}\n${js}`;
  const missing = requiredCapabilities.filter((cap) => !combined.includes(cap));
  return { ok: missing.length === 0, missing };
}

function main() {
  const args = parseArgs(process.argv.slice(2));
  if (!fs.existsSync(args.fyt)) {
    console.error(`fyt binary not found at ${args.fyt}. Run 'cargo build --bin fyt' first.`);
    process.exit(2);
  }

  // 1. Gate all golden examples in examples/
  const examplesDir = path.join(repoRoot, 'examples');
  const exampleDirs = fs
    .readdirSync(examplesDir, { withFileTypes: true })
    .filter((d) => d.isDirectory())
    .map((d) => d.name)
    .sort();

  console.log(`=== Golden Examples Gate (${exampleDirs.length}) ===`);
  let exampleFailures = 0;
  const exampleResults = [];
  for (const name of exampleDirs) {
    const dir = path.join(examplesDir, name);
    const chk = runFytJson(args.fyt, 'check', dir);
    const tst = runFytJson(args.fyt, 'test', dir);
    const passed = chk.ok && tst.ok;
    if (!passed) exampleFailures++;
    exampleResults.push({ name, checkOk: chk.ok, testOk: tst.ok, passed });
    console.log(
      `  [${passed ? 'PASS' : 'FAIL'}] examples/${name} (check=${chk.ok ? 'OK' : 'FAIL'}, test=${tst.ok ? 'OK' : 'FAIL'})`
    );
  }

  // 2. Evaluate 15 benchmark scenarios
  const scenariosDoc = JSON.parse(fs.readFileSync(path.join(__dirname, 'scenarios.json'), 'utf8'));
  const scenarios = scenariosDoc.scenarios || [];
  console.log(`\n=== AI Benchmark Suite (${scenarios.length} scenarios, dir=${path.relative(repoRoot, args.solutionsDir) || '.'}) ===`);

  const results = [];
  const errorCounts = {};
  let checkPassed = 0;
  let testPassed = 0;
  let fullPassed = 0;

  for (const sc of scenarios) {
    const dir = path.join(args.solutionsDir, sc.id);
    if (!fs.existsSync(dir)) {
      results.push({ id: sc.id, title: sc.title, passed: false, reason: 'SOLUTION_DIR_MISSING' });
      errorCounts.SOLUTION_DIR_MISSING = (errorCounts.SOLUTION_DIR_MISSING || 0) + 1;
      console.log(`  [FAIL] ${sc.id} - missing solution directory`);
      continue;
    }

    const chk = runFytJson(args.fyt, 'check', dir);
    const tst = runFytJson(args.fyt, 'test', dir);
    const cap = checkCapabilities(dir, sc.requiredCapabilities || []);

    if (chk.ok) checkPassed++;
    if (tst.ok) testPassed++;
    const passed = chk.ok && tst.ok && cap.ok;
    if (passed) fullPassed++;

    if (!chk.ok && Array.isArray(chk.data?.diagnostics)) {
      for (const d of chk.data.diagnostics) {
        if (d.severity === 'error') {
          errorCounts[d.code] = (errorCounts[d.code] || 0) + 1;
        }
      }
    }
    if (!cap.ok) {
      errorCounts.MISSING_REQUIRED_CAPABILITY = (errorCounts.MISSING_REQUIRED_CAPABILITY || 0) + 1;
    }

    results.push({
      id: sc.id,
      title: sc.title,
      category: sc.category,
      checkOk: chk.ok,
      testOk: tst.ok,
      capabilitiesOk: cap.ok,
      missingCapabilities: cap.missing,
      passed,
    });
    console.log(
      `  [${passed ? 'PASS' : 'FAIL'}] ${sc.id} | ${sc.title} (check=${chk.ok ? 'OK' : 'FAIL'}, test=${tst.ok ? 'OK' : 'FAIL'}, cap=${cap.ok ? 'OK' : 'FAIL'})`
    );
  }

  const total = scenarios.length || 1;
  const passRate = Number(((fullPassed / total) * 100).toFixed(1));
  const summary = {
    timestamp: new Date().toISOString(),
    examplesTotal: exampleDirs.length,
    examplesPassed: exampleDirs.length - exampleFailures,
    scenariosTotal: scenarios.length,
    checkPassed,
    testPassed,
    fullPassed,
    passRatePercent: passRate,
    minRequiredPercent: args.minRate,
    meetsThreshold: exampleFailures === 0 && passRate >= args.minRate,
    errorCounts,
    examples: exampleResults,
    scenarios: results,
  };

  console.log(`\nSummary: ${fullPassed}/${scenarios.length} passed (${passRate}%), threshold >= ${args.minRate}%`);
  if (Object.keys(errorCounts).length > 0) {
    console.log('Diagnostic error breakdown:', JSON.stringify(errorCounts));
  }

  if (args.out) {
    fs.mkdirSync(path.dirname(args.out), { recursive: true });
    fs.writeFileSync(args.out, JSON.stringify(summary, null, 2) + '\n', 'utf8');
    console.log(`Saved benchmark report -> ${args.out}`);
  }

  process.exit(summary.meetsThreshold ? 0 : 1);
}

main();
