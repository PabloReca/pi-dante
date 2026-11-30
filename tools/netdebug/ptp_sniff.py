import os
import socket, struct, time, sys
s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM, socket.IPPROTO_UDP)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEADDR, 1)
s.setsockopt(socket.SOL_SOCKET, socket.SO_REUSEPORT, 1)
s.bind(("", 320))
for g in ("224.0.1.129",):
    s.setsockopt(socket.IPPROTO_IP, socket.IP_ADD_MEMBERSHIP, socket.inet_aton(g)+socket.inet_aton(os.environ["PI_IP"]))
s.settimeout(6)
end=time.time()+6
while time.time()<end:
    try:
        d,a=s.recvfrom(2000)
        print(a, len(d), "ver", d[0]<<8|d[1] if d[1] in (1,) else d[1]&0x0f, d[:4].hex())
    except socket.timeout: break
