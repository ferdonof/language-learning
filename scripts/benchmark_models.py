#!/usr/bin/env python3
"""Benchmark Ollama models on the tutor's structured-correction task (spec 5.3).

Usage: benchmark_models.py MODEL [MODEL...] [--think-subset N] [--out FILE]
Same prompts and cases for every model. Only the stdlib is used.
"""
import argparse, json, re, statistics, sys, time, urllib.request, pathlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
BASE_URL = "http://127.0.0.1:11434"
NUM_CTX = 8192

def read(p): return (ROOT / p).read_text().strip()

SCHEMA = json.loads(read("prompts/tasks/response-schema.json"))

def system_prompt(mode, correction="coaching"):
    """Same assembly as `prompts::structured_prompt` in the Rust app."""
    extra = {"writing": "writing-coach", "technical": "technical-coach", "conversation": "conversation-coach"}[mode]
    return "\n\n".join([read("prompts/system/base-tutor.md"), read(f"prompts/system/{extra}.md"),
                         read("prompts/tasks/correction.md"), read(f"prompts/tasks/correction-{correction}.md")])

def chat(model, mode, text, think):
    body = {"model": model, "stream": False, "think": think, "format": SCHEMA,
            "options": {"temperature": 0.3, "num_ctx": NUM_CTX},
            "messages": [{"role": "system", "content": system_prompt(mode)}, {"role": "user", "content": text}]}
    req = urllib.request.Request(BASE_URL + "/api/chat", json.dumps(body).encode(), {"Content-Type": "application/json"})
    t0 = time.time()
    with urllib.request.urlopen(req, timeout=900) as r:
        d = json.load(r)
    d["wall_s"] = time.time() - t0
    return d

def schema_ok(obj):
    try:
        if not isinstance(obj, dict): return False
        for k, t in (("reply", str), ("corrections", list), ("vocabulary", list), ("follow_up_question", str), ("memory_candidates", list)):
            if not isinstance(obj.get(k), t): return False
        for c in obj["corrections"]:
            if not all(isinstance(c.get(k), str) for k in ("original", "corrected", "category", "explanation", "severity")): return False
            if c["category"] not in SCHEMA["properties"]["corrections"]["items"]["properties"]["category"]["enum"]: return False
            if c["severity"] not in ("low", "medium", "high"): return False
        return True
    except Exception:
        return False

def evaluate(case, raw):
    res = {"json": False, "schema": False}
    try:
        obj = json.loads(raw); res["json"] = True
    except Exception:
        return res
    res["schema"] = schema_ok(obj)
    if not res["schema"]: return res
    cs, text = obj["corrections"], case["input"].lower()
    res["n_corrections"] = len(cs)
    res["grounded"] = sum(1 for c in cs if c["original"].lower().strip() in text)
    found = 0
    for alts in case["expect_errors"]:
        if any(a.lower() in c["original"].lower() for c in cs for a in alts): found += 1
    res["expected"], res["found"] = len(case["expect_errors"]), found
    if "max_corrections" in case: res["max_ok"] = len(cs) <= case["max_corrections"]
    if case.get("no_hard_errors"): res["no_hard_ok"] = not any(c["category"] == "grammar" or c["severity"] in ("medium", "high") for c in cs)
    if "max_reply_words" in case: res["reply_len_ok"] = len(obj["reply"].split()) <= case["max_reply_words"]
    if case.get("needs_question"): res["question_ok"] = obj["follow_up_question"].strip().endswith("?")
    res["spanish_leak"] = bool(re.search(r"\b(el|la|los|que|porque|para)\b", " ".join(c["explanation"] for c in cs) + " " + obj["reply"], re.I))
    return res

def run_model(model, cases, think, subset=None, log=sys.stderr):
    rows = []
    sel = cases if subset is None else cases[:subset]
    for case in sel:
        d = chat(model, case["mode"], case["input"], think)
        raw = d["message"]["content"]
        ev = evaluate(case, raw)
        ec, ed = d.get("eval_count", 0), d.get("eval_duration", 1)
        rows.append({"case": case["id"], "think": think, "wall_s": round(d["wall_s"], 1),
                     "load_s": round(d.get("load_duration", 0) / 1e9, 1),
                     "prompt_s": round(d.get("prompt_eval_duration", 0) / 1e9, 1),
                     "eval_tokens": ec, "tok_per_s": round(ec / (ed / 1e9), 1) if ed else 0,
                     "thinking_chars": len(d["message"].get("thinking") or ""), "eval": ev, "output": raw})
        print(f"  {model} think={think} {case['id']}: {rows[-1]['wall_s']}s {rows[-1]['tok_per_s']} tok/s {ev}", file=log, flush=True)
    return rows

if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("models", nargs="+")
    ap.add_argument("--think-subset", type=int, default=3)
    ap.add_argument("--out", default=str(ROOT / "docs/decisions/benchmark-results.json"))
    a = ap.parse_args()
    cases = json.loads(read("tests/prompts/benchmark_cases.json"))["cases"]
    out = {}
    for m in a.models:
        print(f"== {m}", file=sys.stderr, flush=True)
        chat(m, "writing", "warm up", False)  # load the model; excluded from results
        out[m] = {"think_off": run_model(m, cases, False), "think_on": run_model(m, cases, True, a.think_subset)}
        pathlib.Path(a.out).write_text(json.dumps(out, indent=1, ensure_ascii=False))
    print("done", file=sys.stderr)
