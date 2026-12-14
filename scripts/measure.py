#!/usr/bin/env python3
"""Performance measurements from spec 16.1, using only the stdlib and a release build.

  scripts/measure.py [--model qwen3:8b] [--binary target/release/english-agent] [--audio]

Note: with constrained JSON output the first streamed token is `{`, so `ttft` says little; the
user-visible latency is `total_s` because the TUI shows the answer once it is complete.
Measures: CLI start-up and peak RSS, TUI time-to-first-frame and idle RSS (through a pty), RSS after a
chat turn, and LLM time-to-first-token, tokens/s and GPU memory with the shipped tutor prompt.
It uses a temporary HOME/XDG tree and an empty vault setting, so it never touches real data.
"""
import argparse, fcntl, json, os, pathlib, pty, resource, select, statistics, struct, subprocess, sys, tempfile, termios, time, urllib.request, importlib.util

ROOT = pathlib.Path(__file__).resolve().parent.parent

SHORT = "Good morning. How are you today?"
LONG = ("Yesterday I reviewed the deployment plan with the team, and we agreed that the rollback procedure needs "
        "clearer ownership. Next week we will run a rehearsal in staging, collect the timings, and decide whether "
        "the migration can safely happen during business hours or must wait for the weekend maintenance window.")

def audio_metrics(tmp):
    """Times the speech worker the way the TUI uses it: cold start, then warm requests."""
    home = pathlib.Path(os.environ.get("XDG_DATA_HOME", pathlib.Path.home() / ".local/share")) / "english-agent/audio"
    python, models = home / "venv/bin/python", home / "models"
    if not python.exists():
        return {"error": "speech engines are not installed (run `english-agent audio install`)"}
    proc = subprocess.Popen([str(python), "-I", str(ROOT / "audio/worker.py"), "serve", "--models", str(models), "--stt-model", "small.en"],
                            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL, text=True)
    def ask(req):
        t = time.time(); proc.stdin.write(json.dumps(req) + "\n"); proc.stdin.flush()
        reply = json.loads(proc.stdout.readline()); return reply, time.time() - t
    gpu0 = gpu_mb()
    out = {}
    try:
        _, out["worker_start_s"] = ask({"op": "ping"})
        for label, text in (("short", SHORT), ("long", LONG)):
            wav = f"{tmp}/{label}.wav"
            runs = []
            for _ in range(3):
                reply, dt = ask({"op": "tts", "text": text, "voice": "af_heart", "speed": 1.0, "out": wav})
                runs.append((dt, reply["seconds"]))
            out[f"tts_{label}"] = {"cold_s": runs[0][0], "warm_s_median": statistics.median(r[0] for r in runs[1:]),
                                   "audio_s": runs[0][1], "words": len(text.split())}
            stt = []
            for _ in range(3):
                reply, dt = ask({"op": "stt", "wav": wav, "language": "en"})
                stt.append(dt)
            out[f"stt_{label}"] = {"cold_s": stt[0], "warm_s_median": statistics.median(stt[1:]), "audio_s": reply["duration"],
                                   "words_out": len(reply["text"].split())}
        out["worker_rss_mb"] = rss_kb(proc.pid) / 1024
        out["gpu_mb_delta"] = None if gpu0 is None else gpu_mb() - gpu0
    finally:
        proc.stdin.close(); proc.wait(timeout=10)
    return out

def load_bench():
    spec = importlib.util.spec_from_file_location("bench", ROOT / "scripts/benchmark_models.py")
    mod = importlib.util.module_from_spec(spec); spec.loader.exec_module(mod); return mod

def rss_kb(pid):
    for line in open(f"/proc/{pid}/status"):
        if line.startswith("VmRSS:"): return int(line.split()[1])

def gpu_mb():
    try:
        return int(subprocess.run(["nvidia-smi", "--query-gpu=memory.used", "--format=csv,noheader,nounits"], capture_output=True, text=True).stdout.split()[0])
    except Exception:
        return None

def env_for(tmp):
    return {"PATH": os.environ["PATH"], "HOME": tmp, "XDG_DATA_HOME": f"{tmp}/data", "XDG_STATE_HOME": f"{tmp}/state", "XDG_CONFIG_HOME": f"{tmp}/cfg", "TERM": "xterm-256color"}

def cli(binary, cfg, args, env):
    t = time.time()
    before = resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss
    subprocess.run([binary, "--config", cfg, *args], env=env, capture_output=True)
    return (time.time() - t) * 1000, resource.getrusage(resource.RUSAGE_CHILDREN).ru_maxrss

