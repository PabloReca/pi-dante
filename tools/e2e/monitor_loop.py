#!/usr/bin/env python3
"""Listening from the web, end to end, and what it does to the main audio.

Device B sends its oscillator (997 Hz, -9 dBFS) to A, which records what it receives. Through
A's web: listen to an input and an output, take over from another listener, and abuse it (a
browser that never reads, a client of the monitor socket that never reads, the web frozen). The
recording of A must have no glitches before, during or after; the listened audio must be the
tone, 24 bits, without gaps.

Usage: monitor_loop.py <target/release> [interface]. Uses a simulated clock.
"""
import array, base64, http.cookiejar, json, math, os, pathlib, signal, socket, struct, subprocess, sys, tempfile, time, urllib.request

BIN = pathlib.Path(sys.argv[1]).resolve()
IFACE = sys.argv[2] if len(sys.argv) > 2 else "eth0"
D = pathlib.Path(tempfile.mkdtemp())
ENV = {**os.environ, "HOME": str(D)}
PORT = 8811
HZ, RATE, LEVEL = 997.0, 48000, 10 ** (-9 / 20)
procs = []


def start(name, *args):
    p = subprocess.Popen([str(a) for a in args], env=ENV, cwd=D, stdout=open(D / f"{name}.log", "a"), stderr=subprocess.STDOUT)
    procs.append(p)
    return p


def until(what, f, seconds=40):
    end = time.time() + seconds
    while time.time() < end:
        try:
            if f():
                print("ok:", what, flush=True)
                return
        except (OSError, TypeError, KeyError):
            pass
        time.sleep(0.5)
    raise SystemExit(f"timed out: {what}")


class Web:
    def __init__(self):
        self.jar = http.cookiejar.CookieJar()
        self.web = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(self.jar))

    def call(self, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        r = urllib.request.Request(f"http://127.0.0.1:{PORT}{path}", data, {"content-type": "application/json"})
        with self.web.open(r, timeout=8) as f:
            return json.load(f)

    def cookie(self):
        return "; ".join(f"{c.name}={c.value}" for c in self.jar)


class Ws:
    """The least WebSocket client that works: text out (masked), frames in."""

    def __init__(self, path, cookie, read=True):
        self.s = socket.create_connection(("127.0.0.1", PORT), timeout=10)
        key = base64.b64encode(os.urandom(16)).decode()
        self.s.sendall((f"GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{PORT}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\n"
                        f"Sec-WebSocket-Key: {key}\r\nSec-WebSocket-Version: 13\r\nCookie: {cookie}\r\n"
                        f"User-Agent: Mozilla/5.0 (X11; Linux x86_64) Chrome/141.0 Safari/537.36\r\n\r\n").encode())
        head = b""
        while b"\r\n\r\n" not in head:
            head += self.s.recv(1)
        assert head.startswith(b"HTTP/1.1 101"), head
        if not read:
            # Takes as little as the kernel allows and then stops reading.
            self.s.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)

    def _exact(self, n):
        b = b""
        while len(b) < n:
            c = self.s.recv(n - len(b))
            if not c:
                raise EOFError
            b += c
        return b

    def recv(self):
        """(opcode, payload)"""
        h = self._exact(2)
        n = h[1] & 127
        if n == 126:
            n = struct.unpack(">H", self._exact(2))[0]
        elif n == 127:
            n = struct.unpack(">Q", self._exact(8))[0]
        return h[0] & 15, self._exact(n)

    def send(self, obj):
        data, mask = json.dumps(obj).encode(), os.urandom(4)
        assert len(data) < 126
        self.s.sendall(bytes([0x81, 0x80 | len(data)]) + mask + bytes(b ^ mask[i % 4] for i, b in enumerate(data)))

    def listen(self, seconds):
        """Audio blocks for this long, acknowledging them like the browser. Returns (blocks, texts)."""
        blocks, texts, end = [], [], time.time() + seconds
        while time.time() < end:
            op, p = self.recv()
            if op == 2:
                kind, ch, flags, _, seq, pos = struct.unpack("<BBBBIQ", p[:16])
                s = p[16:]
                samples = [int.from_bytes(s[i:i + 3], "little", signed=True) for i in range(0, len(s), 3)]
                blocks.append((seq, pos, flags, ch, samples))
                try:
                    self.send({"type": "ack", "seq": seq})
                except OSError:
                    pass  # closed by the Pi; what it sent before is still read
            elif op == 1:
                texts.append(json.loads(p))
            elif op == 8:
                texts.append({"close": struct.unpack(">H", p[:2])[0]})
                break
        return blocks, texts

    def close(self):
        self.s.close()


