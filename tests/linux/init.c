/* The first program of the emulated start: prints which driver took each of the chip's blocks */

#include <dirent.h>
#include <stdio.h>
#include <string.h>
#include <sys/mount.h>
#include <unistd.h>

int main(void)
{
    char driver[256], link[512];

    mount("none", "/sys", "sysfs", 0, NULL);

    DIR *devices = opendir("/sys/bus/platform/devices");
    struct dirent *device;
    while ((device = readdir(devices))) {
        snprintf(link, sizeof(link), "/sys/bus/platform/devices/%s/driver", device->d_name);

        ssize_t length = readlink(link, driver, sizeof(driver) - 1);
        if (length > 0) {
            driver[length] = 0;
            printf("bound %s %s\n", device->d_name, strrchr(driver, '/') + 1);
        }
    }

    printf("every driver listed\n");
    fflush(stdout);

    for (;;)
        pause();
}
