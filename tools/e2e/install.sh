#!/bin/bash
# Install, reinstall and remove the package in a Debian 13 container running systemd.
set -euo pipefail
DEB=$(realpath "$1")
docker build -q -t pi-dante-test - <<'D'
FROM debian:trixie
RUN apt-get update && apt-get install -y --no-install-recommends systemd systemd-sysv dbus iproute2 procps curl
# The Docker image forbids starting services on install; real systems do not.
RUN rm -f /usr/sbin/policy-rc.d
CMD ["/sbin/init"]
D
docker rm -f pdt >/dev/null 2>&1 || true
# The clock ignores the locally administered address Docker would choose.
docker run -d --name pdt --mac-address 00:16:3e:00:00:01 --privileged --cgroupns=host --tmpfs /run --tmpfs /run/lock -v /sys/fs/cgroup:/sys/fs/cgroup:rw -v "$DEB":/pi-dante.deb:ro pi-dante-test >/dev/null
trap 'docker exec pdt journalctl -u "pi-dante-*" --no-pager -n 40 || true; docker rm -f pdt >/dev/null' EXIT
run() { docker exec -e DEBIAN_FRONTEND=noninteractive pdt bash -ec "$1"; }
for _ in $(seq 30); do docker exec pdt systemctl is-system-running 2>/dev/null | grep -qE 'running|degraded' && break; sleep 1; done

run "systemctl is-system-running || true; cat /usr/sbin/policy-rc.d 2>/dev/null || true"
run 'apt-get update -q >/dev/null; apt-get install -y -q /pi-dante.deb'
run 'pi-dante --version; systemd-analyze verify /usr/lib/systemd/system/pi-dante-*.service'
run 'id pi-dante | grep -q audio'
run 'systemctl is-enabled pi-dante-clock pi-dante-audio pi-dante-web'
run '! systemctl is-enabled pi-dante-usb'
sleep 8
run 'systemctl is-active pi-dante-clock pi-dante-audio pi-dante-web'
echo "restarts: $(run 'systemctl show -p NRestarts --value pi-dante-clock pi-dante-audio' | xargs)"
run 'test "$(systemctl show -p NRestarts --value pi-dante-clock)$(systemctl show -p NRestarts --value pi-dante-audio)" = 00'
run 'ps -o user= -p $(systemctl show -p MainPID --value pi-dante-audio) | grep -q pi-dante'

echo "audio is connected to the clock"
run 'ls -l /tmp; test -S /tmp/ptp-usrvclock; ls /tmp/usrvclock-client.*'

echo "web"
run 'curl -fsS localhost/ | grep -q "/assets/index-"'
STATE=$(run 'curl -fsS localhost/api/state'); echo "$STATE"
python3 - "$STATE" <<'P'
import json, sys
s = json.loads(sys.argv[1])
assert s["audio"]["clock_ready"] is False and len(s["audio"]["rx"]) == 2
assert s["clock"]["port_state"] == "Listening", s["clock"]
assert s["system"]["cores"] and s["system"]["memory"] and s["system"]["network"]
assert s["auth"] == {"password_set": False, "logged_in": False}
P
run 'test "$(curl -s -o /dev/null -w "%{http_code}" -H "content-type: application/json" -d "{\"cmd\":\"restart\"}" localhost/api/control)" = 401'
run 'echo "correct horse" | pi-dante set-password; stat -c "%a %U:%G" /etc/pi-dante/web-password | grep -qx "640 root:pi-dante"'
run 'curl -fsS -c /root/c -H "content-type: application/json" -d "{\"password\":\"correct horse\"}" localhost/api/login'
OLD=$(run 'systemctl show -p MainPID --value pi-dante-audio')
run 'curl -fsS -b /root/c -H "content-type: application/json" -d "{\"cmd\":\"set_mode\",\"mode\":\"tone\"}" localhost/api/control'
sleep 6
test "$OLD" != "$(run 'systemctl show -p MainPID --value pi-dante-audio')"
run 'curl -fsS localhost/api/state | grep -q "\"mode\":\"tone\""'

echo "usb setting"
run 'mkdir -p /boot/firmware; printf "arm_64bit=1\n" > /boot/firmware/config.txt; pi-dante usb enable; grep -q dr_mode=peripheral /boot/firmware/config.txt; systemctl is-enabled pi-dante-usb; pi-dante usb status'
run 'pi-dante usb disable; test "$(cat /boot/firmware/config.txt)" = "arm_64bit=1"; ! systemctl is-enabled pi-dante-usb'

echo "experiment: PTPv2 leader (not required to work)"
run 'cp /etc/pi-dante/clock.toml /root/; sed -i "s/slave-only = true/slave-only = false/; s/PTPv1/PTPv2/" /etc/pi-dante/clock.toml; systemctl restart pi-dante-clock pi-dante-audio; sleep 20; curl -fsS localhost/api/state | grep -oE "\"clock\":\{.*\}|\"clock_ready\":[a-z]+"; journalctl -u pi-dante-clock -n 12 --no-pager -o cat; cp /root/clock.toml /etc/pi-dante/; systemctl restart pi-dante-clock pi-dante-audio; sleep 3' || true

echo "upgrade keeps local settings"
run 'sed -i "s/latency_ms = 10.0/latency_ms = 12.0/" /etc/pi-dante/audio.toml; apt-get install -y -q --reinstall /pi-dante.deb; grep -q "latency_ms = 12.0" /etc/pi-dante/audio.toml; test -s /etc/pi-dante/web-password'
run 'systemctl is-active pi-dante-audio'

echo "remove"
run 'apt-get purge -y -q pi-dante; ! test -e /usr/bin/pi-dante; ! systemctl is-active pi-dante-audio pi-dante-clock pi-dante-web'
echo "install test passed"