def tone_check(name, x, level, scale):
    """The tone at its level. Returns the positions of bad samples."""
    peak = max(map(abs, x))
    k = 2 * math.cos(2 * math.pi * HZ / RATE)
    bad = [i for i in range(1, len(x) - 1) if abs(x[i + 1] + x[i - 1] - k * x[i]) > peak * 1e-4 + 1024 / scale]
    for i in bad[:4]:
        print(f"  around {i}: {list(x[max(0, i - 3):i + 4])}", flush=True)
    print(f"{name}: {len(x) / RATE:.1f} s, peak {peak / (2**31 / scale) :.4f}, glitches {len(bad)} {bad[:5]}", flush=True)
    assert abs(peak / (2**31 / scale) - level) < 0.001, f"{name}: level"
    return bad


LATE_BLOCKS = []


def check_listened(name, blocks, channel, level):
    """Every block, in order. Audio may be wrong only in blocks marked late (bit 1) or after a
    gap (bit 0): the monitor may lose audio, but never without saying so."""
    seqs = [b[0] for b in blocks]
    assert seqs == list(range(seqs[0], seqs[0] + len(seqs))), f"{name}: blocks missing"
    marked = {i for i, b in enumerate(blocks) if b[2]}
    contiguous = all(b[1] == blocks[0][1] + 480 * i for i, b in enumerate(blocks))
    assert contiguous or marked, f"{name}: positions jump without a mark"
    LATE_BLOCKS.append(len(marked))
    x = [s for b in blocks for s in b[4][channel::b[3]]]
    if level == 0:
        assert max(map(abs, x)) == 0, f"{name}: should be silent"
        print(f"{name}: silent, {len(x) / RATE:.1f} s", flush=True)
        return
    bad = tone_check(name, x, level, 256)
    # A bad sample at the edge of a block can show in the next one too (3-sample check).
    unmarked = [i for i in bad if not ({i // 480, (i - 1) // 480, (i + 1) // 480} & marked)]
    print(f"{name}: {len(marked)} blocks marked late or after a gap; glitches outside them: {len(unmarked)}", flush=True)
    assert not unmarked, f"{name}: audio wrong without a mark"


def cpu(pid):
    """Seconds of CPU per thread name."""
    out = {}
    for t in pathlib.Path(f"/proc/{pid}/task").iterdir():
        try:
            stat = (t / "stat").read_text()
        except OSError:
            continue
        name = stat[stat.index("(") + 1 : stat.rindex(")")]
        f = stat[stat.rindex(")") + 2 :].split()
        out[name] = out.get(name, 0) + (int(f[11]) + int(f[12])) / os.sysconf("SC_CLK_TCK")
    return out


def cpu_percent(before, after, seconds):
    return {k: 100 * (v - before.get(k, 0)) / seconds for k, v in after.items()}


def recorded(start=0):
    data = (D / "rx.raw").read_bytes()
    x = array.array("i")
    x.frombytes(data[: len(data) // 8 * 8])
    return x[0::2][start:]


def main():
    for n, other, tone, pid, port in (("a", "b", "false", 101, 14400), ("b", "a", "true", 102, 14500)):
        (D / f"state-{n}").mkdir()
        subs = "".join(f'[[subscriptions]]\nrx = {i}\nchannel = "0{i}"\ndevice = "pdtest-{other}"\n' for i in (1, 2))
        (D / f"{n}.toml").write_text(
            f'name = "pdtest-{n}"\ninterface = "{IFACE}"\ndevice = ""\ntone = {tone}\ntone_hz = {HZ}\n'
            f'clock_path = "{D}/clock"\ncontrol_socket = "{D}/{n}.sock"\nmonitor_socket = "{D}/{n}-monitor.sock"\n'
            f'state_dir = "{D}/state-{n}"\ninferno = {{ PROCESS_ID = "{pid}", ALT_PORT = "{port}" }}\n{subs}')
    subprocess.run([BIN / "pi-dante", "set-password", "--file", D / "pw"], input="correct horse\n", text=True, check=True)
    start("clock", BIN / "pi-dante", "lab-clock", "--socket", D / "clock")
    time.sleep(1)
    a = start("a", BIN / "pi-dante", "audio", "--config", D / "a.toml", "--record", D / "rx.raw")
    b = start("b", BIN / "pi-dante", "audio", "--config", D / "b.toml")
    web = start("web", BIN / "pi-dante", "web", "--listen", f"127.0.0.1:{PORT}", "--audio-socket", D / "a.sock",
                "--clock-socket", D / "none.sock", "--monitor-socket", D / "a-monitor.sock", "--password-file", D / "pw")
    api = Web()
    until("a hears b's oscillator", lambda: all(abs(c["peak_db"] + 9) < 0.5 for c in api.call("/api/state")["audio"]["rx"]))
    time.sleep(3)

    # Without a password: no listening.
    try:
        Ws("/api/monitor?ch=rx1", "")
        raise SystemExit("listened without logging in")
    except AssertionError as e:
        assert b"401" in e.args[0], e
    api.call("/api/login", {"password": "correct horse"})
    cookie = api.cookie()

    before = len(recorded())
    print("--- with listeners", flush=True)
    # An input in mono: the tone, every block, 24 bits.
    first = Ws("/api/monitor?ch=rx1", cookie)
    stress = [subprocess.Popen([sys.executable, "-c", "while True: pass"]) for _ in range(int(os.environ.get("STRESS", 0)))]
    procs.extend(stress)
    t0, c0, w0 = time.time(), cpu(a.pid), cpu(web.pid)
    blocks, texts = first.listen(float(os.environ.get('FIRST', 10)))
    global cpu_listening, cpu_web
    cpu_listening, cpu_web = cpu_percent(c0, cpu(a.pid), time.time() - t0), cpu_percent(w0, cpu(web.pid), time.time() - t0)
    assert not texts, texts
    check_listened("input 1, mono", blocks, 0, LEVEL)
    assert api.call("/api/state")["audio"]["monitor"]["who"] == "Chrome · Linux (127.0.0.1)"

    # Someone else takes over: the first one is told who, and closed.
    second = Ws("/api/monitor?ch=rx2,tx1", cookie)
    _, texts = first.listen(5)
    assert texts[0]["type"] == "taken" and texts[0]["who"] == "Chrome · Linux (127.0.0.1)" and texts[-1] == {"close": 4002}, texts
    blocks, _ = second.listen(8)
    check_listened("left: input 2", blocks, 0, LEVEL)
    check_listened("right: output 1 (A sends silence)", blocks, 1, 0)
    second.close()

    # An output: A's oscillator on output 2 only.
    api.call("/api/control", {"cmd": "set_tone", "on": True, "channels": [2]})
    out = Ws("/api/monitor?ch=tx2,tx1", cookie)
    out.listen(1)
    blocks, _ = out.listen(8)
    check_listened("left: output 2 (oscillator)", blocks, 0, LEVEL)
    check_listened("right: output 1", blocks, 1, 0)
    out.close()
    api.call("/api/control", {"cmd": "set_tone", "on": False})

    # Abuse: a browser that never reads, then a monitor socket client that never reads, then
    # the web frozen while someone listens.
    stuck = Ws("/api/monitor?ch=rx1,rx2", cookie, read=False)
    time.sleep(10)
    m = api.call("/api/state")["audio"]["monitor"]
    print("browser that never reads:", m, flush=True)
    stuck.close()
    raw = socket.socket(socket.AF_UNIX)
    raw.setsockopt(socket.SOL_SOCKET, socket.SO_RCVBUF, 4096)
    raw.connect(str(D / "a-monitor.sock"))
    raw.sendall(json.dumps({"channels": [{"dir": "rx", "n": 1}, {"dir": "rx", "n": 2}], "who": "stuck"}).encode() + b"\n")
    time.sleep(10)
    m = api.call("/api/state")["audio"]["monitor"]
    print("monitor client that never reads:", m, flush=True)
    assert m["who"] == "stuck" and m["dropped"] > 500, m
    raw.close()
    frozen = Ws("/api/monitor?ch=rx1", cookie)
    frozen.listen(2)
    web.send_signal(signal.SIGSTOP)
    time.sleep(5)
    web.send_signal(signal.SIGCONT)
    frozen.listen(3)
    frozen.close()
    time.sleep(1)
    during = len(recorded())
    print("--- without listeners again", flush=True)
    time.sleep(10)
    assert a.poll() is None and b.poll() is None, "a daemon died"

    # The main audio: the same before, during and after.
    x = recorded()
    first_tone = next(i for i, v in enumerate(x) if abs(v) > 1e6)
    glitches = [len(tone_check(name, x[s:e], LEVEL, 1)) for name, s, e in (
        ("main audio without listeners", first_tone + RATE, before),
        ("main audio while listening and abused", before, during),
        ("main audio after", during, len(x) - RATE // 10))]
    lags = sum("tx lag" in (D / f"{n}.log").read_text() for n in "ab")
    print(f"tx lag messages: {lags}", flush=True)
    print(f"blocks marked late per listen: {LATE_BLOCKS}", flush=True)
    for name, d in (("audio service", cpu_listening), ("web", cpu_web)):
        print(f"CPU while listening, {name}: " + ", ".join(f"{k} {v:.2f} %" for k, v in sorted(d.items(), key=lambda kv: -kv[1]) if v >= 0.01), flush=True)
    assert glitches == [0, 0, 0] and lags == 0
    print("monitor test passed")


try:
    main()
except BaseException:
    for f in sorted(D.glob("*.log")):
        print("---", f.name, "\n" + f.read_text()[-3000:])
    raise
finally:
    for p in procs:
        try:
            p.send_signal(signal.SIGCONT)
        except OSError:
            pass
        p.kill()
