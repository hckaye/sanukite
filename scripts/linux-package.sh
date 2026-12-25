#!/bin/sh
# Installs /package.deb with the dpkg of the distribution, uses the installed programs as an
# ordinary user, and removes the package. Runs as root inside the throwaway QEMU guest only.
set -eu
export PATH=/usr/sbin:/usr/bin:/sbin:/bin
export DEBIAN_FRONTEND=noninteractive
profile=/etc/apparmor.d/usr.lib.sanukite
# BusyBox has a dpkg of its own, which checks no dependency, and its shell takes its own programs
# before those of the PATH.
dpkg=/usr/bin/dpkg
$dpkg --version | head -n 1 | grep "Debian 'dpkg'"
user() { su session -c "$1"; }
fail() { echo "$1"; exit 1; }
# On a terminal dpkg counts what it reads, which would fill the log.
packages() {
    if $dpkg "$@" > /tmp/dpkg.log 2>&1; then cat /tmp/dpkg.log; else cat /tmp/dpkg.log; return 1; fi
}
profiles() { cat /sys/kernel/security/apparmor/profiles 2>/dev/null || :; }

mount -t securityfs securityfs /sys/kernel/security 2>/dev/null || :
restricted=
if [ -e /etc/apparmor.d/abi/4.0 ]; then
    # What Ubuntu does when it starts: the setting of the package apparmor and its profiles.
    for setting in /usr/lib/sysctl.d/*apparmor*.conf; do sysctl -p "$setting"; done
    apparmor_parser --replace --skip-cache /etc/apparmor.d 2>&1 | head -n 5
    [ "$(cat /proc/sys/kernel/apparmor_restrict_unprivileged_userns)" = 1 ] || fail 'The kernel does not restrict user namespaces'
    restricted=1
fi
echo "AppArmor: $(profiles | wc -l) profiles, user namespaces ${restricted:+restricted}"

# dpkg expects a list of the files of every package that it knows, named as its format 1 says.
echo 1 > /var/lib/dpkg/info/format
${dpkg}-query -W -f '${binary:Package}\n' | while read -r name; do : > "/var/lib/dpkg/info/$name.list"; done
find /etc /usr /var -xdev \( -type f -o -type l \) ! -path '/var/lib/dpkg/*' ! -path '/var/log/*' | sort > /tmp/before

echo 'Refusing the package where GTK is missing'
mkdir /tmp/elsewhere
cp -r /var/lib/dpkg /tmp/without
sed -i '/^Package: libgtk-4-1$/,/^$/d' /tmp/without/status
if packages --admindir=/tmp/without --instdir=/tmp/elsewhere --install /package.deb; then fail 'The dependencies were not checked'; fi
grep -q 'depends on libgtk-4-1' /tmp/dpkg.log
rm -r /tmp/without /tmp/elsewhere

echo 'Installing the package'
packages --install /package.deb
[ "$(${dpkg}-query -W -f '${Status}' sanukite)" = 'install ok installed' ]
[ -z "$($dpkg --verify sanukite)" ]
desktop-file-validate /usr/share/applications/org.sanukite.Desktop.desktop
for name in sanukite sanukite-desktop sanukite-server; do
    [ "$(readlink -f "/usr/bin/$name")" = "/usr/lib/sanukite/$name" ]
done
[ -z "$(find /usr/lib/sanukite /usr/share/sanukite /usr/share/doc/sanukite ! -user root -o ! -type l -perm /022)" ]
if [ -n "$restricted" ]; then
    profiles | grep -Fx 'usr.lib.sanukite (unconfined)'
    # The same programs in another folder show that the profile is what lets them through.
    cp -r /usr/lib/sanukite /tmp/elsewhere
    chmod -R a+rX /tmp/elsewhere
    if user '/tmp/elsewhere/sanukite isolation'; then fail 'The isolation does not depend on the profile'; fi
    rm -r /tmp/elsewhere
else
    [ ! -e "$profile" ]
    apparmor_parser --skip-kernel-load --skip-cache /etc/apparmor.d/nvidia_modprobe
    if apparmor_parser --skip-kernel-load --skip-cache /usr/share/sanukite/apparmor; then
        fail 'AppArmor reads the profile, so the package should have put it in place'
    fi
fi

echo 'Using the installed programs as an ordinary user'
user 'sanukite isolation'
# As the menu of a desktop starts it: by name, and with the class that the entry names.
user 'export HOME=$(mktemp -d /tmp/start.XXXXXX) GSK_RENDERER=cairo GDK_BACKEND=x11 GTK_A11Y=none GSETTINGS_BACKEND=memory
    cd "$HOME"; mkdir notes; sanukite-desktop "$HOME/notes" & client=$!
    n=0; until window=$(xdotool search --onlyvisible --name Sanukite 2>/dev/null | head -n 1) && [ -n "$window" ]; do
        n=$((n+1)); [ "$n" -lt 70 ] || exit 1; sleep 0.3
    done
    class=$(sed -n s/^StartupWMClass=//p /usr/share/applications/org.sanukite.Desktop.desktop)
    [ "$(xdotool search --onlyvisible --classname "^$class\$")" = "$window" ] || { echo "The window is not of the class $class"; exit 1; }
    kill "$client"; wait "$client" 2>/dev/null; rm -r "$HOME"'
# The smoke test writes a program that stands in for secret-tool where the client looks for it.
: > /usr/bin/secret-tool
chown session /usr/bin/secret-tool
user 'exec /bin/sh /smoke /usr/lib/sanukite /usr/bin'
rm /usr/bin/secret-tool

echo 'Installing it again and removing it'
packages --install /package.deb
if [ -n "$restricted" ]; then profiles | grep -Fqx 'usr.lib.sanukite (unconfined)'; fi
user 'sanukite isolation'
packages --remove sanukite
if profiles | grep -F usr.lib.sanukite; then fail 'The profile is still loaded'; fi
packages --purge sanukite
find /etc /usr /var -xdev \( -type f -o -type l \) ! -path '/var/lib/dpkg/*' ! -path '/var/log/*' | sort > /tmp/after
diff /tmp/before /tmp/after || fail 'The package left files behind or took others with it'
[ ! -e /usr/lib/sanukite ]
