import os
import socket, struct, re, time
def q(name, t=12):
    b = b"".join(bytes([len(x)]) + x.encode() for x in name.split(".")) + b"\0"
    return struct.pack(">HHHHHH", 0, 0, 1, 0, 0, 0) + b + struct.pack(">HH", t, 1)
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEPORT, 1)
s.bind(("", 5353))
s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton("224.0.0.251") + socket.inet_aton(os.environ["PI_IP"]))
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(os.environ["PI_IP"]))
s.settimeout(0.5)
for n in ["_netaudio-arc._udp.local", "_netaudio-cmc._udp.local"]:
    s.sendto(q(n), ("224.0.0.251", 5353))
res = {}
end = time.time() + 4
while time.time() < end:
    try: d, a = s.recvfrom(9000)
    except socket.timeout: continue
    if a[0] == os.environ["PI_IP"] or not (d[2] & 0x80): continue
    res.setdefault(a[0], set()).update(m.decode(errors="replace") for m in re.findall(rb"[\x20-\x7e]{3,}", d[12:]))
for ip, n in res.items(): print(ip, sorted(n)[:25])
if not res: print("no answers")
