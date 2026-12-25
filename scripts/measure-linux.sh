#!/bin/sh
# Measures the start, the memory and the search of the GTK client with 10,000 notes, on the
# display of the session it is started in:
#
#   scripts/measure-linux.sh /usr/lib/sanukite > linux-local.json
#
# The argument is the folder with sanukite and sanukite-desktop. The notes and the state of the
# client are in a temporary folder, about 250 MiB, which is removed at the end. No note and no
# setting of the person is read. A window opens and closes for each of the 22 starts, and
# needs no hand. The result names the processor and the system, and neither the computer nor
# the person.
set -eu
bin=$(cd "$1" && pwd -P)
starts=20
work=$(mktemp -d "${TMPDIR:-/tmp}/sanukite-perf.XXXXXXXX")
work=$(cd "$work" && pwd -P)
trap 'rm -rf -- "$work"' EXIT
trap 'exit 1' HUP INT TERM
export XDG_DATA_HOME="$work/data"
unset SANUKITE_OFFICIAL_CONFIG
vault="$work/vault"
mkdir -p "$vault" "$XDG_DATA_HOME/sanukite"
echo test > "$vault/.sanukite-bench"

# What the client keeps between two starts: the Vault, and the note that was open.
session() {
    printf '{"last":"%s","by_path":{"%s":{"root":"%s","active":"%s","caret":0,"offset":0,"tabs":[],"peer":null,"peer_target":"","extensions":[]}}}' \
        "$vault" "$vault" "$vault" "$1" > "$XDG_DATA_HOME/sanukite/desktop.json"
}
start() {
    if ! SANUKITE_MEASURE="$work/$1.json" timeout 180 "$bin/sanukite-desktop" "$vault" 2> "$work/client.log"; then
        tail -n 20 "$work/client.log" >&2
        cat "$work/$1.json" >&2 || :
        echo "The start $1 failed" >&2
        exit 1
    fi
}
# Notes of 10 KiB, a hundred in a folder. The arguments are the first number and the one after
# the last.
body='会議の決定事項、次回の予定、設計と試作の作業記録。日本語の検索と編集を試す。🌸'
copies=$(((10240 + $(printf '%s\n' "$body" | wc -c) - 1) / $(printf '%s\n' "$body" | wc -c)))
notes() {
    awk -v from="$1" -v to="$2" -v body="$body" -v copies="$copies" -v root="$vault" 'BEGIN {
        for (i = 0; i < copies; i++) text = text body "\n"
        for (n = from; n < to; n++) {
            file = sprintf("%s/%02d/%05d.md", root, int(n / 100), n)
            printf "# %d\n%s", n, text > file
            close(file)
        }
    }'
}
# The reports end without a line break, which sed would leave out too.
value() { echo "$(sed -n "s/.*\"$2\":\([0-9.]*\).*/\1/p" "$work/$1.json")"; }
# The middle value and the 95th percentile of one number of all starts.
spread() {
    n=1
    while [ "$n" -le "$starts" ]; do value "$n" "$1"; n=$((n+1)); done | sort -n |
        awk -v name="$2" '{ v[NR] = $1 } END {
            at = int(NR * 0.95); if (at < NR * 0.95) at++
            printf "\"%sMedianMs\":%.1f,\"%sP95Ms\":%.1f", name, (v[int((NR + 1) / 2)] + v[int(NR / 2) + 1]) / 2, name, v[at]
        }'
}

session ''
start empty
n=0
while [ "$n" -lt 100 ]; do mkdir "$vault/$(printf '%02d' "$n")"; n=$((n+1)); done
notes 0 1
session 00/00000.md
start one
notes 1 10000
printf '{"op":"index","root":"%s"}' "$vault" | "$bin/sanukite" call | grep -q '"count":10000'
n=1
while [ "$n" -lt "$starts" ]; do
    session 00/00000.md
    SANUKITE_MEASURE_START_ONLY=1 start "$n"
    n=$((n+1))
done
session 00/00000.md
start "$starts"

processor=$(sed -n 's/^model name[[:space:]]*: //p' /proc/cpuinfo | head -n 1 | tr -d '"\\')
system=$(sed -n 's/^PRETTY_NAME=//p' /etc/os-release 2>/dev/null | tr -d '"\\')
printf '{"system":"%s","kernel":"%s","processor":"%s","processors":%s,"starts":%s,%s,%s,\n"empty":%s,\n"one":%s,\n"notes10000":%s}\n' \
    "$system" "$(uname -r)" "$processor" "$(grep -c '^processor' /proc/cpuinfo)" "$starts" \
    "$(spread readyMs ready)" "$(spread shownMs shown)" "$(cat "$work/empty.json")" "$(cat "$work/one.json")" "$(cat "$work/$starts.json")"

# The memory criterion of docs/clients.md: with 10,000 notes indexed, the anonymous pages of the
# client and of the processes it has started stay within 100 MB, in memory and swapped out. A
# driver that draws GL with the processor keeps there what a GPU keeps in its own memory, so
# the criterion is not applied to it.
own=$(($(value "$starts" Pss_Anon) + $(value "$starts" SwapPss)))
if grep -q '"softwareGl":true' "$work/$starts.json"; then
    echo "The processor draws GL here, which is counted in the $((own / 1000000)) MB of the client. The limit is not applied." >&2
elif [ "$own" -gt 100000000 ]; then
    echo "The client keeps $((own / 1000000)) MB of its own. The limit is 100 MB." >&2
    exit 1
fi
