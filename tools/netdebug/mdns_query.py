import os
import socket, struct, sys, re
ip = sys.argv[1]
def q(name, t=12):
    b = b"".join(bytes([len(x)]) + x.encode() for x in name.split(".")) + b"\0"
    return struct.pack(">HHHHHH", 0x1234, 0, 1, 0, 0, 0) + b + struct.pack(">HH", t, 0x8001)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM); s.settimeout(2)
s.bind((os.environ["PI_IP"], 0))
names = set()
for n in ["_netaudio-arc._udp.local", "_netaudio-cmc._udp.local", "_netaudio-dbc._udp.local",
          ".".join(reversed(ip.split("."))) + ".in-addr.arpa"]:
    s.sendto(q(n), (ip, 5353))
    try:
        d, _ = s.recvfrom(9000)
        names.update(m.decode(errors="replace") for m in re.findall(rb"[\x20-\x7e]{4,}", d[12:]))
    except socket.timeout:
        print("no answer to", n)
print(sorted(names))
