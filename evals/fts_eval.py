#!/usr/bin/env python3
"""
Lingonberry Selection Evaluator & Promptfoo Provider
Tests unified FTS5 metadata index (skill | command | hook | loop | agent)
with query shaping, owner/natural aliases, score-floor abstention, and optional
NVIDIA nemotron-3.5-rerank-1b ambiguity tie-breaking.
"""
import json
import math
import os
import re
import sqlite3
import sys
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parent
CATALOG_PATH = ROOT / "catalog_fixture.json"
QUERIES_PATH = ROOT / "queries.json"

STOPWORDS = {
    "a", "an", "the", "and", "or", "but", "if", "in", "on", "at", "to", "for",
    "of", "with", "by", "from", "as", "is", "are", "was", "were", "be", "been",
    "being", "have", "has", "had", "do", "does", "did", "doing", "will", "would",
    "can", "could", "should", "may", "might", "must", "shall", "i", "me", "my",
    "we", "our", "ours", "you", "your", "yours", "it", "its", "they", "them",
    "their", "this", "that", "these", "those", "what", "which", "who", "whom",
    "where", "when", "why", "how", "all", "any", "both", "each", "few", "more",
    "most", "other", "some", "such", "no", "nor", "not", "only", "own", "same",
    "so", "than", "too", "very", "just", "about", "into", "through", "during",
    "before", "after", "above", "below", "between", "up", "down", "out", "off",
    "over", "under", "again", "further", "then", "once", "here", "there",
    "please", "help", "tell", "show", "give", "hi", "hello", "hey", "thanks",
    "thank", "okay", "ok", "sure", "really", "basically", "actually", "currently",
    "right", "now", "everything", "something", "anything", "nothing", "wrong",
    "make", "want", "need", "go", "ahead", "good",
    "using", "use", "way", "like", "know", "think", "say", "said", "keep",
    "never", "mind", "ignore", "previous", "today", "doing",
}

SCORE_FLOOR = 1.65


def normalize_text(text: str) -> str:
    return re.sub(r"\s+", " ", re.sub(r"[^a-z0-9_+/-]+", " ", text.lower())).strip()


def tokenize_field(text: str) -> set[str]:
    parts = re.split(r"[^a-z0-9]+", text.lower())
    return {p for p in parts if len(p) >= 2}


def stem_lite(tok: str) -> str:
    for suf in ("ization", "ation", "ing", "ed", "ies", "es", "s"):
        if len(tok) > len(suf) + 2 and tok.endswith(suf):
            if suf == "ies":
                return tok[:-3] + "y"
            return tok[: -len(suf)]
    return tok


def shape_query(query: str) -> tuple[str, list[str]]:
    norm = normalize_text(query)
    raw_parts = re.split(r"[^a-z0-9]+", query.lower())
    shaped = []
    seen = set()
    for p in raw_parts:
        if len(p) < 2 or p in STOPWORDS:
            continue
        if p not in seen:
            seen.add(p)
            shaped.append(p)
    return f" {norm} ", shaped[:16]


def build_sqlite_index(catalog: list[dict]) -> sqlite3.Connection:
    conn = sqlite3.connect(":memory:")
    conn.execute(
        """
        CREATE TABLE skills_catalog (
            id TEXT PRIMARY KEY,
            kind TEXT NOT NULL,
            name TEXT NOT NULL,
            payload_json TEXT NOT NULL
        )
        """
    )
    conn.execute(
        """
        CREATE VIRTUAL TABLE skills_fts USING fts5(
            id UNINDEXED,
            kind,
            name,
            aliases,
            tags,
            description,
            tokenize='porter unicode61'
        )
        """
    )
    for item in catalog:
        aliases = " ".join(item.get("aliases", []))
        tags = " ".join(item.get("tags", []))
        conn.execute(
            "INSERT INTO skills_catalog (id, kind, name, payload_json) VALUES (?, ?, ?, ?)",
            (item["id"], item.get("kind", "skill"), item["name"], json.dumps(item)),
        )
        conn.execute(
            "INSERT INTO skills_fts (id, kind, name, aliases, tags, description) VALUES (?, ?, ?, ?, ?, ?)",
            (
                item["id"],
                item.get("kind", "skill"),
                item["name"],
                aliases,
                tags,
                item.get("description", ""),
            ),
        )
    return conn


