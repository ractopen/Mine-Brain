#!/usr/bin/env bash
# Ultra-compact (<150 tokens) live digest for Mine-Brain WS2 — zero raw JSON bloat.
set -euo pipefail
HCTL="${HORIZON_CTL:-$HOME/.local/share/horizon-launcher/versions/nightly-2026-11-15-280c0ed/horizon-ctl}"
SOCK="${HORIZON_SOCK:-/run/user/1000/horizon-ws2.sock}"
STATE_DIR="$HOME/.local/state/horizon-mine/datasets"
SHA="$(cat /tmp/mb-ci/.sha 2>/dev/null || echo unknown)"

python3 - "$HCTL" "$SOCK" "$STATE_DIR" "$SHA" <<'PY'
import json, os, subprocess, sys

hctl, sock, sdir, sha = sys.argv[1:5]
def ctl(*args):
    out = subprocess.check_output([hctl, "--socket", sock, *args], text=True, timeout=5)
    return json.loads(out)

st = ctl("state")
inv = ctl("inventory")
p = st["player"]
pos = p["block_pos"]
held = (st.get("held") or {}).get("item", "none").replace("minecraft:", "")
armor = [a["item"].replace("minecraft:", "") for a in inv.get("armor", []) if a.get("item")]
counts = {k.replace("minecraft:", ""): v for k, v in inv.get("counts", {}).items()}
key_order = [
    "diamond", "obsidian", "blaze_rod", "ender_pearl", "ender_eye",
    "iron_ingot", "raw_iron", "coal", "cobblestone", "oak_log",
    "iron_pickaxe", "diamond_pickaxe", "iron_sword", "shield",
    "bucket", "water_bucket", "flint_and_steel", "furnace", "crafting_table",
]
items = ", ".join(f"{k}={counts[k]}" for k in key_order if counts.get(k))
foods = sum(v for k, v in counts.items() if any(f in k for f in ("beef", "pork", "mutton", "chicken", "bread", "apple", "carrot", "potato")))
log_f = os.path.join(sdir, "ws2_runner.log")
inc_f = os.path.join(sdir, "ws2_incidents.jsonl")
trace_f = os.environ.get("MINEBRAIN_TRACE_PATH") or os.path.join(sdir, "ws2_trace.jsonl")
last_task = last_err = ""
if os.path.exists(log_f):
    lines = open(log_f).read().splitlines()[-60:]
    for ln in reversed(lines):
        if not last_task and ("[TaskEngine] Running " in ln or "[TaskEngine] Completed " in ln):
            last_task = ln.strip()
        if not last_err and ("error:" in ln.lower() or "Stalled" in ln):
            last_err = ln.strip()
inc_n = sum(1 for _ in open(inc_f)) if os.path.exists(inc_f) else 0
mem_avail = next((l.split()[1] for l in open("/proc/meminfo") if l.startswith("MemAvailable:")), "0")
print(f"BIN={sha} POS={pos} HP={p['health']:.1f}/20 FOOD={p['food']}/20(inv={foods}) AIR={p['air']}/300 HELD={held} ARMOR={armor} RAM_AVAIL={int(mem_avail)//1024}MiB")
print(f"ITEMS: {items}")
print(f"TASK: {last_task or 'n/a'} | INCIDENTS={inc_n}")
if last_err:
    print(f"LAST_ERR: {last_err}")

# Automatically show last 10 trace events whenever HP dropped, stalled/oscillating, or trace has failures.
if os.path.exists(trace_f):
    raw = open(trace_f).read().splitlines()[-30:]
    evs = []
    for ln in raw:
        try:
            evs.append(json.loads(ln))
        except Exception:
            pass
    tail10 = evs[-10:]
    has_alert = p["health"] < 18.0 or any(e.get("ev") in ("hp_drop", "nav_stall", "nav_oscillate", "break_fail", "reflex") for e in tail10)
    crumbs = [e.get("pos") for e in evs if e.get("ev") == "breadcrumb"][-6:]
    if len(crumbs) >= 4:
        xs = [c[0] for c in crumbs]; zs = [c[2] for c in crumbs]
        if max(xs) - min(xs) <= 4 and max(zs) - min(zs) <= 4:
            has_alert = True
    if has_alert and tail10:
        print("TRACE_TAIL:")
        for e in tail10:
            print(f"  {e.get('ev')} st={e.get('stage')} pos={e.get('pos')} hp={e.get('hp')} held={e.get('held')} d={json.dumps(e.get('d'), separators=(',',':'))}")
PY
