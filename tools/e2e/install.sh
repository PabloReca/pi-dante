#!/bin/bash
# Install, reinstall and remove the package in a Debian 13 container running systemd.
set -euo pipefail
DEB=$(realpath "$1")
docker build -q -t pi-dante-test - <<'D'
FROM debian:trixie
RUN apt-get update && apt-get install -y --no-install-recommends systemd systemd-sysv dbus iproute2 procps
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
run 'systemctl is-enabled pi-dante-clock pi-dante-audio'
sleep 8
run 'systemctl is-active pi-dante-clock pi-dante-audio'
echo "restarts: $(run 'systemctl show -p NRestarts --value pi-dante-clock pi-dante-audio' | xargs)"
run 'test "$(systemctl show -p NRestarts --value pi-dante-clock)$(systemctl show -p NRestarts --value pi-dante-audio)" = 00'
run 'ps -o user= -p $(systemctl show -p MainPID --value pi-dante-audio) | grep -q pi-dante'

echo "audio is connected to the clock"
run 'ls -l /tmp; test -S /tmp/ptp-usrvclock; ls /tmp/usrvclock-client.*'

echo "upgrade keeps local settings"
run 'sed -i "s/mode = \"loopback\"/mode = \"tone\"/" /etc/pi-dante/audio.toml; apt-get install -y -q --reinstall /pi-dante.deb; grep -q "mode = \"tone\"" /etc/pi-dante/audio.toml'
run 'systemctl is-active pi-dante-audio'

echo "remove"
run 'apt-get purge -y -q pi-dante; ! test -e /usr/bin/pi-dante; ! systemctl is-active pi-dante-audio pi-dante-clock'
echo "install test passed"