def nim_rerank(query: str, candidates: list[dict], timeout_s: float = 2.0) -> list[dict] | None:
    api_key = os.environ.get("NVIDIA_API_KEY") or os.environ.get("NIM_API_KEY")
    if not api_key or len(candidates) < 2:
        return None
    url = "https://ai.api.nvidia.com/v1/retrieval/nvidia/nemotron-3.5-rerank-1b/reranking"
    passages = [
        {
            "text": f"[{c.get('kind', 'skill')}] {c['name']}: {c.get('description', '')} (aliases: {', '.join(c.get('aliases', []))})"
        }
        for c in candidates
    ]
    body = json.dumps(
        {
            "model": "nvidia/nemotron-3.5-rerank-1b",
            "query": {"text": query},
            "passages": passages,
            "top_n": min(3, len(candidates)),
            "truncate": "END",
        }
    ).encode("utf-8")
    req = urllib.request.Request(
        url,
        data=body,
        headers={
            "Authorization": f"Bearer {api_key}",
            "Content-Type": "application/json",
            "Accept": "application/json",
        },
        method="POST",
    )
    try:
        with urllib.request.urlopen(req, timeout=timeout_s) as resp:
            data = json.loads(resp.read().decode("utf-8"))
        rankings = data.get("rankings", [])
        if not rankings:
            return None
        reordered = []
        for r in rankings:
            idx = r.get("index")
            if isinstance(idx, int) and 0 <= idx < len(candidates):
                item = dict(candidates[idx])
                item["rerank_logit"] = r.get("logit")
                reordered.append(item)
        return reordered if reordered else None
    except (urllib.error.URLError, TimeoutError, ValueError):
        return None


def brief_search(
    conn: sqlite3.Connection,
    catalog: list[dict],
    query: str,
    limit: int = 3,
    use_rerank: bool = False,
) -> dict:
    raw_padded, terms = shape_query(query)
    if not terms:
        return {
            "task": query,
            "hits": [],
            "abstained": True,
            "reranked": False,
        }

    # Precompute document token sets for exact IDF + field coverage
    total_docs = max(len(catalog), 1)
    doc_fields = {}
    term_df = {t: 0 for t in terms}
    term_stems = {t: stem_lite(t) for t in terms}

    for item in catalog:
        name_toks = tokenize_field(item["name"])
        alias_toks = tokenize_field(" ".join(item.get("aliases", [])))
        tag_toks = tokenize_field(" ".join(item.get("tags", [])))
        desc_toks = tokenize_field(item.get("description", ""))
        all_toks = name_toks | alias_toks | tag_toks | desc_toks
        all_stems = {stem_lite(x) for x in all_toks}
        doc_fields[item["id"]] = (item, name_toks, alias_toks, tag_toks, desc_toks, all_toks, all_stems)
        for t in terms:
            ts = term_stems[t]
            if t in all_toks or ts in all_stems or any(len(t) >= 4 and x.startswith(t) for x in all_toks):
                term_df[t] += 1

    # FTS5 BM25 query with OR over shaped terms
    fts_expr = " OR ".join(f'"{t}"*' for t in terms)
    bm25_map: dict[str, float] = {}
    try:
        rows = conn.execute(
            """
            SELECT id, -bm25(skills_fts, 0.0, 0.4, 4.0, 3.5, 2.5, 1.0) AS raw_bm25
            FROM skills_fts
            WHERE skills_fts MATCH ?
            ORDER BY raw_bm25 DESC
            LIMIT 25
            """,
            (fts_expr,),
        ).fetchall()
        for row_id, raw_bm25 in rows:
            bm25_map[row_id] = float(raw_bm25 or 0.0)
    except sqlite3.OperationalError:
        pass

    scored = []
    for item_id, (item, name_toks, alias_toks, tag_toks, desc_toks, all_toks, all_stems) in doc_fields.items():
        score = 0.0
        why_parts = []
        strong_hits = 0
        matched_terms = 0

        # Phrase match check on name & aliases
        name_phrase = item["name"].replace("-", " ").lower()
        if f" {name_phrase} " in raw_padded or f" {item['name'].lower()} " in raw_padded:
            score += 4.0
            strong_hits += 2
            why_parts.append(f"name:{item['name']}")

        for alias in item.get("aliases", []):
            alias_norm = normalize_text(alias)
            if alias_norm and f" {alias_norm} " in raw_padded:
                score += 4.5
                strong_hits += 2
                why_parts.append(f"alias:{alias}")
                break

        name_stems = {stem_lite(x) for x in name_toks}
        alias_stems = {stem_lite(x) for x in alias_toks}
        tag_stems = {stem_lite(x) for x in tag_toks}
        desc_stems = {stem_lite(x) for x in desc_toks}

        def matches(tok: str, ftoks: set[str], fstems: set[str]) -> bool:
            if tok in ftoks or term_stems[tok] in fstems:
                return True
            if len(tok) >= 4 and any(x.startswith(tok) for x in ftoks):
                return True
            return False

        for t in terms:
            df = term_df[t]
            if df == 0:
                continue
            idf = max(0.25, math.log((total_docs + 1.0) / (df + 0.5)))
            term_hit = False
            if matches(t, name_toks, name_stems):
                score += 2.2 * idf
                strong_hits += 1
                term_hit = True
                why_parts.append(t)
            elif matches(t, alias_toks, alias_stems):
                score += 1.9 * idf
                strong_hits += 1
                term_hit = True
                why_parts.append(t)
            elif matches(t, tag_toks, tag_stems):
                score += 1.5 * idf
                strong_hits += 1
                term_hit = True
                why_parts.append(t)
            elif matches(t, desc_toks, desc_stems):
                score += 0.75 * idf
                term_hit = True
                why_parts.append(t)
            if term_hit:
                matched_terms += 1

        raw_bm25 = bm25_map.get(item_id, 0.0)
        if raw_bm25 > 0.0 and matched_terms > 0:
            score += min(raw_bm25, 12.0) * 0.20

        # Abstention guard: drop weak single-description-word coincidences
        if strong_hits == 0 and matched_terms < 2:
            continue
        if score < SCORE_FLOOR:
            continue

        dedup_why = list(dict.fromkeys(why_parts))[:4]
        desc = item.get("description", "")
        one_line = desc[:119].rstrip() + "…" if len(desc) > 120 else desc
        scored.append(
            {
                "id": item["id"],
                "kind": item.get("kind", "skill"),
                "name": item["name"],
                "one_line": one_line,
                "path": item.get("skill_path", ""),
                "why": ", ".join(dedup_why),
                "score": round(score, 3),
                "_raw": item,
            }
        )

    scored.sort(key=lambda x: (-x["score"], x["name"]))
    reranked = False
    if use_rerank and len(scored) >= 2 and (scored[0]["score"] - scored[1]["score"]) < 1.25:
        rerank_in = [s["_raw"] for s in scored[:6]]
        reranked_out = nim_rerank(query, rerank_in, timeout_s=2.0)
        if reranked_out:
            reranked = True
            by_id = {s["id"]: s for s in scored}
            new_top = []
            for r in reranked_out:
                if r["id"] in by_id:
                    hit = dict(by_id[r["id"]])
                    hit["why"] = (hit["why"] + " +rerank").strip()
                    new_top.append(hit)
            scored = new_top

    hits = []
    for s in scored[:limit]:
        s_clean = {k: v for k, v in s.items() if k != "_raw"}
        hits.append(s_clean)

    payload = {
        "task": query,
        "hits": hits,
        "abstained": len(hits) == 0,
        "reranked": reranked,
    }
    # Enforce < 1500 byte budget strictly
    while len(json.dumps(payload).encode("utf-8")) > 1480 and len(payload["hits"]) > 1:
        payload["hits"].pop()
    return payload


