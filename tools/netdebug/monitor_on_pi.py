#!/usr/bin/env python3
"""Measure monitor mode on a real Pi: the same minutes without and with someone listening.

Without listening, then listening to the given channels through the web (like a browser), it
compares what the main audio reports: USB dropouts and resyncs, transmit lag and other errors in
the logs, and processor load. For the listening part it also counts the monitor's own blocks:
missing, read late (see crates/audio/engine/src/tap.rs) and dropped by the Pi.

Usage: PI_IP=<address[:port]> monitor_on_pi.py [minutes, default 10] [channels, default rx1,tx1]
Asks for the web password. Needs nothing on the Pi but pi-dante 0.7 or newer.
"""
import base64, getpass, http.cookiejar, json, os, socket, struct, sys, time, urllib.error, urllib.request

PI = os.environ.get("PI_IP") or sys.exit("set PI_IP to the address of the Pi")
MINUTES = float(sys.argv[1]) if len(sys.argv) > 1 else 10
CHANNELS = sys.argv[2] if len(sys.argv) > 2 else "rx1,tx1"
jar = http.cookiejar.CookieJar()
web = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(jar))


def call(path, body=None):
    data = None if body is None else json.dumps(body).encode()
    r = urllib.request.Request(f"http://{PI}{path}", data, {"content-type": "application/json"})
    with web.open(r, timeout=10) as f:
        return json.load(f)


def snapshot():
    """Counters the main audio reports, and the load."""
    s = call("/api/state")
    usb = (s["audio"] or {}).get("usb") or {}
    count = {f"usb {k} {x}": usb[k][x] for k in ("capture", "playback") if k in usb for x in ("xruns", "resyncs")}
    return count, (s["system"].get("load") or [0])[0], s["audio"]


def errors(since):
    try:
        lines = call(f"/api/logs?since={since}&limit=5000")["lines"]
    except urllib.error.HTTPError:
        return None, None, ["(the logs cannot be read here)"]
    bad = [l for l in lines if l["level"] in ("error", "warn") and l["service"] in ("audio", "clock")]
    return len([l for l in bad if "tx lag" in l["message"]]), len(bad), [l["message"][:120] for l in bad[-5:]]


def period(name, listen):
    start, (before, _, _) = time.time(), snapshot()
    loads, stats = [], {"blocks": 0, "missing": 0, "marked": 0}
    ws = connect() if listen else None
    last_seq, end, next_poll = None, start + MINUTES * 60, 0
    while time.time() < end:
        if time.time() >= next_poll:
            _, load, audio = snapshot()
            loads.append(load)
            next_poll = time.time() + 10
            m = (audio or {}).get("monitor")
            print(f"  {name}: {int(time.time() - start)} s, load {load:.2f}" + (f", monitor {m}" if listen else ""), flush=True)
        if not ws:
            time.sleep(1)
            continue
        op, p = recv(ws)
        if op == 2:
            seq, flags = struct.unpack("<I", p[4:8])[0], p[2]
            stats["blocks"] += 1
            stats["missing"] += 0 if last_seq is None else (seq - last_seq - 1) & 0xFFFFFFFF
            stats["marked"] += 1 if flags & 3 else 0
            last_seq = seq
            send(ws, {"type": "ack", "seq": seq})
        elif op == 8:
            raise SystemExit(f"the Pi closed the connection: {p[:2].hex()} {p[2:].decode(errors='replace')}")
    after, _, audio = snapshot()
    if ws:
        ws.close()
    lag, bad, last = errors(start)
    out = {k: after.get(k, 0) - v for k, v in before.items()}
    out.update({"tx lag": lag, "warnings and errors": bad, "load (1 min avg)": round(sum(loads) / max(1, len(loads)), 2)})
    if listen:
        out.update({f"monitor {k}": v for k, v in stats.items()})
        out["monitor late (Pi's count)"] = ((audio or {}).get("monitor") or {}).get("late")
    return out, last


def connect():
    host, _, port = PI.partition(":")
    s = socket.create_connection((host, int(port or 80)), timeout=10)
    key = base64.b64encode(os.urandom(16)).decode()
    cookie = "; ".join(f"{c.name}={c.value}" for c in jar)
    s.sendall((f"GET /api/monitor?ch={CHANNELS} HTTP/1.1\r\nHost: {PI}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
               f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nCookie: {cookie}\r\n"
               f"User-Agent: monitor_on_pi.py\r\n\r\n").encode())
    head = b""
    while b"\r\n\r\n" not in head:
        head += s.recv(1)
    if not head.startswith(b"HTTP/1.1 101"):
        raise SystemExit(head.decode(errors="replace").splitlines()[0])
    return s


def exact(s, n):
    b = b""
    while len(b) < n:
        c = s.recv(n - len(b))
        if not c:
            raise SystemExit("connection lost")
        b += c
    return b


def recv(s):
    h = exact(s, 2)
    n = h[1] & 127
    n = struct.unpack(">H", exact(s, 2))[0] if n == 126 else struct.unpack(">Q", exact(s, 8))[0] if n == 127 else n
    return h[0] & 15, exact(s, n)


def send(s, obj):
    data, mask = json.dumps(obj).encode(), os.urandom(4)
    s.sendall(bytes([0x81, 0x80 | len(data)]) + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))


def main():
    for attempt in range(3):
        try:
            call("/api/login", {"password": getpass.getpass(f"web password of {PI}: ")})
            break
        except urllib.error.HTTPError as e:
            if e.code == 403:
                sys.exit("no web password is set on the Pi: sudo pi-dante set-password")
            if e.code == 429:
                sys.exit("too many attempts: wait a minute")
            print("wrong password" if e.code == 401 else f"login failed: {e.code}")
    else:
        sys.exit("not logged in")
    print(f"{MINUTES:g} min without listening, then {MINUTES:g} min listening to {CHANNELS}", flush=True)
    results = [period("without", False), period("listening", True)]
    print()
    for (name, (r, last)) in zip(("without listening", "listening"), results):
        print(f"{name}: " + ", ".join(f"{k} {v}" for k, v in r.items()))
        for line in last:
            print(f"    {line}")
    a, b = results[0][0], results[1][0]
    same = all((b.get(k) or 0) <= (a.get(k) or 0) for k in a if k.startswith("usb") or k in ("tx lag", "warnings and errors"))
    print("\nRESULT:", "the main audio reported nothing more while listening" if same else "MORE PROBLEMS WHILE LISTENING: look above")


main()
