#!/bin/busybox sh
# PID 1 inside the throwaway QEMU guest only.
[ "$$" -eq 1 ] && { [ -x /app/sanukite-desktop ] || [ -f /package.deb ]; } && [ -f /smoke ] || exit 1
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
if [ -n "${SANUKITE_CAMERA:-}" ]; then
    # vivid, the test driver of the kernel for video, after the modules that it needs. The
    # launcher numbers the files in the order in which they load. The driver makes two
    # cameras.
    for module in /camera/*.ko; do
        case "$module" in
            *-vivid.ko) insmod "$module" n_devs=2 ;;
            *) insmod "$module" ;;
        esac
    done
fi
/usr/lib/x86_64-linux-gnu/glib-2.0/glib-compile-schemas /usr/share/glib-2.0/schemas
# Without -noreset the server starts over whenever its last client leaves, and a client that
# connects meanwhile is turned away.
Xvfb :77 -screen 0 1400x900x24 -nolisten tcp -extension GLX -noreset &
export DISPLAY=:77
sleep 1
if [ -n "${SANUKITE_PACKAGE:-}" ]; then
    printf 'session:x:1000:1000:session:/tmp:/bin/sh\n' >> /etc/passwd
    printf 'session:x:1000:\n' >> /etc/group
    if /bin/sh /package; then echo SANUKITE_PACKAGE_OK; else echo SANUKITE_PACKAGE_FAILED; fi
    while :; do sleep 60; done
fi
if [ -n "${SANUKITE_PERFORMANCE:-}" ]; then
    printf 'session:x:1000:1000:session:/tmp/home:/bin/sh\n' >> /etc/passwd
    printf 'session:x:1000:\n' >> /etc/group
    cat > /tmp/measure <<'RUN'
export HOME=/tmp/home XDG_RUNTIME_DIR=/tmp/home/run GDK_BACKEND=x11 GTK_A11Y=none GSETTINGS_BACKEND=memory
mkdir -p -m 700 "$XDG_RUNTIME_DIR"
failed=0
for renderer in cairo chosen; do
    if [ "$renderer" = cairo ]; then export GSK_RENDERER=cairo; else unset GSK_RENDERER; fi
    /bin/sh /measure /app > "$HOME/result.json" || failed=1
    echo "MEASURED $renderer"
    cat "$HOME/result.json"
done
exit "$failed"
RUN
    if su session -c 'exec /bin/sh /tmp/measure'; then echo SANUKITE_MEASURE_OK; else echo SANUKITE_MEASURE_FAILED; fi
    while :; do sleep 60; done
fi
case "${SANUKITE_SESSION:-}" in
    '') if /bin/sh /smoke /app; then echo SANUKITE_SMOKE_OK; else echo SANUKITE_SMOKE_FAILED; fi ;;
    ibus|fcitx|wayland|fcitx-wayland|fcitx-wayland-start|ibus-wayland|fcitx-switch|ibus-switch|fcitx-candidates|ibus-candidates|ibus-gnome|names)
        # sway does not start for root, so a check of a session runs as a user of its own.
        printf 'session:x:1000:1000:session:/tmp:/bin/sh\n' >> /etc/passwd
        printf 'session:x:1000:\n' >> /etc/group
        # The client offers its forms for a synchronization only where this program is. The check
        # of the names opens the forms and keeps nothing.
        if [ "$SANUKITE_SESSION" = names ]; then
            printf '#!/bin/sh\nexit 1\n' > /usr/bin/secret-tool
            chmod 755 /usr/bin/secret-tool
        fi
        su session -c "exec /bin/sh /session /app $SANUKITE_SESSION" || echo SANUKITE_SESSION_FAILED ;;
    *) echo SANUKITE_SESSION_FAILED ;;
esac
while :; do sleep 60; done
