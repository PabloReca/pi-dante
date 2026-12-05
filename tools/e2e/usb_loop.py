#!/usr/bin/env python3
"""Computer -> USB device (A) -> network -> recording on B, and B's oscillator -> network -> A -> computer.

snd-aloop stands in for the USB gadget: what one side plays, the other captures, and its clock
can be shifted. Usage (root): usb_loop.py <target/release> [interface] [ppm] [seconds] [stall_ms]
With stall_ms the daemon is frozen once; the audio must come back quickly.
With MONITOR=1 in the environment, someone listens all along to A's input 1 (which the USB
playback takes) and output 1 (from the computer): the main audio must not change, and the
listened audio must be the tone wherever it is not marked late.
"""
import array, json, math, os, pathlib, signal, socket, struct, subprocess, sys, tempfile, threading, time

BIN = pathlib.Path(sys.argv[1]).resolve()
IFACE = sys.argv[2] if len(sys.argv) > 2 else "eth0"
PPM = int(sys.argv[3]) if len(sys.argv) > 3 else 0
SECONDS = int(sys.argv[4]) if len(sys.argv) > 4 else 60
STALL = int(sys.argv[5]) if len(sys.argv) > 5 else 0
MONITOR = os.environ.get("MONITOR") == "1"
MAX_GAP = 0.5  # seconds of disturbed audio after a stall
D = pathlib.Path(tempfile.mkdtemp())
ENV = {**os.environ, "HOME": str(D), "RUST_LOG": "info"}
procs = []
HZ, RATE = 997.0, 48000


def start(name, *args):
    p = subprocess.Popen([str(a) for a in args], env=ENV, cwd=D, stdout=open(D / f"{name}.log", "a"), stderr=subprocess.STDOUT)
    procs.append(p)
    return p


def check(x, name, level):
    """The tone must be there, at its level (1 is full scale), without jumps."""
    first = next((i for i, v in enumerate(x) if abs(v) > 1e6), None)
    assert first is not None, f"{name}: no tone, peak {max(map(abs, x), default=0)}"
    # Skip the acquisition of the clock difference.
    s = x[first + RATE * 20 : len(x) - RATE]
    peak = max(map(abs, s))
    k = 2 * math.cos(2 * math.pi * HZ / RATE)
    worst = [abs(s[i + 1] + s[i - 1] - k * s[i]) / peak for i in range(1, len(s) - 1)]
    bad = [i for i, w in enumerate(worst) if w > 1e-3]
    print(f"{name}: peak {peak / 2**31:.4f}, {len(s) / RATE:.0f} s, worst step {max(worst):.1e}, {len(bad)} glitches {bad[:5]}", flush=True)
    if STALL:
        gap = (bad[-1] - bad[0]) / RATE if bad else 0
        print(f"{name}: disturbed for {gap:.3f} s", flush=True)
        return bool(bad) and gap < MAX_GAP and abs(peak / 2**31 - level) < 0.05
    return not bad and abs(peak / 2**31 - level) < 0.002


def listen(path, blocks, stop):
    """Read the monitor socket of A: input 1 left, output 1 right."""
    s = socket.socket(socket.AF_UNIX)
    s.connect(str(path))
    s.sendall(json.dumps({"channels": [{"dir": "rx", "n": 1}, {"dir": "tx", "n": 1}], "who": "usb_loop"}).encode() + b"\n")
    f = s.makefile("rb")
    assert f.readline().strip() == b"{}"
    # Only kept here; decoding while the audio runs would load the machine that plays the
    # computer's part (aplay, arecord) and cause its own dropouts.
    while not stop.is_set():
        n = struct.unpack("<I", f.read(4))[0]
        blocks.append(f.read(n))


def decode(frames):
    out = []
    for frame in frames:
        _, ch, flags, _, seq, pos = struct.unpack("<BBBBIQ", frame[:16])
        x = frame[16:]
        out.append((seq, pos, flags, [int.from_bytes(x[i:i + 3], "little", signed=True) for i in range(0, len(x), 3)]))
    return out


