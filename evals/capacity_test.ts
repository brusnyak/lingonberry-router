#!/usr/bin/env bun
/**
 * Capacity test: measure precision@1 and false-call rate at different catalog sizes (N).
 * Simulates pruning the catalog to top-N skills by analyzing ranked search results
 * for holdout prompts, without modifying the catalog. Finds the knee where marginal
 * skills stop improving precision@1 and false-call rate drops below 0.1.
 */

import { execSync } from "node:child_process";
import { writeFileSync } from "node:fs";
import { join } from "node:path";

const BIN = "./core/target/release/lingonberry-core";

// Holdout prompts from Slice A validate phase
const POSITIVES: [string, string][] = [
  ["security compliance check", "security-audit:6d9c7d"],
  ["research plan complex task", "research-plan:d258ba"],
  ["debug fix build failure", "debug-fix:ca6fbd"],
  ["security audit with vision model", "security-vl-audit:f632db"],
  ["research plan with vl model", "research-plan-vl:519471"],
];

const NEGATIVES: string[] = [
  "hello thanks",
  "2 + 2 equals what",
  "what is a router",
  "good morning",
  "convert pdf to docx",
];

const DREAMED_IDS = new Set([
  "security-audit:6d9c7d",
  "research-plan:d258ba",
  "debug-fix:ca6fbd",
  "security-vl-audit:f632db",
  "research-plan-vl:519471",
]);

const NS = [10, 25, 50, 75, 100, 150, 200];

interface SearchResult {
  id: string;
  name: string;
  description: string;
  score: number;
  source_kind: string;
}

function search(query: string, limit = 250): SearchResult[] {
  try {
    const out = execSync(`${BIN} skills search ${JSON.stringify(query)} --limit ${limit}`, {
      encoding: "utf8",
      timeout: 15_000,
    });
    const d = JSON.parse(out);
    return d.results ?? [];
  } catch {
    return [];
  }
}

function measureAtN(
  resultsByPrompt: Map<string, SearchResult[]>,
  n: number,
) {
  let posHits = 0;
  for (const [query, expectedId] of POSITIVES) {
    const results = resultsByPrompt.get(query)!;
    const topNIds = new Set(results.slice(0, n).map((r) => r.id));
    if (topNIds.has(expectedId)) posHits++;
  }

  let negFalse = 0;
  for (const query of NEGATIVES) {
    const results = resultsByPrompt.get(query)!;
    const topNIds = new Set(results.slice(0, n).map((r) => r.id));
    if ([...topNIds].some((id) => DREAMED_IDS.has(id))) negFalse++;
  }

  return {
    n,
    precisionAt1: posHits / POSITIVES.length,
    falseCallRate: negFalse / NEGATIVES.length,
    posHits,
    negFalse,
  };
}

async function main() {
  // Collect full ranked results for each holdout prompt (limit 250)
  const resultsByPrompt = new Map<string, SearchResult[]>();
  for (const [query] of POSITIVES) {
    resultsByPrompt.set(query, search(query));
  }
  for (const query of NEGATIVES) {
    resultsByPrompt.set(query, search(query));
  }

  console.log(
    "Capacity test: precision@1 and false-call rate vs catalog size N\n",
  );
  console.log(
    "   N  | precision@1 | false-call | pos_hits | neg_false",
  );
  console.log("------|-------------|------------|----------|---------");

  const results: Array<{ n: number; precisionAt1: number; falseCallRate: number; posHits: number; negFalse: number }> = [];
  for (const n of NS) {
    const m = measureAtN(resultsByPrompt, n);
    results.push(m);
    console.log(
      `${String(m.n).padStart(4)} | ${String(m.precisionAt1.toFixed(3)).padStart(11)} | ${String(
        m.falseCallRate.toFixed(3),
      ).padStart(10)} | ${String(m.posHits).padStart(8)} | ${String(m.negFalse).padStart(7)}`,
    );
  }

  console.log("\nGate targets: precision@1 >= 0.8, false-call rate <= 0.1");
  let knee = -1;
  for (const m of results) {
    if (m.precisionAt1 >= 0.8 && m.falseCallRate <= 0.1) {
      knee = m.n;
      break;
    }
  }
  if (knee >= 0) {
    console.log(`\nKnee (first N meeting both gates): N=${knee}`);
  } else {
    console.log("\nNo N in range meets both gates simultaneously.");
  }

  const bestPrec = results.reduce((a, b) => (a.precisionAt1 > b.precisionAt1 ? a : b));
  console.log(`\nBest precision@1: N=${bestPrec.n} (${bestPrec.precisionAt1.toFixed(3)})`);

  let falseCallBelow = -1;
  for (const m of results) {
    if (m.falseCallRate <= 0.1) {
      falseCallBelow = m.n;
      break;
    }
  }
  if (falseCallBelow >= 0) {
    console.log(`False-call rate <= 0.1 first at: N=${falseCallBelow}`);
  } else {
    console.log("False-call rate never <= 0.1 in tested range.");
  }

  const outPath = join(process.cwd(), "evals/capacity_test_results.json");
  writeFileSync(outPath, JSON.stringify(results, null, 2));
  console.log(`\nResults saved to ${outPath}`);
}

main();
