/* Copyright (C) 2026 Coolbuster10. Added 2026-12-29. SPDX-License-Identifier: GPL-3.0-or-later
 * Lets a FIFO at /dev/input/event5 answer like the touchpad of the M5406WA. Only for the tests. */
#define _GNU_SOURCE
#include <dlfcn.h>
#include <errno.h>
#include <linux/input.h>
#include <stdarg.h>
#include <stdio.h>
#include <string.h>
#include <unistd.h>

static const int KEYS[] = { BTN_LEFT, BTN_TOOL_FINGER, BTN_TOOL_QUINTTAP, BTN_TOUCH, BTN_TOOL_DOUBLETAP };
static const struct { int axis, max, per_mm; } AXES[] = {
    { ABS_X, 3996, 31 }, { ABS_Y, 2582, 31 }, { ABS_MT_SLOT, 4, 0 }, { ABS_MT_POSITION_X, 3996, 31 },
    { ABS_MT_POSITION_Y, 2582, 31 }, { ABS_MT_TRACKING_ID, 65535, 0 },
};
#define EACH(i, array) for (size_t i = 0; i < sizeof(array) / sizeof *(array); i++)

static void set(unsigned char *bits, unsigned size, unsigned bit)
{
    if (bit / 8 < size)
        bits[bit / 8] |= (unsigned char)(1 << (bit % 8));
}

int ioctl(int fd, unsigned long request, ...)
{
    static int (*real)(int, unsigned long, ...);
    char link[64], path[128] = "";
    unsigned nr = _IOC_NR(request), size = _IOC_SIZE(request);
    unsigned char *out;
    va_list list;

    va_start(list, request);
    out = va_arg(list, unsigned char *);
    va_end(list);
    if (!real)
        real = (int (*)(int, unsigned long, ...))dlsym(RTLD_NEXT, "ioctl");
    snprintf(link, sizeof link, "/proc/self/fd/%d", fd);
    if (readlink(link, path, sizeof path - 1) < 0 || strcmp(path, "/dev/input/event5"))
        return real(fd, request, out);
    if (!(_IOC_DIR(request) & _IOC_READ))
        return 0;
    memset(out, 0, size);
    if (nr == _IOC_NR(EVIOCGNAME(0)))
        return snprintf((char *)out, size, "Fake Touchpad") + 1;
    if (nr == _IOC_NR(EVIOCGPHYS(0)) || nr == _IOC_NR(EVIOCGUNIQ(0))) {
        errno = ENOENT;
        return -1;
    }
    if (nr == _IOC_NR(EVIOCGBIT(0, 0))) {
        set(out, size, EV_KEY);
        set(out, size, EV_ABS);
    } else if (nr == _IOC_NR(EVIOCGBIT(EV_KEY, 0))) {
        EACH(i, KEYS) set(out, size, (unsigned)KEYS[i]);
    } else if (nr == _IOC_NR(EVIOCGBIT(EV_ABS, 0))) {
        EACH(i, AXES) set(out, size, (unsigned)AXES[i].axis);
    }
    EACH(i, AXES) {
        if (nr == _IOC_NR(EVIOCGABS(AXES[i].axis))) {
            struct input_absinfo info = { .maximum = AXES[i].max, .resolution = AXES[i].per_mm };
            memcpy(out, &info, sizeof info);
        }
    }
    return (int)size;
}
