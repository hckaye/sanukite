#!/bin/busybox sh
# PID 1 inside the throwaway QEMU guest only.
[ "$$" -eq 1 ] && [ -x /app/sanukite-desktop ] && [ -f /smoke ] || exit 1
export PATH=/bin:/usr/bin
if [ -z "${SANUKITE_GUEST_ROOT:-}" ]; then
    /bin/busybox --install -s /bin
    mount -t proc proc /proc
    mount -t sysfs sysfs /sys
    mount -t devtmpfs devtmpfs /dev
    mkdir -p /dev/shm /dev/pts /var/cache/fontconfig /var/lib/xkb /tmp/.X11-unix /guest
    mount -t tmpfs tmpfs /dev/shm
    mount -t devpts devpts /dev/pts
    chmod 1777 /tmp /tmp/.X11-unix
    # Bubblewrap starts the web processes of WebKitGTK and the worker of a plugin. It cannot
    # pivot_root on the initial ramfs, and a process in a plain chroot may not create a user
    # namespace. A bind mount of the ramfs moved over "/" is a root that allows both.
    mount -o rbind / /guest
    cd /guest
    mount --move . /
    SANUKITE_GUEST_ROOT=1 exec chroot . /bin/sh /init
fi
printf 'root:x:0:0:root:/root:/bin/sh\n' > /etc/passwd
printf 'root:x:0:\n' > /etc/group
ip link set lo up
export LANG=C.UTF-8
exec >/dev/ttyS0 2>&1
echo "Guest $(uname -srmo)"
/usr/lib/x86_64-linux-gnu/glib-2.0/glib-compile-schemas /usr/share/glib-2.0/schemas
# Without -noreset the server starts over whenever its last client leaves, and a client that
# connects meanwhile is turned away.
Xvfb :77 -screen 0 1400x900x24 -nolisten tcp -extension GLX -noreset &
export DISPLAY=:77
sleep 1
if /bin/sh /smoke /app; then echo SANUKITE_SMOKE_OK; else echo SANUKITE_SMOKE_FAILED; fi
while :; do sleep 60; done