def check_listened(blocks, channel, level):
    """The tone, except in blocks marked late or after a gap (the monitor may lose audio, but
    must say so). Returns the number of marked blocks."""
    seqs = [b[0] for b in blocks]
    assert seqs == list(range(seqs[0], seqs[0] + len(seqs))), "listened blocks missing"
    marked = {i for i, b in enumerate(blocks) if b[2]}
    x = [s for b in blocks for s in b[3][channel::2]]
    first = next(i for i, v in enumerate(x) if abs(v) > 1e4)
    start = (first // 480 + RATE * 20 // 480) * 480  # after the clock difference is learned
    s = x[start:]
    peak = max(map(abs, s))
    k = 2 * math.cos(2 * math.pi * HZ / RATE)
    bad = [start + i for i in range(1, len(s) - 1) if abs(s[i + 1] + s[i - 1] - k * s[i]) / peak > 1e-3]
    unmarked = [i for i in bad if not ({i // 480, (i - 1) // 480, (i + 1) // 480} & marked)]
    name = "listened input 1" if channel == 0 else "listened output 1"
    print(f"{name}: {len(s) / RATE:.0f} s, peak {peak / 2**23:.4f}, {len(marked)} blocks marked late, {len(bad)} glitches, {len(unmarked)} unmarked", flush=True)
    assert not unmarked and abs(peak / 2**23 - level) < 0.002, name
    return len(marked)


def main():
    subprocess.run(["modprobe", "snd-aloop", "index=7", "id=Loop", "pcm_substreams=1"], check=True)
    for n, local, pid, port, other in (("a", 'device = "hw:Loop,0,0"', 101, 14400, "b"), ("b", f'device = ""\ntone = true\ntone_hz = {HZ}', 102, 14500, "a")):
        subs = ", ".join(f'{{ rx = {i}, channel = "0{i}", device = "pdtest-{other}" }}' for i in (1, 2))
        (D / f"{n}.toml").write_text(
            f'name = "pdtest-{n}"\ninterface = "{IFACE}"\n{local}\nclock_path = "{D}/clock"\n'
            f'control_socket = "{D}/{n}.sock"\nmonitor_socket = "{D}/{n}-monitor.sock"\nstate_dir = "{D}"\n'
            f'inferno = {{ PROCESS_ID = "{pid}", ALT_PORT = "{port}" }}\nsubscriptions = [{subs}]\n')
    frames = RATE * (SECONDS + 30)
    tone = array.array("i")
    for i in range(frames):
        v = int(math.sin(2 * math.pi * HZ / RATE * i) * 0.1 * (2**31 - 1))
        tone.append(v)
        tone.append(v)
    (D / "tone.raw").write_bytes(tone.tobytes())
    raw = ["-t", "raw", "-f", "S32_LE", "-c", "2", "-r", str(RATE), "--period-size", "480", "--buffer-size", "4800"]
    start("clock", BIN / "pi-dante", "lab-clock", "--socket", D / "clock")
    time.sleep(1)
    start("b", BIN / "pi-dante", "audio", "--config", D / "b.toml", "--record", D / "b.raw")
    a = start("a", BIN / "pi-dante", "audio", "--config", D / "a.toml")
    time.sleep(8)
    print(subprocess.run(["amixer", "-c", "Loop", "controls"], capture_output=True, text=True).stdout)
    # 100000 is the nominal rate, so one step is 10 ppm.
    for dev in (0, 1):
        subprocess.run(["amixer", "-q", "-c", "Loop", "cset", f"iface=PCM,name='PCM Rate Shift 100000',device={dev}", str(100000 + PPM // 10)])
    # The computer appears only now; the network side has been running all along.
    start("aplay", "aplay", "-q", "-D", "hw:Loop,1,0", *raw, D / "tone.raw")
    rec = start("arecord", "arecord", "-q", "-D", "hw:Loop,1,0", *raw, "-d", SECONDS + 25, D / "out.raw")
    listened, stop = [], threading.Event()
    if MONITOR:
        threading.Thread(target=listen, args=(D / "a-monitor.sock", listened, stop), daemon=True).start()
    if STALL:
        time.sleep(25 + SECONDS / 2)
        a.send_signal(signal.SIGSTOP)
        time.sleep(STALL / 1000)
        a.send_signal(signal.SIGCONT)
    rec.wait(SECONDS + 60)
    stop.set()
    assert a.poll() is None, "the daemon died"
    def frames(path):
        x = array.array("i")
        try:
            data = path.read_bytes()
        except OSError:
            # ENODATA reading a growing file over 9p (vm.sh now puts /tmp in memory): say what
            # the file was on, if it ever happens again.
            subprocess.run(f"findmnt -T {path}; stat {path}; dmesg | tail -20", shell=True)
            raise
        x.frombytes(data[: len(data) // 8 * 8])
        return x

    # B's recording is read while the computer still plays, so it has no silence at the end.
    to_net, to_computer = frames(D / "b.raw"), frames(D / "out.raw")
    ok = True
    # The computer plays at -20 dBFS; the oscillator of B is at its default, -9 dBFS.
    for name, x, level in (("computer to network", to_net, 0.1), ("network to computer", to_computer, 10 ** (-9 / 20))):
        ok &= check(x[0::2], f"{name}, left", level) & check(x[1::2], f"{name}, right", level)
    if MONITOR:
        # Input 1 is B's oscillator; output 1 is what the computer plays (-20 dBFS).
        listened = decode(listened)
        check_listened(listened, 0, 10 ** (-9 / 20))
        check_listened(listened, 1, 0.1)
    log = (D / "a.log").read_text()
    print("\n".join(l for l in log.splitlines() if "capture" in l or "playback" in l)[-2500:])
    assert ok
    print("USB test passed")


try:
    main()
except BaseException:
    for f in sorted(D.glob("*.log")):
        print("---", f.name, "\n" + f.read_text()[-2500:])
    raise
finally:
    for p in procs:
        p.kill()
