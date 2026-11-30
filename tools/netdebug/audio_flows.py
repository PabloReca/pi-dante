import os
import socket, struct, time, collections
s = socket.socket(socket.AF_PACKET, socket.SOCK_RAW, socket.ntohs(0x0003))
s.bind(("eth0", 0)); s.settimeout(0.5)
me = socket.inet_aton(os.environ["PI_IP"])
cnt = collections.Counter(); size = {}
end = time.time() + 3
while time.time() < end:
    try: f, addr = s.recvfrom(2000)
    except socket.timeout: continue
    if f[12:14] != b"\x08\x00" or f[23] != 17: continue
    ihl = (f[14] & 0xf) * 4; u = 14 + ihl
    sp, dp = struct.unpack(">HH", f[u:u+4])
    if dp in (319, 320, 5353, 8700, 8800, 4455, 8708, 8702) or sp in (319, 320, 5353): continue
    k = (socket.inet_ntoa(f[26:30]), socket.inet_ntoa(f[30:34]), dp)
    cnt[k] += 1; size[k] = len(f) - u - 8
for (a, b, p), n in cnt.most_common(10):
    print(f"{a} -> {b}:{p}  {n/3:.0f} packets/s  {size[(a,b,p)]} bytes")
if not cnt: print("no audio flows")
