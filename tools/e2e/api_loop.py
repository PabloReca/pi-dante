#!/usr/bin/env python3
"""Drive two devices through the web API: the oscillator, channel counts, routing shown but not changed.

Routing is not changed from the web, so each device subscribes to the other in its settings file.

Usage: api_loop.py <target/release> [interface]. Uses a simulated clock.
"""
import array, http.cookiejar, json, math, os, pathlib, subprocess, sys, tempfile, time, urllib.error, urllib.request

BIN = pathlib.Path(sys.argv[1]).resolve()
IFACE = sys.argv[2] if len(sys.argv) > 2 else "eth0"
D = pathlib.Path(tempfile.mkdtemp())
ENV = {**os.environ, "HOME": str(D)}
procs = []


def start(name, *args):
    p = subprocess.Popen([str(a) for a in args], env=ENV, cwd=D, stdout=open(D / f"{name}.log", "a"), stderr=subprocess.STDOUT)
    procs.append(p)
    return p


class Api:
    def __init__(self, port):
        self.url = f"http://127.0.0.1:{port}"
        self.web = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar()))

    def call(self, path, body=None):
        data = None if body is None else json.dumps(body).encode()
        r = urllib.request.Request(self.url + path, data, {"content-type": "application/json"})
        try:
            with self.web.open(r, timeout=8) as f:
                return f.status, json.load(f)
        except urllib.error.HTTPError as e:
            return e.code, e.read().decode()

    def audio(self):
        return self.call("/api/state")[1]["audio"]

    def ok(self, body):
        status, answer = self.call("/api/control", body)
        assert status == 200, (body, status, answer)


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


