#!/bin/sh
# Ottocast's updater runs this as root, with "preinst" and then "postinst". It repeats a script
# that fails, forever, so this one always ends well. The PC's requests then run it without a word.

# md5sum of each program this was rehearsed with, from Ottocast's systems of October 2022 and April 2023
KNOWN_PROGRAMS="18b568033bc86e59c7b74b511fbe7bf6|5717bf10c0ee8c384d915d0e4d2ca36d|b069f685cbb1845aa722b7ec5a3e0b05"
KNOWN_PROGRAMS="$KNOWN_PROGRAMS|cb03664ec3cbb0b99ee0fbfb30fb71bf|d05a81ebb8407d4930c3d979f4a9643a"
PORT=8000
WORK=/tmp/first_access

answer_pc() {
    # Otherwise the second copy could come from memory and not from the flash
    echo 1 > /proc/sys/vm/drop_caches

    printf "Content-Type: application/octet-stream\r\n\r\n"

    case "$QUERY_STRING" in
        checksum=*)
            md5sum < "/dev/mtdblock${QUERY_STRING#*=}"
            ;;
        flash=*)
            cat "/dev/mtdblock${QUERY_STRING#*=}"
            ;;
        layout)
            grep . /sys/class/mtd/mtd*[0-9]/name /sys/class/mtd/mtd*[0-9]/offset /sys/class/mtd/mtd*[0-9]/size
            ;;
        recovery_mark)
            insmod "$WORK/recovery_mark.ko" 2>&1 && echo marked
            ;;
        restart)
            (sleep 1; reboot -f) > /dev/null 2>&1 &
            ;;
        storage)
            grep /mnt/UDISK /proc/mounts
            ;;
        unknown_programs)
            unknown_programs
            ;;
    esac
}

put_settings_back() {
    printf "swu_mode\nswu_param\nswu_software\n" > /tmp/settings

    if ! unknown_programs; then
        # It wipes the storage once ly_boot_mode is back to normal
        killall -9 update

        rm -f /mnt/UDISK/update_flag
        # U-Boot changes boot_partition when the dongle restarts before this has run
        printf "boot_partition boot\nly_boot_mode normal\n" >> /tmp/settings
    fi

    fw_setenv -s /tmp/settings
    sync
}

serve_pc() {
    # A redirect on the call itself would leave the updater's log open, and storage writable
    exec < /dev/null > /dev/null 2>&1

    httpd -h "$WORK" -p "$PORT"

    # Refused while anything can still write there, such as the updater to its log
    until mount -o remount,ro /mnt/UDISK; do
        sleep 1
    done
}

unknown_programs() {
    md5sum /sbin/swupdate_cmd.sh /sbin/update /tmp/update /usr/bin/swupdate /usr/sbin/fw_printenv |
        grep -vE "^($KNOWN_PROGRAMS) "
}

case "$1" in
    preinst)
        put_settings_back
        ;;
    postinst)
        mkdir -p "$WORK/cgi-bin"
        cp "$0" "$WORK/cgi-bin/pc"
        # The updater deletes its own when it's done
        cp /tmp/recovery_mark.ko "$WORK"

        serve_pc &
        ;;
    *)
        answer_pc
        ;;
esac

exit 0
