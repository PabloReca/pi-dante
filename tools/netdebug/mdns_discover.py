import os
import socket, struct, time
def q(name):
    h=struct.pack(">HHHHHH",0,0,1,0,0,0)
    b=b"".join(bytes([len(p)])+p.encode() for p in name.split("."))+b"\0"
    return h+b+struct.pack(">HH",12,1)
s=socket.socket(socket.AF_INET,socket.SOCK_DGRAM)
s.setsockopt(socket.IPPROTO_IP, socket.IP_MULTICAST_IF, socket.inet_aton(os.environ["PI_IP"]))
s.bind((os.environ["PI_IP"],0)); s.settimeout(1)
for n in ["_netaudio-arc._udp.local","_netaudio-cmc._udp.local"]:
    s.sendto(q(n),("224.0.0.251",5353))
seen=set(); end=time.time()+4
while time.time()<end:
    try:
        d,a=s.recvfrom(9000); 
        if a not in seen: print("answer from",a, d[12:200].replace(b"\x00",b".")[:120]); seen.add(a)
    except socket.timeout: pass
print("total", len(seen))
