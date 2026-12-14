#!/usr/bin/env python3
"""Selection eval against the REAL indexed catalog (not the fixture).
Cases: evals/real_cases.json  [{"q","ok":[names],"kind"}]; ok=[] means "no skill needed".
Gate: top3 >= 90% of positives, false suggestions <= 20% of negatives.
With --release, also require held-out top3 >= 80% and false suggestions <= 10%."""
import argparse, json, os, subprocess, sys, time

parser = argparse.ArgumentParser(description=__doc__)
parser.add_argument("--release", action="store_true", help="Enforce the holdout and false-suggestion gates for releases.")
args = parser.parse_args()
ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.environ.get("LB_BIN") or os.path.join(ROOT, "core/target/debug/lingonberry-core")
cases = json.load(open(os.path.join(ROOT, "evals/real_cases.json")))
pos = neg = h1 = h3 = fp = hp = hh = 0; miss = []; t0 = time.time(); worst = 0
eval_env = {**os.environ, "LINGONBERRY_NO_TELEMETRY": "1"}
for c in cases:
    t = time.time()
    o = subprocess.run([BIN, "brief", c["q"]], capture_output=True, text=True, timeout=60, env=eval_env).stdout
    worst = max(worst, time.time() - t)
    try: hits = [h["name"] for h in json.loads(o).get("hits", [])]
    except Exception: hits = []
    if c["ok"]:
        if c.get("holdout"):
            hp += 1; ok = any(h in c["ok"] for h in hits[:3]); hh += ok
            if not ok: miss.append(("HOLDOUT " + c["q"][:42], c["ok"][0], hits[:3]))
            continue
        pos += 1; h1 += bool(hits[:1] and hits[0] in c["ok"]); ok3 = any(h in c["ok"] for h in hits[:3]); h3 += ok3
        if not ok3: miss.append((c["q"][:50], c["ok"][0], hits[:3]))
    else:
        neg += 1; fp += bool(hits)
        if hits: miss.append((c["q"][:50], "NONE", hits[:3]))
for m in miss: print("miss", m)
print(f"positives {pos}: top1 {h1} top3 {h3} ({100*h3/pos:.0f}%) | negatives {neg}: false {fp} | worst {worst:.2f}s")
gate = h3 / pos >= 0.9 and fp / max(neg, 1) <= (0.1 if args.release else 0.2)
if args.release:
    gate = gate and hp > 0 and hh / hp >= 0.8
holdout_mode = "release gate" if args.release else "report only"
print(f"holdout (untuned paraphrases, {holdout_mode}): top3 {hh}/{hp}")
print("GATE:", "PASS" if gate else "FAIL"); sys.exit(0 if gate else 1)
