import socket, struct, time
s = socket.socket(socket.AF_PACKET, socket.SOCK_RAW, socket.ntohs(0x0003))
s.bind(("eth0", 0)); s.settimeout(1)
seen = {}
end = time.time() + 6
while time.time() < end:
    try: f = s.recv(2000)
    except socket.timeout: continue
    if f[12:14] != b"\x08\x00" or f[23] != 17: continue
    ihl = (f[14] & 0xf) * 4; u = 14 + ihl
    sport, dport = struct.unpack(">HH", f[u:u+4])
    if dport not in (319, 320): continue
    p = f[u+8:]; src_ip = socket.inet_ntoa(f[26:30]); mac = f[6:12].hex(":")
    ver = struct.unpack(">H", p[0:2])[0]
    if ver == 1 and p[20] == 1 and len(p) >= 80:   # PTPv1 event message
        ctrl = p[32]
        if ctrl != 0: continue                      # 0 = Sync
        key = src_ip
        if key in seen: continue
        seen[key] = 1
        sub = p[4:20].rstrip(b"\0").decode(errors="replace")
        src_uuid = p[22:28].hex(":")
        gm_uuid = p[54:60].hex(":")
        stratum = p[67]; ident = p[68:72].decode(errors="replace")
        var = struct.unpack(">h", p[74:76])[0]
        pref = p[77]
        print(f"PTPv1 leader: IP {src_ip}  MAC {mac}  subdomain {sub}")
        print(f"   source UUID {src_uuid}  grandmaster UUID {gm_uuid}  stratum {stratum}  id '{ident}'  preferred {pref}  variance {var}")
    elif (p[1] & 0x0f) == 2 and (p[0] & 0x0f) == 0xb and src_ip not in seen:  # PTPv2 Announce
        seen[src_ip] = 1
        print(f"PTPv2 Announce from {src_ip} MAC {mac} GM {p[53:61].hex(':')} prio1 {p[47]} prio2 {p[52]} domain {p[4]}")
if not seen: print("no PTP Sync seen in 6 s")
