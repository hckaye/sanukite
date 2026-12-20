#!/bin/busybox sh
# PID 1 inside the throwaway QEMU guest only.
[ "$$" -eq 1 ] && [ -x /app/sanukite-desktop ] && [ -f /smoke ] || exit 1
export PATH=/bin:/usr/bin
/bin/busybox --install -s /bin
mount -t proc proc /proc
mount -t sysfs sysfs /sys
mount -t devtmpfs devtmpfs /dev
mkdir -p /dev/shm /dev/pts /var/cache/fontconfig /var/lib/xkb /tmp/.X11-unix
mount -t tmpfs tmpfs /dev/shm
mount -t devpts devpts /dev/pts
chmod 1777 /tmp /tmp/.X11-unix
printf 'root:x:0:0:root:/root:/bin/sh\n' > /etc/passwd
printf 'root:x:0:\n' > /etc/group
ip link set lo up
export LANG=C.UTF-8
exec >/dev/ttyS0 2>&1
echo "Guest $(uname -srmo)"
/usr/lib/x86_64-linux-gnu/glib-2.0/glib-compile-schemas /usr/share/glib-2.0/schemas
Xvfb :77 -screen 0 1400x900x24 -nolisten tcp -extension GLX &
export DISPLAY=:77
sleep 1
if /bin/sh /smoke /app; then echo SANUKITE_SMOKE_OK; else echo SANUKITE_SMOKE_FAILED; fi
while :; do sleep 60; done
