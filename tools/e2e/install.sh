#!/bin/bash
# Install, reinstall and remove the package in a Debian 13 container running systemd.
# Inside run, "! cmd" only fails the step as the last command (bash -e ignores negations).
# With a second argument, first install that older package and upgrade from it.
set -euo pipefail
DEB=$(realpath "$1")
# Podman locally, Docker on the CI runners.
ENGINE=${ENGINE:-$(command -v podman >/dev/null && echo podman || echo docker)}
OLD=${2:+$(realpath "$2")}
$ENGINE build -q -t pi-dante-test - <<'D'
FROM docker.io/library/debian:trixie
RUN apt-get update && apt-get install -y --no-install-recommends systemd systemd-sysv dbus iproute2 procps curl
# The Docker image forbids starting services on install; real systems do not.
RUN rm -f /usr/sbin/policy-rc.d
CMD ["/sbin/init"]
D
$ENGINE rm -f pdt >/dev/null 2>&1 || true
# The clock ignores the locally administered address Docker would choose.
if [ "$ENGINE" = podman ]; then
    SYSTEMD="--systemd=always"
else
    SYSTEMD="--cgroupns=host --tmpfs /run --tmpfs /run/lock -v /sys/fs/cgroup:/sys/fs/cgroup:rw"
fi
$ENGINE run -d --name pdt --mac-address 00:16:3e:00:00:01 --privileged $SYSTEMD -v "$DEB":/pi-dante.deb:ro ${OLD:+-v "$OLD":/old.deb:ro} pi-dante-test >/dev/null
trap '$ENGINE exec pdt journalctl -u "pi-dante*" --no-pager -n 40 || true; $ENGINE rm -f pdt >/dev/null' EXIT
run() { $ENGINE exec -e DEBIAN_FRONTEND=noninteractive pdt bash -ec "$1"; }
for _ in $(seq 30); do $ENGINE exec pdt systemctl is-system-running 2>/dev/null | grep -qE 'running|degraded' && break; sleep 1; done

run "systemctl is-system-running || true; cat /usr/sbin/policy-rc.d 2>/dev/null || true"
run 'apt-get update -q >/dev/null'
# Two kernels with headers, as right after a kernel upgrade, and a dkms that only notes its calls.
run 'mkdir -p /lib/modules/6.1-old/build /lib/modules/6.2-new/build
     dpkg-divert --quiet --add --no-rename --divert /usr/sbin/dkms.real /usr/sbin/dkms
     printf "#!/bin/sh\necho \"\$*\" >> /root/dkms.log\n" > /usr/sbin/dkms; chmod +x /usr/sbin/dkms'
if [ -n "$OLD" ]; then
    echo "upgrade from $(run "dpkg-deb -f /old.deb Version"), with the USB sound card enabled"
    run 'apt-get install -y -q /old.deb; mkdir -p /boot/firmware; touch /boot/firmware/config.txt; pi-dante usb enable; sleep 4'
fi
run 'apt-get install -y -q /pi-dante.deb'
echo "the one-clock USB module is built for every installed kernel, not only the running one"
run 'cat /root/dkms.log; grep -q "^install pi-dante-uac2/1 -k 6.1-old$" /root/dkms.log; grep -q "^install pi-dante-uac2/1 -k 6.2-new$" /root/dkms.log'
run 'pi-dante --version; systemd-analyze verify /usr/lib/systemd/system/pi-dante*.service /usr/lib/systemd/system/pi-dante-usb.path'
run 'id pi-dante | grep -q audio'
run 'systemctl is-enabled pi-dante'
if [ -n "$OLD" ]; then
    run 'test -z "$(ls /etc/systemd/system/multi-user.target.wants/ | grep pi-dante-)"; systemctl is-enabled pi-dante-usb pi-dante-usb.path; pi-dante usb disable'
fi
run '! systemctl is-enabled pi-dante-usb'
sleep 8
run 'systemctl is-active pi-dante pi-dante-clock pi-dante-audio pi-dante-web'
echo "restarts: $(run 'systemctl show -p NRestarts --value pi-dante-clock pi-dante-audio' | xargs)"
run 'test "$(systemctl show -p NRestarts --value pi-dante-clock)$(systemctl show -p NRestarts --value pi-dante-audio)" = 00'
run 'ps -o user= -p $(systemctl show -p MainPID --value pi-dante-audio) | grep -q pi-dante'

echo "audio is connected to the clock"
run 'ls -l /tmp; test -S /tmp/ptp-usrvclock; ls /tmp/usrvclock-client.*'