def tui(binary, cfg, env, model, chat):
    t_fork = time.time()
    pid, fd = pty.fork()
    if pid == 0:
        os.execve(binary, [binary, "--config", cfg], env)
    fcntl.ioctl(fd, termios.TIOCSWINSZ, struct.pack("HHHH", 36, 120, 0, 0))
    def read_until(token, timeout, t0=None):
        buf, t0 = b"", t0 or time.time()
        while time.time() - t0 < timeout:
            if select.select([fd], [], [], 0.1)[0]:
                try: buf += os.read(fd, 65536)
                except OSError: break
                if token.encode() in buf: return time.time() - t0, buf
        return None, buf
    first, _ = read_until("ENGLISH LEARNING AGENT", 15, t_fork)
    time.sleep(2)
    idle = rss_kb(pid)
    out = {"first_frame_ms": None if first is None else first * 1000, "idle_rss_kb": idle}
    if chat:
        os.write(fd, b"Yesterday I have deployed the service and I am agree with the rollback.\r")
        t, _ = read_until("CORRECTIONS", 120)
        out["turn_to_corrections_s"] = t
        time.sleep(1)
        out["rss_after_turn_kb"] = rss_kb(pid)
    os.write(fd, b"\x11")  # Ctrl+Q
    time.sleep(0.5)
    try: os.kill(pid, 9)
    except ProcessLookupError: pass
    os.waitpid(pid, 0)
    return out

def llm_latency(bench, model, runs):
    cases = json.loads((ROOT / "tests/prompts/benchmark_cases.json").read_text())["cases"]
    rows = []
    for case in cases[:runs]:
        body = {"model": model, "stream": True, "think": False, "format": bench.SCHEMA,
                "options": {"temperature": 0.3, "num_ctx": bench.NUM_CTX},
                "messages": [{"role": "system", "content": bench.system_prompt(case["mode"])}, {"role": "user", "content": case["input"]}]}
        req = urllib.request.Request(bench.BASE_URL + "/api/chat", json.dumps(body).encode(), {"Content-Type": "application/json"})
        t0, ttft, tokens, last = time.time(), None, 0, {}
        with urllib.request.urlopen(req, timeout=600) as r:
            for line in r:
                d = json.loads(line)
                if ttft is None and d.get("message", {}).get("content"): ttft = time.time() - t0
                last = d
        rows.append({"ttft_s": ttft, "total_s": time.time() - t0, "tok_s": last["eval_count"] / (last["eval_duration"] / 1e9)})
    return rows

if __name__ == "__main__":
    ap = argparse.ArgumentParser()
    ap.add_argument("--model", default="qwen3:8b")
    ap.add_argument("--binary", default=str(ROOT / "target/release/english-agent"))
    ap.add_argument("--no-llm", action="store_true")
    ap.add_argument("--audio", action="store_true", help="measure only the speech engines")
    a = ap.parse_args()
    if a.audio:
        with tempfile.TemporaryDirectory() as tmp:
            print(json.dumps(audio_metrics(tmp), indent=1))
        sys.exit(0)
    bench = load_bench()
    with tempfile.TemporaryDirectory() as tmp:
        cfg = f"{tmp}/config.toml"
        open(cfg, "w").write(f'[llm]\nmodel = "{a.model}"\n[memory]\nvault_path = ""\n')
        env = env_for(tmp)
        res = {"binary_bytes": os.path.getsize(a.binary)}
        runs = [cli(a.binary, cfg, ["session", "list"], env) for _ in range(5)]
        res["cli_start_ms_median"] = statistics.median(r[0] for r in runs)
        res["cli_peak_rss_kb"] = runs[-1][1]
        res["tui"] = tui(a.binary, cfg, env, a.model, chat=not a.no_llm)
    if not a.no_llm:
        gpu0 = gpu_mb()
        rows = llm_latency(bench, a.model, 9)
        res["llm"] = {"n": len(rows), "ttft_s_median": statistics.median(r["ttft_s"] for r in rows), "ttft_s_max": max(r["ttft_s"] for r in rows),
                      "total_s_median": statistics.median(r["total_s"] for r in rows), "tok_s_median": statistics.median(r["tok_s"] for r in rows),
                      "gpu_mb_before": gpu0, "gpu_mb_after": gpu_mb(),
                      "ollama_ps": subprocess.run(["ollama", "ps"], capture_output=True, text=True).stdout.strip().splitlines()}
    print(json.dumps(res, indent=1))