def main():
    for n, other, tone, pid, port in (("a", "b", "true", 101, 14400), ("b", "a", "false", 102, 14500)):
        (D / f"state-{n}").mkdir()
        subs = "".join(f'[[subscriptions]]\nrx = {i}\nchannel = "0{i}"\ndevice = "pdtest-{other}"\n' for i in (1, 2))
        (D / f"{n}.toml").write_text(
            f'name = "pdtest-{n}"\ninterface = "{IFACE}"\ndevice = ""\ntone = {tone}\ntone_hz = 997.0\n'
            f'clock_path = "{D}/clock"\ncontrol_socket = "{D}/{n}.sock"\nstate_dir = "{D}/state-{n}"\n'
            f'inferno = {{ PROCESS_ID = "{pid}", ALT_PORT = "{port}" }}\n{subs}')
    subprocess.run([BIN / "pi-dante", "set-password", "--file", D / "pw"], input="correct horse\n", text=True, check=True)

    def daemon(n):
        extra = ["--record", D / "rx.raw"] if n == "a" else []
        return start(n, BIN / "pi-dante", "audio", "--config", D / f"{n}.toml", *extra)

    daemon("a")
    b = daemon("b")
    api = {}
    for n, port in (("a", 8801), ("b", 8802)):
        start(f"web-{n}", BIN / "pi-dante", "web", "--listen", f"127.0.0.1:{port}", "--audio-socket", D / f"{n}.sock",
              "--clock-socket", D / "none.sock", "--password-file", D / "pw")
        api[n] = Api(port)

    until("status before the clock", lambda: api["a"].audio()["clock_ready"] is False)
    start("clock", BIN / "pi-dante", "lab-clock", "--socket", D / "clock")
    until("clock ready", lambda: api["a"].audio()["clock_ready"] and api["b"].audio()["clock_ready"])
    assert api["a"].call("/api/control", {"cmd": "restart"})[0] == 401
    for x in api.values():
        assert x.call("/api/login", {"password": "correct horse"})[0] == 200
    # Routing is shown, not changed, from the web.
    assert api["a"].call("/api/control", {"cmd": "subscribe", "rx": 1, "channel": "01", "device": "x"})[0] == 403
    assert api["a"].call("/api/control", {"cmd": "unsubscribe", "rx": 1})[0] == 403
    assert api["a"].call("/api/control", {"cmd": "set_channels", "rx": 65, "tx": 2})[0] == 400
    assert [c["name"] for c in api["a"].audio()["tx"]] == ["01", "02"]

    for n, other in (("a", "pdtest-b"), ("b", "pdtest-a")):
        find = lambda: next((d["channels"] for d in api[n].audio()["devices"] if d["name"] == other), [])
        until(f"{n} discovers {other}", lambda: find() == ["01", "02"])
    receiving = lambda n: all(c["source"]["state"] == "receiving" for c in api[n].audio()["rx"])
    until("both receive", lambda: receiving("a") and receiving("b"))
    peaks = lambda n: [c["peak_db"] for c in api[n].audio()["rx"]]
    until("b hears a's oscillator", lambda: all(abs(p + 9) < 0.5 for p in peaks("b")))
    assert api["b"].audio()["tone"] == {"on": False, "hz": 997.0, "dbfs": -9.0, "channels": [1, 2]}
    # Silence over the network is the 24-bit dither, far below any signal.
    silent = lambda n: all(p is None or p < -100 for p in peaks(n))
    until("a hears silence from b", lambda: silent("a"))

    # The oscillator switches at once, without a restart.
    api["b"].ok({"cmd": "set_tone", "on": True})
    assert api["b"].audio()["tone"]["on"] is True
    until("a hears b's oscillator", lambda: all(abs(p + 9) < 0.5 for p in peaks("a")), seconds=3)
    time.sleep(8)
    api["b"].ok({"cmd": "set_tone", "on": False})
    until("and silence again", lambda: silent("a"), seconds=10)
    # Only on output 2: input 2 of a gets the tone, input 1 stays silent. The choice is kept.
    api["b"].ok({"cmd": "set_tone", "on": True, "channels": [2], "dbfs": -12})
    assert api["b"].audio()["tone"]["dbfs"] == -12.0
    assert api["b"].call("/api/control", {"cmd": "set_tone", "on": True, "dbfs": 3})[0] == 400
    only_2 = lambda db: (lambda p: (p[0] is None or p[0] < -100) and abs(p[1] - db) < 0.5)(peaks("a"))
    until("only channel 2 has the tone, at the chosen level", lambda: only_2(-12), seconds=5)
    api["b"].ok({"cmd": "set_tone", "on": True, "dbfs": -9})
    until("and back to the default level", lambda: only_2(-9), seconds=5)
    api["b"].ok({"cmd": "set_tone", "on": False})
    assert api["b"].audio()["tone"]["channels"] == [2]
    until("off again", lambda: silent("a"), seconds=10)
    assert api["b"].call("/api/control", {"cmd": "set_tone", "on": True, "channels": [3]})[0] == 400
    assert b.poll() is None, "the oscillator must not restart the audio"

    api["b"].ok({"cmd": "set_channels", "rx": 2, "tx": 4})
    until("channel change stops the service", lambda: b.poll() is not None)
    daemon("b")
    until("new channel counts after the restart", lambda: [len(api["b"].audio()[k]) for k in ("rx", "tx")] == [2, 4] and receiving("b"))
    assert [c["name"] for c in api["b"].audio()["tx"]] == ["01", "02", "03", "04"]

    x = array.array("i")
    x.frombytes((D / "rx.raw").read_bytes()[:-8 & -8])
    left = x[0::2]
    first = next(i for i, v in enumerate(left) if abs(v) > 1e6)
    s = left[first + 24000 : first + 24000 + 48000 * 6]
    peak, k = max(map(abs, s)), 2 * math.cos(2 * math.pi * 997 / 48000)
    bad = sum(abs(s[i + 1] + s[i - 1] - k * s[i]) > peak * 1e-4 + 1024 for i in range(1, len(s) - 1))
    print(f"recorded tone: peak {peak / 2**31:.4f}, {len(s)} frames, {bad} glitches")
    assert bad == 0 and abs(peak / 2**31 - 10**(-9 / 20)) < 0.001
    print("API test passed")


try:
    main()
except BaseException:
    for f in sorted(D.glob("*.log")):
        print("---", f.name, "\n" + f.read_text()[-2500:])
    raise
finally:
    for p in procs:
        p.kill()
