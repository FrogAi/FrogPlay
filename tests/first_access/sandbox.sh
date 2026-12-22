#!/bin/bash
# Starts Ottocast's own programs in an emulator, with processes, mounts and network of their own.
# Runs as the first process in there, so a restart ends the sandbox and nothing else.
set -e

BASE=$1
CASE=$2
REPOSITORY=$3

ROOT=$BASE/root

[ $$ = 1 ]

# Ottocast's scripts search lists of processes cut off at 80 letters, so the emulator's path is short
mount -t tmpfs none /srv
cp "$BASE/qemu-arm-static" /srv/qemu

mkdir "$BASE/emulators"
mount -t binfmt_misc none "$BASE/emulators"
# An ARM program's first 20 bytes, from QEMU's scripts/qemu-binfmt-conf.sh
magic='\x7fELF\x01\x01\x01\x00\x00\x00\x00\x00\x00\x00\x00\x00\x02\x00\x28\x00'
mask='\xff\xff\xff\xff\xff\xff\xff\x00\xff\xff\xff\xff\xff\xff\xff\xff\xfe\xff\xff\xff'
echo ":dongle:M::$magic:$mask:/srv/qemu:F" > "$BASE/emulators/register"

ip link set lo up

mount -t proc proc "$ROOT/proc"
mount -t ramfs none "$ROOT/mnt/UDISK"
mount -t tmpfs -o mode=755 none "$ROOT/dev"
mount -t tmpfs none "$ROOT/sys"
mount -t tmpfs none "$ROOT/tmp"
mount --bind "$BASE/customer" "$ROOT/mnt/customer"

for device in null random urandom zero; do
    touch "$ROOT/dev/$device"
    mount --bind "/dev/$device" "$ROOT/dev/$device"
done

mkdir "$ROOT/dev/by-name"
for slot in "$BASE"/flash/*; do
    name=${slot##*-}
    number=$(basename "${slot%-*}")

    touch "$ROOT/dev/mtdblock$number"
    mount --bind "$slot" "$ROOT/dev/mtdblock$number"
    ln -s "/dev/mtdblock$number" "$ROOT/dev/by-name/$name"

    mkdir -p "$ROOT/sys/class/mtd/mtd$number" "$ROOT/sys/class/mtd/mtd${number}ro"
    echo "$name" > "$ROOT/sys/class/mtd/mtd$number/name"
    echo 0 > "$ROOT/sys/class/mtd/mtd$number/offset"
    stat -c %s "$slot" > "$ROOT/sys/class/mtd/mtd$number/size"
done

# It can't load drivers into the PC's own Linux, so this only keeps what it was asked to load
mkdir "$ROOT/loaded"
rm "$ROOT/sbin/insmod"
printf '#!/bin/sh\ncp "$1" /loaded\n' > "$ROOT/sbin/insmod"
chmod +x "$ROOT/sbin/insmod"

mkdir -p "$ROOT/sys/devices/virtual/misc/ly_misc_dev/ly" "$ROOT/tmp/lock"
echo 0 > "$ROOT/sys/devices/virtual/misc/ly_misc_dev/ly/update"
echo pairing > "$ROOT/mnt/UDISK/bt_conf.ini"

while sleep 0.2; do
    copy=$(mktemp -d "$BASE/storage.XXXXXX")
    cp -r "$ROOT/mnt/UDISK" "$copy/files"
    grep /mnt/UDISK "$ROOT/proc/mounts" > "$copy/mount" || true

    # Swapped in one step, since the sandbox can end at any moment
    ln -s "$copy" "$BASE/storage.new"
    mv -T "$BASE/storage.new" "$BASE/storage"
done &

case "$CASE" in
    blocked_folder)
        touch "$ROOT/tmp/first_access"
        ;;
    helper)
        ;;
    normal)
        # Keeps storage busy for a while after the update is done
        sleep 8 >> "$ROOT/mnt/UDISK/bt_conf.ini" &
        ;;
    power_cut)
        # U-Boot adds boot_partition itself, when it starts and finds the update unfinished
        chroot "$ROOT" /bin/sh -c '
            printf "boot_partition recovery\nly_boot_mode update\nswu_mode upgrade_recovery\nswu_param -i /tmp/update.swu\nswu_software stable\nswu_version 25060512.1501.2\n" > /tmp/cut
            fw_setenv -s /tmp/cut
            touch /mnt/UDISK/update_flag'
        ;;
    refused_driver)
        printf '#!/bin/sh\nexit 1\n' > "$ROOT/sbin/insmod"
        ;;
    unknown_updater)
        echo "# changed" >> "$ROOT/sbin/swupdate_cmd.sh"
        ;;
    *)
        echo "Unknown case $CASE"
        exit 1
        ;;
esac

if [ "$CASE" = power_cut ]; then
    chroot "$ROOT" /bin/sh /etc/profile &
else
    chroot "$ROOT" /bin/sh -c '/sbin/update & httpd -c /usr/ota/httpd.conf; /mnt/customer/app/lyUpdate.sh /mnt/customer/app'
fi
until (echo > /dev/tcp/127.0.0.1/80); do
    sleep 0.2
done

cd "$REPOSITORY"
if [ "$CASE" = helper ]; then
    # Ottocast's app replaces the first web server with its own
    timeout 30 sh -c "until curl --fail --output /dev/null --silent http://127.0.0.1/cgi-bin/launch; do sleep 0.2; done" || true
    # Written to the error stream, which the page puts into the answer
    printf '#!/bin/sh\necho "launched in $PWD" >&2\n' > "$BASE/program"
    python3 -B -m tools.launcher.send "$BASE/sign" "$BASE/private" 127.0.0.1 "$BASE/program" > "$BASE/launched" || true
    printf '#!/bin/sh\nexit 3\n' > "$BASE/failing"
    python3 -B -m tools.launcher.send "$BASE/sign" "$BASE/private" 127.0.0.1 "$BASE/failing" > "$BASE/failed" ||
        echo "send ended with $?" >> "$BASE/failed"

    timeout 30 sh -c "until curl --fail --silent http://127.0.0.1/cgi-bin/recovery; do sleep 0.2; done" || true
else
    mkdir "$BASE/copy"
    # The rehearsal copies in under 10 seconds
    timeout 30 python3 -B -m tools.first_access.copy_memory 127.0.0.1 "$BASE/update.img" "$BASE/copy" || true
fi

# Long enough for the update service, which looks once a second, to wipe the storage and restart
sleep 10
