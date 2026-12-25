// SPDX-License-Identifier: GPL-3.0-only
// See NOTICE for the attribution requirement under GPLv3 section 7(b).
// Linux test daemon only. Pixels are read normally from the file passed to --fb.
#include <errno.h>
#include <linux/fb.h>
#include <stdarg.h>
#include <stdlib.h>
#include <sys/ioctl.h>
#include <sys/stat.h>

static unsigned setting(const char *name, unsigned fallback) {
    const char *value = getenv(name);
    return value ? strtoul(value, NULL, 10) : fallback;
}

int ioctl(int fd, unsigned long request, ...) {
    struct stat st;
    if ((request != FBIOGET_VSCREENINFO && request != FBIOGET_FSCREENINFO) ||
        fstat(fd, &st) || !S_ISREG(st.st_mode)) {
        errno = ENOTTY;
        return -1;
    }

    const unsigned width = setting("KSC_TEST_WIDTH", 128);
    const unsigned bpp = setting("KSC_TEST_BPP", 8);
    const unsigned stride = setting("KSC_TEST_STRIDE", (width * bpp + 7) / 8);
    const unsigned yoffset = setting("KSC_TEST_YOFFSET", 0);
    if (!width || !bpp || !stride || st.st_size % stride || st.st_size / stride <= yoffset) {
        errno = EINVAL;
        return -1;
    }

    va_list args;
    va_start(args, request);
    if (request == FBIOGET_VSCREENINFO) {
        const unsigned rows = st.st_size / stride;
        *va_arg(args, struct fb_var_screeninfo *) = (struct fb_var_screeninfo) {
            .xres = width, .xres_virtual = stride * 8 / bpp,
            .yres = rows - yoffset, .yres_virtual = rows,
            .xoffset = setting("KSC_TEST_XOFFSET", 0), .yoffset = yoffset,
            .bits_per_pixel = bpp, .grayscale = bpp <= 8,
            .rotate = setting("KSC_TEST_ROTATE", 0),
        };
    } else {
        *va_arg(args, struct fb_fix_screeninfo *) = (struct fb_fix_screeninfo) {
            .id = "test", .smem_len = st.st_size, .line_length = stride,
        };
    }
    va_end(args);
    return 0;
}
