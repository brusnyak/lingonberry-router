#!/usr/bin/env python3
"""Selection eval against the REAL indexed catalog (not the fixture).
Cases: evals/real_cases.json  [{"q","ok":[names],"kind"}]; ok=[] means "no skill needed".
Gate: top3 >= 90% of positives, false suggestions <= 20% of negatives.
With --release, also require held-out top3 >= 80% and false suggestions <= 10%.
Any CLI, timeout, or response error fails the gate, separately from selection misses.
"""
import argparse
import json
import os
import subprocess
import time

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN = os.environ.get("LB_BIN") or os.path.join(ROOT, "core/target/debug/lingonberry-core")


class BriefError(Exception):
    """The CLI did not return a usable selection response."""


def brief_hits(binary, query, env):
    try:
        result = subprocess.run(
            [binary, "brief", query], capture_output=True, text=True, timeout=60, env=env
        )
    except subprocess.TimeoutExpired as exc:
        raise BriefError("timeout (60s)") from exc
    except (OSError, UnicodeError) as exc:
        raise BriefError(f"CLI invocation/decoding error ({type(exc).__name__})") from exc
    if result.returncode != 0:
        raise BriefError(f"CLI exit {result.returncode}")
    try:
        response = json.loads(result.stdout)
    except (ValueError, TypeError) as exc:
        raise BriefError("invalid JSON response") from exc
    if not isinstance(response, dict) or not isinstance(response.get("hits"), list):
        raise BriefError("invalid response schema: expected object with hits array")
    if any(
        not isinstance(hit, dict)
        or not isinstance(hit.get("name"), str)
        or not hit["name"].strip()
        for hit in response["hits"]
    ):
        raise BriefError("invalid response schema: each hit needs a nonempty name")
    return [hit["name"] for hit in response["hits"]]


def evaluate(cases, binary=BIN, release=False):
    pos = neg = h1 = h3 = fp = hp = hh = 0
    misses = []
    errors = []
    worst = 0
    eval_env = {**os.environ, "LINGONBERRY_NO_TELEMETRY": "1"}
    for case in cases:
        holdout = bool(case["ok"] and case.get("holdout"))
        if holdout:
            hp += 1
        elif case["ok"]:
            pos += 1
        else:
            neg += 1
        started = time.monotonic()
        try:
            hits = brief_hits(binary, case["q"], eval_env)
        except BriefError as exc:
            errors.append((case["q"], str(exc)))
            continue
        finally:
            worst = max(worst, time.monotonic() - started)
        if case["ok"]:
            ok3 = any(hit in case["ok"] for hit in hits[:3])
            if holdout:
                hh += ok3
            else:
                h1 += bool(hits[:1] and hits[0] in case["ok"])
                h3 += ok3
            if not ok3:
                prefix = "HOLDOUT " if holdout else ""
                misses.append((prefix + case["q"][:50], case["ok"][0], hits[:3]))
        else:
            fp += bool(hits)
            if hits:
                misses.append((case["q"][:50], "NONE", hits[:3]))
    for miss in misses:
        print("miss", miss)
    for error in errors:
        print("error", error)
    print(f"positives {pos}: top1 {h1} top3 {h3} ({100*h3/max(pos, 1):.0f}%) | negatives {neg}: false {fp} | worst {worst:.2f}s")
    print(f"evaluation errors {len(errors)} (not selection misses; any error fails the gate)")
    gate = not errors and pos > 0 and h3 / pos >= 0.9 and fp / max(neg, 1) <= (0.1 if release else 0.2)
    if release:
        gate = gate and hp > 0 and hh / hp >= 0.8
    holdout_mode = "release gate" if release else "report only"
    print(f"holdout (untuned paraphrases, {holdout_mode}): top3 {hh}/{hp}")
    print("GATE:", "PASS" if gate else "FAIL")
    return 0 if gate else 1


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--release", action="store_true", help="Enforce the holdout and false-suggestion gates for releases.")
    args = parser.parse_args()
    with open(os.path.join(ROOT, "evals/real_cases.json")) as source:
        cases = json.load(source)
    return evaluate(cases, release=args.release)


if __name__ == "__main__":
    raise SystemExit(main())