echo "web"
# A follower just started: otherwise, on a slow machine, the Pi may be leading by now.
run 'systemctl restart pi-dante-clock; sleep 2'
run 'curl -fsS localhost/ | grep -q "/assets/index-"'
STATE=$(run 'curl -fsS localhost/api/state'); echo "$STATE"
PACKAGE=$(run "dpkg-query -W -f '\${Version}' pi-dante")
python3 - "$STATE" "${PACKAGE%-*}" <<'P'
import json, sys
s = json.loads(sys.argv[1])
assert s["version"] == sys.argv[2], ("the web shows version", s["version"], "package", sys.argv[2])
assert s["audio"]["clock_ready"] is False and len(s["audio"]["rx"]) == 2
assert s["clock"]["port_state"] == "Listening", s["clock"]
assert s["system"]["cores"] and s["system"]["memory"] and s["system"]["network"]
assert s["auth"] == {"password_set": False, "logged_in": False}
P
echo "logs: JSON lines from the journal, read by the web as its own user"
run 'journalctl -u pi-dante-audio -o cat | grep -q "^{\"level\":\"INFO\""'
LOGS=$(run 'curl -fsS "localhost/api/logs?since=0&limit=500"')
python3 - "$LOGS" <<'P'
import json, sys
lines = json.loads(sys.argv[1])["lines"]
services = {l["service"] for l in lines}
assert {"audio", "clock", "web"} <= services, services
assert any(l["target"].startswith("statime") for l in lines), "clock follower lines"
assert any(l["target"] == "systemd" for l in lines), "systemd lines"
assert all(l["level"] in ("error", "warn", "info", "debug", "trace") for l in lines)
P
run 'test "$(curl -s -o /dev/null -w "%{http_code}" -H "content-type: application/json" -d "{\"cmd\":\"restart\"}" localhost/api/control)" = 401'
run 'echo "correct horse" | pi-dante set-password; stat -c "%a %U:%G" /etc/pi-dante/web-password | grep -qx "640 root:pi-dante"'
run 'curl -fsS -c /root/c -H "content-type: application/json" -d "{\"password\":\"correct horse\"}" localhost/api/login'
OLD=$(run 'systemctl show -p MainPID --value pi-dante-audio')
api() { run "curl -fsS -b /root/c -H 'content-type: application/json' -d '$1' localhost/api/control"; }
echo "the oscillator switches without a restart"
api '{"cmd":"set_tone","on":true}'
run 'curl -fsS localhost/api/state | grep -o "\"tone\":{[^}]*}" | grep -q "\"on\":true"'
test "$OLD" = "$(run 'systemctl show -p MainPID --value pi-dante-audio')"
echo "a restart from the web restarts the audio, with the oscillator off"
api '{"cmd":"restart"}'
sleep 6
test "$OLD" != "$(run 'systemctl show -p MainPID --value pi-dante-audio')"
run 'curl -fsS localhost/api/state | grep -o "\"tone\":{[^}]*}" | grep -q "\"on\":false"'

echo "one service for everything"
pids() { run 'systemctl show -p MainPID --value pi-dante-clock pi-dante-audio pi-dante-web' | xargs; }
BEFORE=$(pids)
run 'systemctl restart pi-dante'
sleep 2
AFTER=$(pids)
echo "$BEFORE -> $AFTER"
for p in $AFTER; do case " $BEFORE " in *" $p "*) echo "not restarted: $p"; exit 1;; esac; done
run 'systemctl stop pi-dante; ! systemctl is-active pi-dante-clock pi-dante-audio pi-dante-web'
run 'systemctl start pi-dante; sleep 2; systemctl is-active pi-dante-clock pi-dante-audio pi-dante-web'

echo "usb setting"
run 'mkdir -p /boot/firmware; printf "arm_64bit=1\n" > /boot/firmware/config.txt; pi-dante usb enable; grep -q dr_mode=peripheral /boot/firmware/config.txt; systemctl is-enabled pi-dante-usb; pi-dante usb status'
run 'pi-dante usb disable; test "$(cat /boot/firmware/config.txt)" = "arm_64bit=1"; ! systemctl is-enabled pi-dante-usb'

echo "lab clock"
run 'systemctl stop pi-dante-clock; systemd-run -q -u lab pi-dante lab-clock; sleep 4; curl -fsS localhost/api/state | grep -q "\"clock_ready\":true"; systemctl stop lab; systemctl start pi-dante-clock'

echo "upgrade keeps local settings"
run 'sed -i "s/latency_ms = 10.0/latency_ms = 12.0/" /etc/pi-dante/audio.toml; apt-get install -y -q --reinstall /pi-dante.deb; grep -q "latency_ms = 12.0" /etc/pi-dante/audio.toml; test -s /etc/pi-dante/web-password'
run 'systemctl is-active pi-dante-audio'

echo "remove"
run 'apt-get purge -y -q pi-dante; test ! -e /usr/bin/pi-dante; ! systemctl is-active pi-dante-audio pi-dante-clock pi-dante-web'
echo "install test passed"