def call_api(prompt: str, options: dict, context: dict) -> dict:
    """Promptfoo Python provider entrypoint."""
    catalog = json.loads(CATALOG_PATH.read_text())
    conn = build_sqlite_index(catalog)
    cfg = options.get("config", {})
    use_rerank = bool(cfg.get("use_rerank", False))
    res = brief_search(conn, catalog, prompt, limit=3, use_rerank=use_rerank)
    return {"output": json.dumps(res)}


def run_benchmark(use_rerank: bool = False) -> int:
    catalog = json.loads(CATALOG_PATH.read_text())
    queries = json.loads(QUERIES_PATH.read_text())
    conn = build_sqlite_index(catalog)

    pos = [q for q in queries if q["expected"]]
    neg = [q for q in queries if not q["expected"]]

    t0 = time.perf_counter()
    top1 = 0
    top3 = 0
    max_bytes = 0
    pos_misses = []
    for q in pos:
        res = brief_search(conn, catalog, q["query"], limit=3, use_rerank=use_rerank)
        raw_bytes = len(json.dumps(res).encode("utf-8"))
        max_bytes = max(max_bytes, raw_bytes)
        names = [h["name"] for h in res["hits"]]
        exp = set(q["expected"])
        if names and names[0] in exp:
            top1 += 1
        if any(n in exp for n in names):
            top3 += 1
        else:
            pos_misses.append((q["id"], q["query"], q["expected"], names))

    false_pos = []
    for q in neg:
        res = brief_search(conn, catalog, q["query"], limit=3, use_rerank=use_rerank)
        raw_bytes = len(json.dumps(res).encode("utf-8"))
        max_bytes = max(max_bytes, raw_bytes)
        if res["hits"]:
            false_pos.append((q["id"], q["query"], [(h["name"], h["score"], h["why"]) for h in res["hits"]]))

    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    pos_rate = (top3 / len(pos)) * 100.0 if pos else 0.0
    print(f"Catalog items: {len(catalog)} (skills/commands/hooks/loops/agents)")
    print(f"Positive queries: {len(pos)} | Top-1: {top1}/{len(pos)} ({top1/len(pos)*100:.1f}%) | Top-3: {top3}/{len(pos)} ({pos_rate:.1f}%)")
    print(f"No-skill queries: {len(neg)} | False positives: {len(false_pos)}/{len(neg)}")
    print(f"Max brief payload: {max_bytes} bytes (<1500 target) | Total time: {elapsed_ms:.2f} ms")
    if pos_misses:
        print("Positive misses:", pos_misses)
    if false_pos:
        print("False positives:", false_pos)

    ok = pos_rate >= 90.0 and len(false_pos) <= 2 and max_bytes <= 1500
    print("GATE:", "PASS" if ok else "FAIL")
    return 0 if ok else 1


if __name__ == "__main__":
    rerank_flag = "--rerank" in sys.argv
    sys.exit(run_benchmark(use_rerank=rerank_flag))
