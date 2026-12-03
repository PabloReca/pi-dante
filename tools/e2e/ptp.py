#!/usr/bin/env python3
"""Two network namespaces as two machines: one gives the PTPv1 clock, the other follows it with
the normal clock service, and a tone goes from one to the other. Usage (root): ptp.py <target/release>
"""
import array, json, math, os, pathlib, socket, subprocess, sys, tempfile, time

BIN = pathlib.Path(sys.argv[1]).resolve() / "pi-dante"
D = pathlib.Path(tempfile.mkdtemp())
procs = []


def sh(c):
    subprocess.run(c, shell=True, check=True)


def start(name, ns, *args):
    env = {**os.environ, "HOME": str(D / ns), "RUST_LOG": "info"}
    p = subprocess.Popen(["ip", "netns", "exec", ns, str(BIN), *map(str, args)], env=env, cwd=D, stdout=open(D / f"{name}.log", "a"), stderr=subprocess.STDOUT)
    procs.append(p)
    return p


def clock(path):
    with socket.socket(socket.AF_UNIX) as s:
        s.settimeout(3)
        s.connect(str(path))
        out = b""
        while b := s.recv(65536):
            out += b
    i = json.loads(out)["instance"]
    return i["port_ds"][0]["port_state"], i["current_ds"]["offset_from_master"] / 2**32


def until(what, f, seconds=60):
    end = time.time() + seconds
    while time.time() < end:
        try:
            if f():
                print("ok:", what, flush=True)
                return
        except (OSError, IndexError, KeyError, ValueError):
            pass
        time.sleep(0.5)
    raise SystemExit(f"timed out: {what}")


def main():
    for i, ns in ((1, "pd1"), (2, "pd2")):
        sh(f"ip netns del {ns} 2>/dev/null || true; ip netns add {ns}; ip -n {ns} link set lo up")
        (D / ns).mkdir()
    sh("ip link add pdv1 netns pd1 type veth peer name pdv2 netns pd2")
    for i in (1, 2):
        sh(f"ip -n pd{i} link set pdv{i} address 00:16:3e:00:00:0{i}; ip -n pd{i} addr add 10.8.0.{i}/24 dev pdv{i}; ip -n pd{i} link set pdv{i} up; ip -n pd{i} route add default via 10.8.0.{3 - i}")
    lead = start("lead", "pd1", "lead", "--interface", "pdv1", "--socket", D / "c1", "--status-socket", D / "s1")
    # Before leading, it listens for a few seconds: the web must still get a state then.
    until("the leader says it is listening", lambda: clock(D / "s1")[0] == "Listening", 3)
    (D / "clock.toml").write_text(
        f'slave-only = true\npriority1 = 255\npriority2 = 255\nvirtual-system-clock = true\nvirtual-system-clock-base = "monotonic_raw"\n'
        f'usrvclock-export = true\nusrvclock-path = "{D}/c2"\n[[port]]\ninterface = "pdv2"\nnetwork-mode = "ipv4"\nhardware-clock = "none"\n'
        f'protocol-version = "PTPv1"\n[observability]\nobservation-path = "{D}/s2"\n')
    start("follow", "pd2", "clock", "--config", D / "clock.toml")
    until("follower found the leader", lambda: clock(D / "s2")[0] == "Slave")
    until("leader reports its state", lambda: clock(D / "s1")[0] == "Master")
    time.sleep(20)
    offsets = []
    for _ in range(30):
        offsets.append(clock(D / "s2")[1])
        time.sleep(0.3)
    print(f"offset: worst {max(map(abs, offsets)) / 1000:.1f} us")
    assert max(map(abs, offsets)) < 300_000, offsets

    # 2 sends its oscillator, 1 records it: the audio follows the network clock across machines.
    for i, tone, other in ((1, "false", 2), (2, "true", 1)):
        subs = ", ".join(f'{{ rx = {c}, channel = "0{c}", device = "pt-{other}" }}' for c in (1, 2))
        (D / f"a{i}.toml").write_text(
            f'name = "pt-{i}"\ninterface = "pdv{i}"\ndevice = ""\ntone = {tone}\ntone_hz = 997.0\nclock_path = "{D}/c{i}"\n'
            f'control_socket = "{D}/a{i}.sock"\nstate_dir = "{D}/pd{i}"\nsubscriptions = [{subs}]\n')
    start("a1", "pd1", "audio", "--config", D / "a1.toml", "--record", D / "rx.raw")
    start("a2", "pd2", "audio", "--config", D / "a2.toml")
    time.sleep(45)

    second = start("lead2", "pd2", "lead", "--interface", "pdv2", "--socket", D / "c3", "--status-socket", D / "s3")
    until("a second leader gives way", lambda: second.poll() == 0, 15)
    assert lead.poll() is None and clock(D / "s2")[0] == "Slave"

    raw = (D / "rx.raw").read_bytes()
    x = array.array("i")
    x.frombytes(raw[: len(raw) // 8 * 8])
    left = x[0::2]
    first = next((i for i, v in enumerate(left) if abs(v) > 1e6), None)
    assert first is not None, "no tone arrived"
    s = left[first + 48000 * 3 : first + 48000 * 28]
    peak, k = max(map(abs, s)), 2 * math.cos(2 * math.pi * 997 / 48000)
    bad = [i for i in range(1, len(s) - 1) if abs(s[i + 1] + s[i - 1] - k * s[i]) > peak * 1e-3]
    print(f"audio: peak {peak / 2**31:.4f}, {len(s) / 48000:.0f} s, {len(bad)} glitches {bad[:5]}")
    assert len(s) >= 48000 * 20 and abs(peak / 2**31 - 10**(-9 / 20)) < 0.002 and not bad
    print("PTP test passed")


try:
    main()
except BaseException:
    for f in sorted(D.glob("*.log")):
        print("---", f.name, "\n" + f.read_text()[-2500:])
    raise
finally:
    for p in procs:
        p.kill()
    for ns in ("pd1", "pd2"):
        subprocess.run(["ip", "netns", "del", ns], stderr=subprocess.DEVNULL)
