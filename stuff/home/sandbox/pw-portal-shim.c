#define _GNU_SOURCE
#include <stdio.h>
#include <stdlib.h>
#include <stdint.h>
#include <string.h>
#include <unistd.h>
#include <errno.h>
#include <dlfcn.h>
#include <fcntl.h>
#include <stdarg.h>
#include <stdatomic.h>
#include <pthread.h>
#include <sys/ioctl.h>
#include <sys/stat.h>
#include <sys/mman.h>
#include <poll.h>
#include <sys/eventfd.h>
#include <sys/time.h>
#include <sys/timerfd.h>
#include <linux/videodev2.h>
#include <dbus/dbus.h>
#include <pipewire/pipewire.h>

static int (*real_open)(const char *, int, ...) = NULL;
static int (*real_open64)(const char *, int, ...) = NULL;
static int (*real_openat)(int, const char *, int, ...) = NULL;
static int (*real_openat64)(int, const char *, int, ...) = NULL;
static int (*real_close)(int) = NULL;
static int (*real_ioctl)(int, unsigned long, ...) = NULL;
static void *(*real_mmap)(void *, size_t, int, int, int, off_t) = NULL;
static void *(*real_mmap64)(void *, size_t, int, int, int, off_t) = NULL;
static int (*real_munmap)(void *, size_t) = NULL;
static struct pw_core *(*real_connect_fd)(struct pw_context *, int, struct pw_properties *, size_t) = NULL;

static void *g_v4l2_handle = NULL;
static int (*v4l2_open)(const char *, int, ...) = NULL;
static int (*v4l2_close)(int) = NULL;
static int (*v4l2_ioctl)(int, unsigned long, ...) = NULL;
static void *(*v4l2_mmap)(void *, size_t, int, int, int, off_t) = NULL;
static void *(*v4l2_mmap64)(void *, size_t, int, int, int, off64_t) = NULL;
static int (*v4l2_munmap)(void *, size_t) = NULL;

static pthread_once_t g_fops_once = PTHREAD_ONCE_INIT;
static pthread_once_t g_dbus_worker_once = PTHREAD_ONCE_INIT;
static pthread_mutex_t g_cams_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t g_v4l2_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t g_portal_open_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t g_dbus_queue_lock = PTHREAD_MUTEX_INITIALIZER;
static atomic_int g_current_portal_fd = -1;

#define SHIM_BUS_NAME "org.local.PrivacyCameraShim"
#define SHIM_OBJ_PATH "/org/local/PrivacyCameraShim"
#define SHIM_IFACE    "org.local.PrivacyCameraShim"

#define DUMMY_WIDTH 1280
#define DUMMY_HEIGHT 720
#define DUMMY_BUF_SIZE (DUMMY_WIDTH * DUMMY_HEIGHT * 2)
#define MAX_APP_BUFS 16

/* Verified 16x16 black JPEG frame (221 bytes) */
static const uint8_t k_black_jpeg[221] = {
    0xff, 0xd8, 0xff, 0xe0, 0x00, 0x10, 0x4a, 0x46, 0x49, 0x46, 0x00, 0x01, 0x02, 0x00, 0x00, 0x01,
    0x00, 0x01, 0x00, 0x00, 0xff, 0xfe, 0x00, 0x0f, 0x4c, 0x61, 0x76, 0x63, 0x36, 0x33, 0x2e, 0x31,
    0x2e, 0x31, 0x30, 0x32, 0x00, 0xff, 0xdb, 0x00, 0x43, 0x00, 0x08, 0x04, 0x04, 0x04, 0x04, 0x04,
    0x05, 0x05, 0x05, 0x05, 0x05, 0x05, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06, 0x06,
    0x06, 0x06, 0x06, 0x07, 0x07, 0x07, 0x08, 0x08, 0x08, 0x07, 0x07, 0x07, 0x06, 0x06, 0x07, 0x07,
    0x08, 0x08, 0x08, 0x08, 0x09, 0x09, 0x09, 0x08, 0x08, 0x08, 0x08, 0x09, 0x09, 0x0a, 0x0a, 0x0a,
    0x0c, 0x0c, 0x0b, 0x0b, 0x0e, 0x0e, 0x0e, 0x11, 0x11, 0x14, 0xff, 0xc4, 0x00, 0x4b, 0x00, 0x01,
    0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x08, 0x01, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x10, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x11, 0x01, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
    0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xff, 0xc0, 0x00, 0x11, 0x08, 0x00, 0x10, 0x00, 0x10,
    0x03, 0x01, 0x22, 0x00, 0x02, 0x11, 0x00, 0x03, 0x11, 0x00, 0xff, 0xda, 0x00, 0x0c, 0x03, 0x01,
    0x00, 0x02, 0x11, 0x03, 0x11, 0x00, 0x3f, 0x00, 0x9f, 0xc0, 0x07, 0xff, 0xd9,
};

struct virtual_cam {
    int app_fd;
    int open_flags;
    int is_active;
    int is_streaming;
    int authorized;
    int real_fd;
    int is_dummy;
    int switching;
    char path[64];
    char card_name[64];
    struct v4l2_format fmt;
    uint32_t host_pid;
    char app_id[256];

    uint32_t sequence;

    // App-facing persistent mmap buffers
    void *app_bufs[MAX_APP_BUFS];
    size_t app_buf_size;
    int app_buf_count;
    int buf_queued[MAX_APP_BUFS];
    int q_ring[MAX_APP_BUFS];
    int q_head;
    int q_tail;
    int q_count;

    // Real PipeWire-V4L2 buffers (decoupled from app_buf_count)
    void *real_bufs[MAX_APP_BUFS];
    size_t real_buf_lens[MAX_APP_BUFS];
    int real_buf_count;

    // Dummy thread
    pthread_t dummy_thread;
    int dummy_stop_efd;
    atomic_int dummy_running;

    // Real poll relay thread
    pthread_t relay_thread;
    int relay_stop_efd;
    atomic_int relay_running;
};

#define MAX_VIRT_CAMS 16
static struct virtual_cam g_cams[MAX_VIRT_CAMS];

struct state_report {
    int slot;
    char dev_path[64];
    char card_name[64];
    int dummy;
    int streaming;
};

#define MAX_STATE_QUEUE 64
static struct state_report g_state_queue[MAX_STATE_QUEUE];
static int g_state_q_head = 0;
static int g_state_q_tail = 0;
static int g_state_q_count = 0;
static int g_dbus_wake_efd = -1;
static pthread_t g_dbus_worker_thread;

static int ensure_v4l2_loaded(void) {
    pthread_mutex_lock(&g_v4l2_lock);
    if (g_v4l2_handle) {
        int ok = v4l2_open && v4l2_close && v4l2_ioctl && v4l2_mmap && v4l2_munmap;
        pthread_mutex_unlock(&g_v4l2_lock);
        return ok;
    }
    const char *path = getenv("PW_V4L2_PATH");
#ifdef PW_V4L2_PATH
    if (!path || !*path) path = PW_V4L2_PATH;
#endif
    if (!path || !*path) {
        pthread_mutex_unlock(&g_v4l2_lock);
        return 0;
    }
    g_v4l2_handle = dlopen(path, RTLD_LAZY | RTLD_LOCAL);
    if (!g_v4l2_handle) {
        fprintf(stderr, "[pw-portal-shim] dlopen(%s) failed: %s\n", path, dlerror());
        pthread_mutex_unlock(&g_v4l2_lock);
        return 0;
    }
    v4l2_open = dlsym(g_v4l2_handle, "open");
    v4l2_close = dlsym(g_v4l2_handle, "close");
    v4l2_ioctl = dlsym(g_v4l2_handle, "ioctl");
    v4l2_mmap = dlsym(g_v4l2_handle, "mmap");
    v4l2_mmap64 = dlsym(g_v4l2_handle, "mmap64");
    v4l2_munmap = dlsym(g_v4l2_handle, "munmap");
    int ok = v4l2_open && v4l2_close && v4l2_ioctl && v4l2_mmap && v4l2_munmap;
    pthread_mutex_unlock(&g_v4l2_lock);
    return ok;
}

static void init_fops_impl(void) {
    real_open = dlsym(RTLD_NEXT, "open");
    real_open64 = dlsym(RTLD_NEXT, "open64");
    real_openat = dlsym(RTLD_NEXT, "openat");
    real_openat64 = dlsym(RTLD_NEXT, "openat64");
    real_close = dlsym(RTLD_NEXT, "close");
    real_ioctl = dlsym(RTLD_NEXT, "ioctl");
    real_mmap = dlsym(RTLD_NEXT, "mmap");
    real_mmap64 = dlsym(RTLD_NEXT, "mmap64");
    real_munmap = dlsym(RTLD_NEXT, "munmap");
    real_connect_fd = dlsym(RTLD_DEFAULT, "pw_context_connect_fd");
    if (!real_connect_fd) {
        void *h = dlopen("libpipewire-0.3.so.0", RTLD_LAZY | RTLD_NOLOAD);
        if (h) real_connect_fd = dlsym(h, "pw_context_connect_fd");
    }
}

static void init_fops(void) {
    pthread_once(&g_fops_once, init_fops_impl);
}

// Caller must hold g_cams_lock.
static struct virtual_cam *find_cam_locked(int fd) {
    if (fd < 0) return NULL;
    for (int i = 0; i < MAX_VIRT_CAMS; i++) {
        if (g_cams[i].is_active && g_cams[i].app_fd == fd)
            return &g_cams[i];
    }
    return NULL;
}

static size_t align_page_size(size_t sz) {
    long ps = sysconf(_SC_PAGESIZE);
    size_t page = (ps > 0) ? (size_t)ps : 4096;
    if (sz == 0) sz = page;
    return (sz + page - 1) & ~(page - 1);
}

static uint32_t calc_fmt_sizeimage(const struct v4l2_format *fmt) {
    uint32_t w = fmt->fmt.pix.width ? fmt->fmt.pix.width : DUMMY_WIDTH;
    uint32_t h = fmt->fmt.pix.height ? fmt->fmt.pix.height : DUMMY_HEIGHT;
    uint32_t fourcc = fmt->fmt.pix.pixelformat;
    uint32_t sz = fmt->fmt.pix.sizeimage;

    if (fourcc == V4L2_PIX_FMT_MJPEG || fourcc == V4L2_PIX_FMT_JPEG) {
        uint32_t min_sz = w * h;
        if (min_sz < 65536) min_sz = 65536;
        return sz > min_sz ? sz : min_sz;
    }
    if (fourcc == V4L2_PIX_FMT_NV12 || fourcc == V4L2_PIX_FMT_NV21 ||
        fourcc == V4L2_PIX_FMT_YUV420 || fourcc == V4L2_PIX_FMT_YVU420) {
        uint32_t yuv_sz = (w * h * 3) / 2;
        return sz > yuv_sz ? sz : yuv_sz;
    }
    if (fourcc == V4L2_PIX_FMT_RGB24 || fourcc == V4L2_PIX_FMT_BGR24) {
        uint32_t rgb_sz = w * h * 3;
        return sz > rgb_sz ? sz : rgb_sz;
    }
    if (fourcc == V4L2_PIX_FMT_RGB32 || fourcc == V4L2_PIX_FMT_BGR32 ||
        fourcc == V4L2_PIX_FMT_XRGB32 || fourcc == V4L2_PIX_FMT_ABGR32) {
        uint32_t rgba_sz = w * h * 4;
        return sz > rgba_sz ? sz : rgba_sz;
    }
    uint32_t yuyv_sz = w * h * 2;
    return sz > yuyv_sz ? sz : yuyv_sz;
}

static uint32_t fill_black_frame(void *dst, size_t dst_cap, const struct v4l2_format *fmt) {
    uint32_t w = fmt->fmt.pix.width ? fmt->fmt.pix.width : DUMMY_WIDTH;
    uint32_t h = fmt->fmt.pix.height ? fmt->fmt.pix.height : DUMMY_HEIGHT;
    uint32_t fourcc = fmt->fmt.pix.pixelformat;

    if (!dst || dst_cap == 0)
        return 0;

    if (fourcc == V4L2_PIX_FMT_MJPEG || fourcc == V4L2_PIX_FMT_JPEG) {
        size_t len = sizeof(k_black_jpeg);
        if (len > dst_cap) len = dst_cap;
        memcpy(dst, k_black_jpeg, len);
        return (uint32_t)len;
    }

    if (fourcc == V4L2_PIX_FMT_NV12 || fourcc == V4L2_PIX_FMT_NV21 ||
        fourcc == V4L2_PIX_FMT_YUV420 || fourcc == V4L2_PIX_FMT_YVU420) {
        size_t y_plane = (size_t)w * (size_t)h;
        size_t total = (y_plane * 3) / 2;
        if (total > dst_cap) total = dst_cap;
        if (y_plane > total) y_plane = total;
        memset(dst, 0x00, y_plane);
        if (total > y_plane)
            memset((uint8_t *)dst + y_plane, 0x80, total - y_plane);
        return (uint32_t)total;
    }

    if (fourcc == V4L2_PIX_FMT_RGB24 || fourcc == V4L2_PIX_FMT_BGR24) {
        size_t total = (size_t)w * (size_t)h * 3;
        if (total > dst_cap) total = dst_cap;
        memset(dst, 0x00, total);
        return (uint32_t)total;
    }

    if (fourcc == V4L2_PIX_FMT_RGB32 || fourcc == V4L2_PIX_FMT_BGR32 ||
        fourcc == V4L2_PIX_FMT_XRGB32 || fourcc == V4L2_PIX_FMT_ABGR32) {
        size_t total = (size_t)w * (size_t)h * 4;
        if (total > dst_cap) total = dst_cap;
        memset(dst, 0x00, total);
        return (uint32_t)total;
    }

    size_t total = (size_t)w * (size_t)h * 2;
    if (total > dst_cap) total = dst_cap;
    uint8_t *p = (uint8_t *)dst;
    for (size_t j = 0; j + 3 < total; j += 4) {
        p[j] = 0x00;
        p[j + 1] = 0x80;
        p[j + 2] = 0x00;
        p[j + 3] = 0x80;
    }
    return (uint32_t)total;
}

static void read_hardware_camera_name(const char *dev_path, char *out_name, size_t max_len) {
    const char *base = strrchr(dev_path, '/');
    if (!base) base = dev_path;
    else base++;

    char sys_path[128];
    snprintf(sys_path, sizeof(sys_path), "/sys/class/video4linux/%s/name", base);
    int fd = real_open ? real_open(sys_path, O_RDONLY) : -1;
    if (fd >= 0) {
        ssize_t n = read(fd, out_name, max_len - 1);
        if (real_close) real_close(fd);
        else close(fd);
        if (n > 0) {
            out_name[n] = '\0';
            char *colon = strchr(out_name, ':');
            if (colon) *colon = '\0';
            char *nl = strchr(out_name, '\n');
            if (nl) *nl = '\0';
            return;
        }
    }
    strncpy(out_name, "Camera", max_len - 1);
    out_name[max_len - 1] = '\0';
}

static void enqueue_state_report(int slot, const char *dev_path, const char *card_name,
                                 int dummy, int streaming) {
    pthread_mutex_lock(&g_dbus_queue_lock);
    if (g_dbus_wake_efd < 0) {
        pthread_mutex_unlock(&g_dbus_queue_lock);
        return;
    }
    if (g_state_q_count < MAX_STATE_QUEUE) {
        struct state_report *r = &g_state_queue[g_state_q_tail];
        r->slot = slot;
        snprintf(r->dev_path, sizeof(r->dev_path), "%s", dev_path ? dev_path : "");
        snprintf(r->card_name, sizeof(r->card_name), "%s", card_name ? card_name : "Camera");
        r->dummy = dummy ? 1 : 0;
        r->streaming = streaming ? 1 : 0;
        g_state_q_tail = (g_state_q_tail + 1) % MAX_STATE_QUEUE;
        g_state_q_count++;
    }
    int wake_fd = g_dbus_wake_efd;
    pthread_mutex_unlock(&g_dbus_queue_lock);

    if (wake_fd >= 0) {
        uint64_t one = 1;
        if (write(wake_fd, &one, sizeof(one)) < 0) {
            // Best-effort wakeup
        }
    }
}

static void *dummy_frame_emitter(void *arg) {
    struct virtual_cam *cam = (struct virtual_cam *)arg;
    int app_fd = cam->app_fd;
    int stop_efd = cam->dummy_stop_efd;
    int tfd = timerfd_create(CLOCK_MONOTONIC, TFD_CLOEXEC | TFD_NONBLOCK);
    if (tfd < 0) {
        return NULL;
    }
    struct itimerspec its = {
        .it_interval = { .tv_sec = 0, .tv_nsec = 33333333 },
        .it_value = { .tv_sec = 0, .tv_nsec = 33333333 },
    };
    if (timerfd_settime(tfd, 0, &its, NULL) < 0) {
        if (real_close) real_close(tfd);
        else close(tfd);
        return NULL;
    }
    struct pollfd pfds[2] = {
        { .fd = tfd, .events = POLLIN, .revents = 0 },
        { .fd = stop_efd, .events = POLLIN, .revents = 0 },
    };
    uint64_t val = 1;
    while (atomic_load(&cam->dummy_running)) {
        int r = poll(pfds, 2, -1);
        if (r < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if ((pfds[1].revents & (POLLIN | POLLERR | POLLHUP)) != 0 ||
            !atomic_load(&cam->dummy_running)) {
            break;
        }
        if ((pfds[0].revents & POLLIN) != 0) {
            uint64_t expirations = 0;
            if (read(tfd, &expirations, sizeof(expirations)) < 0) {
                // Non-blocking drain
            }
            if (write(app_fd, &val, sizeof(val)) < 0) {
                // Best-effort notify
            }
        }
    }
    if (real_close) real_close(tfd);
    else close(tfd);
    return NULL;
}

static void *real_poll_relay(void *arg) {
    struct virtual_cam *cam = (struct virtual_cam *)arg;
    int rfd = cam->real_fd;
    int app_fd = cam->app_fd;
    int stop_efd = cam->relay_stop_efd;
    struct pollfd pfds[2] = {
        { .fd = rfd, .events = POLLIN, .revents = 0 },
        { .fd = stop_efd, .events = POLLIN, .revents = 0 },
    };
    uint64_t val = 0;
    uint64_t one = 1;

    while (atomic_load(&cam->relay_running)) {
        pfds[0].revents = 0;
        pfds[1].revents = 0;
        int r = poll(pfds, 2, -1);
        if (r < 0) {
            if (errno == EINTR) continue;
            break;
        }
        if ((pfds[1].revents & (POLLIN | POLLERR | POLLHUP)) != 0 ||
            !atomic_load(&cam->relay_running)) {
            break;
        }
        if ((pfds[0].revents & (POLLERR | POLLHUP | POLLNVAL)) != 0) {
            break;
        }
        if ((pfds[0].revents & POLLIN) != 0) {
            if (read(rfd, &val, sizeof(val)) < 0 && errno != EAGAIN) {
                break;
            }
            if (write(app_fd, &one, sizeof(one)) < 0) {
                // Best-effort notify
            }
        }
    }
    return NULL;
}

// Caller must NOT hold g_cams_lock.
static void stop_dummy_thread(struct virtual_cam *cam) {
    pthread_t th = 0;
    int stop_efd = -1;
    int had = 0;

    pthread_mutex_lock(&g_cams_lock);
    if (atomic_exchange(&cam->dummy_running, 0)) {
        had = 1;
        th = cam->dummy_thread;
    }
    stop_efd = cam->dummy_stop_efd;
    cam->dummy_stop_efd = -1;
    pthread_mutex_unlock(&g_cams_lock);

    if (had) {
        if (stop_efd >= 0) {
            uint64_t one = 1;
            if (write(stop_efd, &one, sizeof(one)) < 0) {}
        }
        pthread_join(th, NULL);
    }
    if (stop_efd >= 0) {
        if (real_close) real_close(stop_efd);
        else close(stop_efd);
    }
}

// Caller must NOT hold g_cams_lock.
static void stop_relay_thread(struct virtual_cam *cam) {
    pthread_t th = 0;
    int stop_efd = -1;
    int had = 0;

    pthread_mutex_lock(&g_cams_lock);
    if (atomic_exchange(&cam->relay_running, 0)) {
        had = 1;
        th = cam->relay_thread;
    }
    stop_efd = cam->relay_stop_efd;
    cam->relay_stop_efd = -1;
    pthread_mutex_unlock(&g_cams_lock);

    if (had) {
        if (stop_efd >= 0) {
            uint64_t one = 1;
            if (write(stop_efd, &one, sizeof(one)) < 0) {}
        }
        pthread_join(th, NULL);
    }
    if (stop_efd >= 0) {
        if (real_close) real_close(stop_efd);
        else close(stop_efd);
    }
}

// Caller must hold g_cams_lock.
static void start_dummy_thread_locked(struct virtual_cam *cam) {
    if (!atomic_exchange(&cam->dummy_running, 1)) {
        cam->dummy_stop_efd = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
        if (cam->dummy_stop_efd < 0 ||
            pthread_create(&cam->dummy_thread, NULL, dummy_frame_emitter, cam) != 0) {
            if (cam->dummy_stop_efd >= 0) {
                if (real_close) real_close(cam->dummy_stop_efd);
                else close(cam->dummy_stop_efd);
                cam->dummy_stop_efd = -1;
            }
            atomic_store(&cam->dummy_running, 0);
        }
    }
}

// Caller must hold g_cams_lock.
static void start_relay_thread_locked(struct virtual_cam *cam) {
    if (cam->real_fd < 0) return;
    if (!atomic_exchange(&cam->relay_running, 1)) {
        cam->relay_stop_efd = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
        if (cam->relay_stop_efd < 0 ||
            pthread_create(&cam->relay_thread, NULL, real_poll_relay, cam) != 0) {
            if (cam->relay_stop_efd >= 0) {
                if (real_close) real_close(cam->relay_stop_efd);
                else close(cam->relay_stop_efd);
                cam->relay_stop_efd = -1;
            }
            atomic_store(&cam->relay_running, 0);
        }
    }
}

static int call_open_pipewire_remote(DBusConnection *conn) {
    DBusError err;
    dbus_error_init(&err);

    DBusMessage *msg = dbus_message_new_method_call(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Camera",
        "OpenPipeWireRemote"
    );
    if (!msg) return -1;

    DBusMessageIter iter, dict;
    dbus_message_iter_init_append(msg, &iter);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    dbus_message_iter_close_container(&iter, &dict);

    DBusMessage *reply = dbus_connection_send_with_reply_and_block(
        conn, msg, DBUS_TIMEOUT_USE_DEFAULT, &err);
    dbus_message_unref(msg);
    if (!reply) {
        fprintf(stderr, "[pw-portal-shim] OpenPipeWireRemote failed: %s\n", err.message);
        dbus_error_free(&err);
        return -1;
    }

    int pw_fd = -1;
    if (!dbus_message_get_args(reply, &err, DBUS_TYPE_UNIX_FD, &pw_fd, DBUS_TYPE_INVALID)) {
        if (dbus_error_is_set(&err)) {
            fprintf(stderr, "[pw-portal-shim] OpenPipeWireRemote parse failed: %s\n", err.message);
            dbus_error_free(&err);
        }
        pw_fd = -1;
    }
    dbus_message_unref(reply);
    return pw_fd;
}

static int open_pipewire_remote_only(void) {
    dbus_threads_init_default();
    DBusError err;
    dbus_error_init(&err);

    DBusConnection *conn = dbus_bus_get_private(DBUS_BUS_SESSION, &err);
    if (!conn) {
        fprintf(stderr, "[pw-portal-shim] Failed to connect to session bus: %s\n", err.message);
        dbus_error_free(&err);
        return -1;
    }
    dbus_connection_set_exit_on_disconnect(conn, FALSE);
    int pw_fd = call_open_pipewire_remote(conn);
    dbus_connection_close(conn);
    dbus_connection_unref(conn);
    return pw_fd;
}

static int request_camera_remote_from_portal(void) {
    dbus_threads_init_default();
    DBusError err;
    dbus_error_init(&err);

    DBusConnection *conn = dbus_bus_get_private(DBUS_BUS_SESSION, &err);
    if (!conn) {
        fprintf(stderr, "[pw-portal-shim] Failed to connect to session bus: %s\n", err.message);
        dbus_error_free(&err);
        return -1;
    }
    dbus_connection_set_exit_on_disconnect(conn, FALSE);

    int pw_fd = -1;
    char *path_copy = NULL;

    DBusMessage *msg = dbus_message_new_method_call(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Camera",
        "AccessCamera"
    );
    if (!msg) goto out;

    DBusMessageIter iter, dict;
    dbus_message_iter_init_append(msg, &iter);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    dbus_message_iter_close_container(&iter, &dict);

    DBusMessage *reply = dbus_connection_send_with_reply_and_block(conn, msg, DBUS_TIMEOUT_USE_DEFAULT, &err);
    dbus_message_unref(msg);
    if (!reply) {
        fprintf(stderr, "[pw-portal-shim] AccessCamera call failed: %s\n", err.message);
        dbus_error_free(&err);
        goto out;
    }

    const char *req_path = NULL;
    dbus_bool_t got_path = dbus_message_get_args(
        reply, &err, DBUS_TYPE_OBJECT_PATH, &req_path, DBUS_TYPE_INVALID);
    if (!got_path || !req_path) {
        if (dbus_error_is_set(&err)) {
            fprintf(stderr, "[pw-portal-shim] AccessCamera reply parse failed: %s\n", err.message);
            dbus_error_free(&err);
        }
        dbus_message_unref(reply);
        goto out;
    }
    path_copy = strdup(req_path);
    dbus_message_unref(reply);
    if (!path_copy) goto out;

    char match[512];
    snprintf(match, sizeof(match),
             "type='signal',interface='org.freedesktop.portal.Request',member='Response',path='%s'",
             path_copy);
    dbus_bus_add_match(conn, match, &err);
    if (dbus_error_is_set(&err)) {
        fprintf(stderr, "[pw-portal-shim] dbus_bus_add_match failed: %s\n", err.message);
        dbus_error_free(&err);
        goto out;
    }
    dbus_connection_flush(conn);

    int granted = 0;
    while (dbus_connection_read_write_dispatch(conn, -1)) {
        DBusMessage *sig = dbus_connection_pop_message(conn);
        if (!sig) continue;
        const char *sig_path = dbus_message_get_path(sig);
        if (dbus_message_is_signal(sig, "org.freedesktop.portal.Request", "Response") &&
            sig_path && strcmp(sig_path, path_copy) == 0) {
            uint32_t code = 1;
            DBusMessageIter s_iter;
            if (dbus_message_iter_init(sig, &s_iter) &&
                dbus_message_iter_get_arg_type(&s_iter) == DBUS_TYPE_UINT32) {
                dbus_message_iter_get_basic(&s_iter, &code);
            }
            if (code == 0) granted = 1;
            dbus_message_unref(sig);
            break;
        }
        dbus_message_unref(sig);
    }

    if (!granted) {
        fprintf(stderr, "[pw-portal-shim] Camera permission denied by user - switching to dummy output\n");
        goto out;
    }

    pw_fd = call_open_pipewire_remote(conn);

out:
    free(path_copy);
    dbus_connection_close(conn);
    dbus_connection_unref(conn);
    return pw_fd;
}

static void teardown_real_stream(struct virtual_cam *cam) {
    stop_relay_thread(cam);

    int rfd = -1;
    void *rbufs[MAX_APP_BUFS] = {0};
    size_t rlens[MAX_APP_BUFS] = {0};
    int rcnt = 0;

    pthread_mutex_lock(&g_cams_lock);
    rfd = cam->real_fd;
    cam->real_fd = -1;
    rcnt = cam->real_buf_count;
    cam->real_buf_count = 0;
    for (int i = 0; i < rcnt && i < MAX_APP_BUFS; i++) {
        rbufs[i] = cam->real_bufs[i];
        rlens[i] = cam->real_buf_lens[i];
        cam->real_bufs[i] = NULL;
        cam->real_buf_lens[i] = 0;
    }
    pthread_mutex_unlock(&g_cams_lock);

    if (rfd >= 0) {
        enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        if (v4l2_ioctl) v4l2_ioctl(rfd, VIDIOC_STREAMOFF, &type);
        else if (real_ioctl) real_ioctl(rfd, VIDIOC_STREAMOFF, &type);
    }
    for (int i = 0; i < rcnt && i < MAX_APP_BUFS; i++) {
        if (rbufs[i] && rbufs[i] != MAP_FAILED) {
            if (v4l2_munmap) v4l2_munmap(rbufs[i], rlens[i]);
            else if (real_munmap) real_munmap(rbufs[i], rlens[i]);
        }
    }
    if (rfd >= 0) {
        if (v4l2_close) v4l2_close(rfd);
        else if (real_close) real_close(rfd);
    }
}

static int setup_real_stream_with_portal_fd(const char *cam_path, struct v4l2_format *io_fmt,
                                            int desired_count, int portal_fd,
                                            int *out_rfd, void *out_rbufs[MAX_APP_BUFS],
                                            size_t out_rlens[MAX_APP_BUFS], int *out_rcnt) {
    int real_cam_fd = -1;
    pthread_mutex_lock(&g_portal_open_lock);
    atomic_store(&g_current_portal_fd, portal_fd);
    if (ensure_v4l2_loaded() && v4l2_open) {
        real_cam_fd = v4l2_open(cam_path, O_RDWR | O_NONBLOCK);
    }
    int leftover = atomic_exchange(&g_current_portal_fd, -1);
    pthread_mutex_unlock(&g_portal_open_lock);

    if (leftover >= 0) {
        if (real_close) real_close(leftover);
        else close(leftover);
    }
    if (real_cam_fd < 0)
        return -1;

    struct v4l2_format fmt = *io_fmt;
    int sret = v4l2_ioctl ? v4l2_ioctl(real_cam_fd, VIDIOC_S_FMT, &fmt)
                          : real_ioctl(real_cam_fd, VIDIOC_S_FMT, &fmt);
    if (sret == 0) {
        *io_fmt = fmt;
    }

    struct v4l2_requestbuffers rrb;
    memset(&rrb, 0, sizeof(rrb));
    rrb.count = desired_count > 0 ? (uint32_t)desired_count : 4;
    if (rrb.count > MAX_APP_BUFS) rrb.count = MAX_APP_BUFS;
    rrb.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    rrb.memory = V4L2_MEMORY_MMAP;

    int qret = v4l2_ioctl ? v4l2_ioctl(real_cam_fd, VIDIOC_REQBUFS, &rrb)
                          : real_ioctl(real_cam_fd, VIDIOC_REQBUFS, &rrb);
    if (qret < 0 || rrb.count == 0) {
        if (v4l2_close) v4l2_close(real_cam_fd);
        else if (real_close) real_close(real_cam_fd);
        return -1;
    }

    int cnt = (int)rrb.count;
    if (cnt > MAX_APP_BUFS) cnt = MAX_APP_BUFS;

    for (int i = 0; i < cnt; i++) {
        struct v4l2_buffer qb;
        memset(&qb, 0, sizeof(qb));
        qb.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        qb.memory = V4L2_MEMORY_MMAP;
        qb.index = (uint32_t)i;
        int bret = v4l2_ioctl ? v4l2_ioctl(real_cam_fd, VIDIOC_QUERYBUF, &qb)
                              : real_ioctl(real_cam_fd, VIDIOC_QUERYBUF, &qb);
        if (bret < 0) {
            for (int j = 0; j < i; j++) {
                if (out_rbufs[j] && out_rbufs[j] != MAP_FAILED) {
                    if (v4l2_munmap) v4l2_munmap(out_rbufs[j], out_rlens[j]);
                    else if (real_munmap) real_munmap(out_rbufs[j], out_rlens[j]);
                }
            }
            if (v4l2_close) v4l2_close(real_cam_fd);
            else if (real_close) real_close(real_cam_fd);
            return -1;
        }
        void *ptr = v4l2_mmap
            ? v4l2_mmap(NULL, qb.length, PROT_READ | PROT_WRITE, MAP_SHARED, real_cam_fd, (off_t)qb.m.offset)
            : real_mmap(NULL, qb.length, PROT_READ | PROT_WRITE, MAP_SHARED, real_cam_fd, (off_t)qb.m.offset);
        if (ptr == MAP_FAILED) {
            for (int j = 0; j < i; j++) {
                if (out_rbufs[j] && out_rbufs[j] != MAP_FAILED) {
                    if (v4l2_munmap) v4l2_munmap(out_rbufs[j], out_rlens[j]);
                    else if (real_munmap) real_munmap(out_rbufs[j], out_rlens[j]);
                }
            }
            if (v4l2_close) v4l2_close(real_cam_fd);
            else if (real_close) real_close(real_cam_fd);
            return -1;
        }
        out_rbufs[i] = ptr;
        out_rlens[i] = qb.length;
    }

    *out_rfd = real_cam_fd;
    *out_rcnt = cnt;
    return 0;
}

static int start_real_stream_capture(int rfd, int rcnt) {
    for (int i = 0; i < rcnt; i++) {
        struct v4l2_buffer qb;
        memset(&qb, 0, sizeof(qb));
        qb.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        qb.memory = V4L2_MEMORY_MMAP;
        qb.index = (uint32_t)i;
        int ret = v4l2_ioctl ? v4l2_ioctl(rfd, VIDIOC_QBUF, &qb)
                             : real_ioctl(rfd, VIDIOC_QBUF, &qb);
        if (ret < 0) return -1;
    }
    enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
    int sret = v4l2_ioctl ? v4l2_ioctl(rfd, VIDIOC_STREAMON, &type)
                          : real_ioctl(rfd, VIDIOC_STREAMON, &type);
    return sret;
}

static void switch_cam_to_dummy(int slot) {
    struct virtual_cam *cam = &g_cams[slot];
    char dev_path[64] = {0};
    char card_name[64] = {0};

    pthread_mutex_lock(&g_cams_lock);
    if (!cam->is_active || !cam->is_streaming || cam->is_dummy) {
        pthread_mutex_unlock(&g_cams_lock);
        return;
    }
    cam->switching = 1;
    snprintf(dev_path, sizeof(dev_path), "%s", cam->path);
    snprintf(card_name, sizeof(card_name), "%s", cam->card_name);
    pthread_mutex_unlock(&g_cams_lock);

    teardown_real_stream(cam);

    pthread_mutex_lock(&g_cams_lock);
    if (cam->is_active) {
        for (int i = 0; i < cam->app_buf_count; i++) {
            if (cam->app_bufs[i])
                fill_black_frame(cam->app_bufs[i], cam->app_buf_size, &cam->fmt);
        }
        cam->is_dummy = 1;
        cam->switching = 0;
        if (cam->is_streaming) {
            uint64_t one = 1;
            if (write(cam->app_fd, &one, sizeof(one)) < 0) {}
            start_dummy_thread_locked(cam);
        }
    } else {
        cam->switching = 0;
    }
    pthread_mutex_unlock(&g_cams_lock);

    enqueue_state_report(slot, dev_path, card_name, 1, 1);
}

static void switch_cam_to_real(int slot) {
    struct virtual_cam *cam = &g_cams[slot];
    char cam_path[64] = {0};
    char card_name[64] = {0};
    struct v4l2_format saved_fmt;
    int desired_count = 4;

    pthread_mutex_lock(&g_cams_lock);
    if (!cam->is_active || !cam->is_streaming || !cam->is_dummy) {
        pthread_mutex_unlock(&g_cams_lock);
        return;
    }
    cam->switching = 1;
    snprintf(cam_path, sizeof(cam_path), "%s", cam->path);
    snprintf(card_name, sizeof(card_name), "%s", cam->card_name);
    saved_fmt = cam->fmt;
    if (cam->app_buf_count > 0)
        desired_count = cam->app_buf_count;
    pthread_mutex_unlock(&g_cams_lock);

    int portal_fd = open_pipewire_remote_only();
    if (portal_fd < 0) {
        pthread_mutex_lock(&g_cams_lock);
        cam->switching = 0;
        pthread_mutex_unlock(&g_cams_lock);
        return;
    }

    int new_rfd = -1;
    void *new_rbufs[MAX_APP_BUFS] = {0};
    size_t new_rlens[MAX_APP_BUFS] = {0};
    int new_rcnt = 0;
    if (setup_real_stream_with_portal_fd(cam_path, &saved_fmt, desired_count, portal_fd,
                                         &new_rfd, new_rbufs, new_rlens, &new_rcnt) < 0) {
        pthread_mutex_lock(&g_cams_lock);
        cam->switching = 0;
        pthread_mutex_unlock(&g_cams_lock);
        return;
    }

    if (start_real_stream_capture(new_rfd, new_rcnt) < 0) {
        for (int i = 0; i < new_rcnt; i++) {
            if (new_rbufs[i] && new_rbufs[i] != MAP_FAILED) {
                if (v4l2_munmap) v4l2_munmap(new_rbufs[i], new_rlens[i]);
                else if (real_munmap) real_munmap(new_rbufs[i], new_rlens[i]);
            }
        }
        if (v4l2_close) v4l2_close(new_rfd);
        else if (real_close) real_close(new_rfd);
        pthread_mutex_lock(&g_cams_lock);
        cam->switching = 0;
        pthread_mutex_unlock(&g_cams_lock);
        return;
    }

    stop_dummy_thread(cam);

    pthread_mutex_lock(&g_cams_lock);
    if (!cam->is_active || !cam->is_streaming) {
        cam->switching = 0;
        pthread_mutex_unlock(&g_cams_lock);
        enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        if (v4l2_ioctl) v4l2_ioctl(new_rfd, VIDIOC_STREAMOFF, &type);
        else if (real_ioctl) real_ioctl(new_rfd, VIDIOC_STREAMOFF, &type);
        for (int i = 0; i < new_rcnt; i++) {
            if (new_rbufs[i] && new_rbufs[i] != MAP_FAILED) {
                if (v4l2_munmap) v4l2_munmap(new_rbufs[i], new_rlens[i]);
                else if (real_munmap) real_munmap(new_rbufs[i], new_rlens[i]);
            }
        }
        if (v4l2_close) v4l2_close(new_rfd);
        else if (real_close) real_close(new_rfd);
        return;
    }

    cam->real_fd = new_rfd;
    cam->real_buf_count = new_rcnt;
    for (int i = 0; i < new_rcnt; i++) {
        cam->real_bufs[i] = new_rbufs[i];
        cam->real_buf_lens[i] = new_rlens[i];
    }
    cam->is_dummy = 0;
    cam->switching = 0;
    start_relay_thread_locked(cam);
    pthread_mutex_unlock(&g_cams_lock);

    enqueue_state_report(slot, cam_path, card_name, 0, 1);
}

#define MAX_DBUS_WATCHES 8
struct watch_list {
    DBusWatch *items[MAX_DBUS_WATCHES];
};

static dbus_bool_t on_dbus_add_watch(DBusWatch *watch, void *data) {
    struct watch_list *wl = (struct watch_list *)data;
    for (int i = 0; i < MAX_DBUS_WATCHES; i++) {
        if (!wl->items[i]) {
            wl->items[i] = watch;
            return TRUE;
        }
    }
    return FALSE;
}

static void on_dbus_remove_watch(DBusWatch *watch, void *data) {
    struct watch_list *wl = (struct watch_list *)data;
    for (int i = 0; i < MAX_DBUS_WATCHES; i++) {
        if (wl->items[i] == watch)
            wl->items[i] = NULL;
    }
}

static void on_dbus_watch_toggled(DBusWatch *watch, void *data) {
    (void)watch;
    (void)data;
    if (g_dbus_wake_efd >= 0) {
        uint64_t one = 1;
        if (write(g_dbus_wake_efd, &one, sizeof(one)) < 0) {}
    }
}

static void send_update_state(DBusConnection *conn, const struct state_report *rep) {
    DBusMessage *msg = dbus_message_new_method_call(
        SHIM_BUS_NAME, SHIM_OBJ_PATH, SHIM_IFACE, "UpdateState");
    if (!msg) return;

    const char *p_dev = rep->dev_path;
    const char *p_card = rep->card_name;
    dbus_bool_t d_dummy = rep->dummy ? TRUE : FALSE;
    dbus_bool_t d_stream = rep->streaming ? TRUE : FALSE;

    if (!dbus_message_append_args(msg,
            DBUS_TYPE_STRING, &p_dev,
            DBUS_TYPE_STRING, &p_card,
            DBUS_TYPE_BOOLEAN, &d_dummy,
            DBUS_TYPE_BOOLEAN, &d_stream,
            DBUS_TYPE_INVALID)) {
        dbus_message_unref(msg);
        return;
    }

    DBusError err;
    dbus_error_init(&err);
    DBusMessage *reply = dbus_connection_send_with_reply_and_block(conn, msg, 2000, &err);
    dbus_message_unref(msg);
    if (!reply) {
        if (dbus_error_is_set(&err)) dbus_error_free(&err);
        return;
    }

    uint32_t host_pid = 0;
    const char *app_id = NULL;
    if (dbus_message_get_args(reply, &err,
            DBUS_TYPE_UINT32, &host_pid,
            DBUS_TYPE_STRING, &app_id,
            DBUS_TYPE_INVALID)) {
        if (rep->slot >= 0 && rep->slot < MAX_VIRT_CAMS) {
            pthread_mutex_lock(&g_cams_lock);
            if (g_cams[rep->slot].is_active) {
                g_cams[rep->slot].host_pid = host_pid;
                if (app_id)
                    snprintf(g_cams[rep->slot].app_id, sizeof(g_cams[rep->slot].app_id), "%s", app_id);
            }
            pthread_mutex_unlock(&g_cams_lock);
        }
    } else if (dbus_error_is_set(&err)) {
        dbus_error_free(&err);
    }
    dbus_message_unref(reply);
}

static void handle_camera_access_signal(DBusMessage *sig) {
    uint32_t pid = 0;
    const char *app_id = NULL;
    dbus_bool_t granted = FALSE;
    DBusError err;
    dbus_error_init(&err);

    if (!dbus_message_get_args(sig, &err,
            DBUS_TYPE_UINT32, &pid,
            DBUS_TYPE_STRING, &app_id,
            DBUS_TYPE_BOOLEAN, &granted,
            DBUS_TYPE_INVALID)) {
        if (dbus_error_is_set(&err)) dbus_error_free(&err);
        return;
    }

    int matching[MAX_VIRT_CAMS];
    int n_match = 0;

    pthread_mutex_lock(&g_cams_lock);
    for (int i = 0; i < MAX_VIRT_CAMS; i++) {
        struct virtual_cam *cam = &g_cams[i];
        if (!cam->is_active || !cam->is_streaming)
            continue;
        int match = 0;
        if (pid != 0 && cam->host_pid != 0)
            match = (cam->host_pid == pid);
        else if (app_id && *app_id && cam->app_id[0] != '\0')
            match = (strcmp(cam->app_id, app_id) == 0);
        if (match)
            matching[n_match++] = i;
    }
    pthread_mutex_unlock(&g_cams_lock);

    for (int k = 0; k < n_match; k++) {
        if (granted)
            switch_cam_to_real(matching[k]);
        else
            switch_cam_to_dummy(matching[k]);
    }
}

static DBusHandlerResult on_dbus_filter(DBusConnection *conn, DBusMessage *msg, void *user_data) {
    (void)conn;
    (void)user_data;
    if (dbus_message_is_signal(msg, SHIM_IFACE, "CameraAccessChanged")) {
        handle_camera_access_signal(msg);
        return DBUS_HANDLER_RESULT_HANDLED;
    }
    return DBUS_HANDLER_RESULT_NOT_YET_HANDLED;
}

static void *dbus_worker_main(void *arg) {
    (void)arg;
    dbus_threads_init_default();

    DBusError err;
    dbus_error_init(&err);
    DBusConnection *conn = dbus_bus_get_private(DBUS_BUS_SESSION, &err);
    if (!conn) {
        if (dbus_error_is_set(&err)) dbus_error_free(&err);
        return NULL;
    }
    dbus_connection_set_exit_on_disconnect(conn, FALSE);
    dbus_connection_add_filter(conn, on_dbus_filter, NULL, NULL);

    struct watch_list wl;
    memset(&wl, 0, sizeof(wl));
    dbus_connection_set_watch_functions(
        conn, on_dbus_add_watch, on_dbus_remove_watch, on_dbus_watch_toggled, &wl, NULL);

    dbus_bus_add_match(conn,
        "type='signal',interface='" SHIM_IFACE "',member='CameraAccessChanged',path='" SHIM_OBJ_PATH "'",
        &err);
    if (dbus_error_is_set(&err)) dbus_error_free(&err);
    dbus_connection_flush(conn);

    for (;;) {
        // Drain pending state updates
        for (;;) {
            struct state_report rep;
            int has_rep = 0;
            pthread_mutex_lock(&g_dbus_queue_lock);
            if (g_state_q_count > 0) {
                rep = g_state_queue[g_state_q_head];
                g_state_q_head = (g_state_q_head + 1) % MAX_STATE_QUEUE;
                g_state_q_count--;
                has_rep = 1;
            }
            pthread_mutex_unlock(&g_dbus_queue_lock);
            if (!has_rep) break;
            send_update_state(conn, &rep);
        }

        // Dispatch queued incoming D-Bus messages (delivered to on_dbus_filter)
        while (dbus_connection_get_dispatch_status(conn) == DBUS_DISPATCH_DATA_REMAINS) {
            dbus_connection_dispatch(conn);
        }
        dbus_connection_flush(conn);

        struct pollfd pfds[1 + MAX_DBUS_WATCHES];
        DBusWatch *pwatches[1 + MAX_DBUS_WATCHES];
        int nfds = 0;

        pfds[nfds].fd = g_dbus_wake_efd;
        pfds[nfds].events = POLLIN;
        pfds[nfds].revents = 0;
        pwatches[nfds] = NULL;
        nfds++;

        for (int i = 0; i < MAX_DBUS_WATCHES && nfds < 1 + MAX_DBUS_WATCHES; i++) {
            DBusWatch *w = wl.items[i];
            if (!w || !dbus_watch_get_enabled(w)) continue;
            int fd = dbus_watch_get_unix_fd(w);
            if (fd < 0) continue;
            unsigned int flags = dbus_watch_get_flags(w);
            short ev = 0;
            if (flags & DBUS_WATCH_READABLE) ev |= POLLIN;
            if (flags & DBUS_WATCH_WRITABLE) ev |= POLLOUT;
            if (!ev) continue;
            pfds[nfds].fd = fd;
            pfds[nfds].events = ev;
            pfds[nfds].revents = 0;
            pwatches[nfds] = w;
            nfds++;
        }

        int r = poll(pfds, (nfds_t)nfds, -1);
        if (r < 0) {
            if (errno == EINTR) continue;
            break;
        }

        if (pfds[0].revents & POLLIN) {
            uint64_t val = 0;
            if (read(g_dbus_wake_efd, &val, sizeof(val)) < 0) {}
        }

        for (int i = 1; i < nfds; i++) {
            if (pfds[i].revents == 0 || !pwatches[i]) continue;
            unsigned int flags = 0;
            if (pfds[i].revents & POLLIN) flags |= DBUS_WATCH_READABLE;
            if (pfds[i].revents & POLLOUT) flags |= DBUS_WATCH_WRITABLE;
            if (pfds[i].revents & POLLERR) flags |= DBUS_WATCH_ERROR;
            if (pfds[i].revents & POLLHUP) flags |= DBUS_WATCH_HANGUP;
            dbus_watch_handle(pwatches[i], flags);
        }

        if (!dbus_connection_get_is_connected(conn))
            break;
    }

    dbus_connection_close(conn);
    dbus_connection_unref(conn);
    return NULL;
}

static void start_dbus_worker_impl(void) {
    pthread_mutex_lock(&g_dbus_queue_lock);
    g_dbus_wake_efd = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    pthread_mutex_unlock(&g_dbus_queue_lock);
    if (g_dbus_wake_efd >= 0) {
        if (pthread_create(&g_dbus_worker_thread, NULL, dbus_worker_main, NULL) == 0) {
            pthread_detach(g_dbus_worker_thread);
        }
    }
}

static void ensure_dbus_worker(void) {
    pthread_once(&g_dbus_worker_once, start_dbus_worker_impl);
}

// Override pw_context_connect in libpipewire-0.3 to redirect to portal fd when authorized
struct pw_core *pw_context_connect(struct pw_context *context,
                                    struct pw_properties *properties,
                                    size_t user_data_size)
{
    init_fops();
    int fd = atomic_exchange(&g_current_portal_fd, -1);
    if (fd >= 0 && real_connect_fd) {
        fprintf(stderr, "[pw-portal-shim] Connecting PipeWire core with fresh portal fd %d\n", fd);
        return real_connect_fd(context, fd, properties, user_data_size);
    }
    if (fd >= 0) {
        if (real_close) real_close(fd);
        else close(fd);
    }

    struct pw_core *(*real_connect)(struct pw_context *, struct pw_properties *, size_t) =
        dlsym(RTLD_NEXT, "pw_context_connect");
    if (real_connect) return real_connect(context, properties, user_data_size);
    return NULL;
}

static int create_virtual_cam(const char *path, int flags) {
    init_fops();
    int fd = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    if (fd < 0) return -1;

    char card_name[64];
    read_hardware_camera_name(path, card_name, sizeof(card_name));

    pthread_mutex_lock(&g_cams_lock);
    for (int i = 0; i < MAX_VIRT_CAMS; i++) {
        if (!g_cams[i].is_active) {
            struct virtual_cam *cam = &g_cams[i];
            memset(cam, 0, sizeof(*cam));
            cam->app_fd = fd;
            cam->open_flags = flags;
            cam->is_active = 1;
            cam->real_fd = -1;
            cam->dummy_stop_efd = -1;
            cam->relay_stop_efd = -1;
            atomic_store(&cam->dummy_running, 0);
            atomic_store(&cam->relay_running, 0);
            strncpy(cam->path, path, sizeof(cam->path) - 1);
            strncpy(cam->card_name, card_name, sizeof(cam->card_name) - 1);

            cam->fmt.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
            cam->fmt.fmt.pix.width = DUMMY_WIDTH;
            cam->fmt.fmt.pix.height = DUMMY_HEIGHT;
            cam->fmt.fmt.pix.pixelformat = V4L2_PIX_FMT_YUYV;
            cam->fmt.fmt.pix.field = V4L2_FIELD_NONE;
            cam->fmt.fmt.pix.bytesperline = DUMMY_WIDTH * 2;
            cam->fmt.fmt.pix.sizeimage = DUMMY_BUF_SIZE;
            cam->fmt.fmt.pix.colorspace = V4L2_COLORSPACE_SRGB;

            pthread_mutex_unlock(&g_cams_lock);
            ensure_dbus_worker();
            return fd;
        }
    }
    pthread_mutex_unlock(&g_cams_lock);
    if (real_close) real_close(fd);
    else close(fd);
    errno = EMFILE;
    return -1;
}

static int needs_open_mode(int flags) {
#ifdef O_TMPFILE
    return (flags & O_CREAT) != 0 || (flags & O_TMPFILE) == O_TMPFILE;
#else
    return (flags & O_CREAT) != 0;
#endif
}

int open(const char *path, int flags, ...) {
    init_fops();
    mode_t mode = 0;
    int has_mode = needs_open_mode(flags);
    if (has_mode) {
        va_list args;
        va_start(args, flags);
        mode = va_arg(args, mode_t);
        va_end(args);
    }

    if (path && strncmp(path, "/dev/video", 10) == 0) {
        return create_virtual_cam(path, flags);
    }
    if (!real_open) {
        errno = ENOSYS;
        return -1;
    }
    return has_mode ? real_open(path, flags, mode) : real_open(path, flags);
}

int open64(const char *path, int flags, ...) {
    init_fops();
    mode_t mode = 0;
    int has_mode = needs_open_mode(flags);
    if (has_mode) {
        va_list args;
        va_start(args, flags);
        mode = va_arg(args, mode_t);
        va_end(args);
    }

    if (path && strncmp(path, "/dev/video", 10) == 0) {
        return create_virtual_cam(path, flags);
    }
    if (!real_open64) {
        errno = ENOSYS;
        return -1;
    }
    return has_mode ? real_open64(path, flags, mode) : real_open64(path, flags);
}

int openat(int dirfd, const char *path, int flags, ...) {
    init_fops();
    mode_t mode = 0;
    int has_mode = needs_open_mode(flags);
    if (has_mode) {
        va_list args;
        va_start(args, flags);
        mode = va_arg(args, mode_t);
        va_end(args);
    }

    if (path && strncmp(path, "/dev/video", 10) == 0) {
        return create_virtual_cam(path, flags);
    }
    if (!real_openat) {
        errno = ENOSYS;
        return -1;
    }
    return has_mode ? real_openat(dirfd, path, flags, mode) : real_openat(dirfd, path, flags);
}

int openat64(int dirfd, const char *path, int flags, ...) {
    init_fops();
    mode_t mode = 0;
    int has_mode = needs_open_mode(flags);
    if (has_mode) {
        va_list args;
        va_start(args, flags);
        mode = va_arg(args, mode_t);
        va_end(args);
    }

    if (path && strncmp(path, "/dev/video", 10) == 0) {
        return create_virtual_cam(path, flags);
    }
    if (!real_openat64) {
        errno = ENOSYS;
        return -1;
    }
    return has_mode ? real_openat64(dirfd, path, flags, mode) : real_openat64(dirfd, path, flags);
}

static void release_app_buffers(struct virtual_cam *cam) {
    void *abufs[MAX_APP_BUFS] = {0};
    size_t asize = 0;
    int acnt = 0;

    pthread_mutex_lock(&g_cams_lock);
    asize = cam->app_buf_size;
    acnt = cam->app_buf_count;
    cam->app_buf_count = 0;
    cam->app_buf_size = 0;
    cam->q_head = 0;
    cam->q_tail = 0;
    cam->q_count = 0;
    for (int i = 0; i < MAX_APP_BUFS; i++) {
        abufs[i] = cam->app_bufs[i];
        cam->app_bufs[i] = NULL;
        cam->buf_queued[i] = 0;
    }
    pthread_mutex_unlock(&g_cams_lock);

    for (int i = 0; i < acnt && i < MAX_APP_BUFS; i++) {
        if (abufs[i] && abufs[i] != MAP_FAILED && real_munmap)
            real_munmap(abufs[i], asize);
    }
}

int close(int fd) {
    init_fops();
    int slot = -1;
    int was_streaming = 0;
    int was_dummy = 0;
    char dev_path[64] = {0};
    char card_name[64] = {0};

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (cam) {
        slot = (int)(cam - g_cams);
        was_streaming = cam->is_streaming;
        was_dummy = cam->is_dummy;
        snprintf(dev_path, sizeof(dev_path), "%s", cam->path);
        snprintf(card_name, sizeof(card_name), "%s", cam->card_name);
        cam->is_streaming = 0;
        cam->is_active = 0;
    }
    pthread_mutex_unlock(&g_cams_lock);

    if (cam) {
        stop_dummy_thread(cam);
        teardown_real_stream(cam);
        release_app_buffers(cam);
        if (was_streaming)
            enqueue_state_report(slot, dev_path, card_name, was_dummy, 0);
    }
    return real_close ? real_close(fd) : -1;
}

void *mmap(void *addr, size_t length, int prot, int flags, int fd, off_t offset) {
    init_fops();
    void *app_ptr = MAP_FAILED;
    int matched = 0;

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (cam) {
        matched = 1;
        if (cam->app_buf_size > 0 && cam->app_buf_count > 0) {
            off_t index = offset / (off_t)cam->app_buf_size;
            if (index >= 0 && index < cam->app_buf_count && cam->app_bufs[index]) {
                app_ptr = cam->app_bufs[index];
            }
        }
    }
    pthread_mutex_unlock(&g_cams_lock);

    if (matched) {
        if (app_ptr == MAP_FAILED) errno = EINVAL;
        return app_ptr;
    }
    return real_mmap ? real_mmap(addr, length, prot, flags, fd, offset) : MAP_FAILED;
}

void *mmap64(void *addr, size_t length, int prot, int flags, int fd, off_t offset) {
    init_fops();
    void *app_ptr = MAP_FAILED;
    int matched = 0;

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (cam) {
        matched = 1;
        if (cam->app_buf_size > 0 && cam->app_buf_count > 0) {
            off_t index = offset / (off_t)cam->app_buf_size;
            if (index >= 0 && index < cam->app_buf_count && cam->app_bufs[index]) {
                app_ptr = cam->app_bufs[index];
            }
        }
    }
    pthread_mutex_unlock(&g_cams_lock);

    if (matched) {
        if (app_ptr == MAP_FAILED) errno = EINVAL;
        return app_ptr;
    }
    return real_mmap64 ? real_mmap64(addr, length, prot, flags, fd, offset) : MAP_FAILED;
}

int munmap(void *addr, size_t length) {
    init_fops();
    pthread_mutex_lock(&g_cams_lock);
    for (int i = 0; i < MAX_VIRT_CAMS; i++) {
        if (g_cams[i].is_active) {
            for (int b = 0; b < g_cams[i].app_buf_count; b++) {
                if (g_cams[i].app_bufs[b] == addr) {
                    pthread_mutex_unlock(&g_cams_lock);
                    return 0;
                }
            }
        }
    }
    pthread_mutex_unlock(&g_cams_lock);
    if (v4l2_munmap) return v4l2_munmap(addr, length);
    return real_munmap ? real_munmap(addr, length) : -1;
}

// Caller must hold g_cams_lock.
static void enqueue_app_buf_locked(struct virtual_cam *cam, int idx) {
    if (idx < 0 || idx >= cam->app_buf_count) return;
    if (cam->buf_queued[idx]) return;
    cam->buf_queued[idx] = 1;
    if (cam->q_count < MAX_APP_BUFS) {
        cam->q_ring[cam->q_tail] = idx;
        cam->q_tail = (cam->q_tail + 1) % MAX_APP_BUFS;
        cam->q_count++;
    }
}

// Caller must hold g_cams_lock.
static int dequeue_app_buf_locked(struct virtual_cam *cam) {
    if (cam->q_count > 0) {
        int idx = cam->q_ring[cam->q_head];
        cam->q_head = (cam->q_head + 1) % MAX_APP_BUFS;
        cam->q_count--;
        cam->buf_queued[idx] = 0;
        return idx;
    }
    for (int i = 0; i < cam->app_buf_count; i++) {
        if (cam->buf_queued[i]) {
            cam->buf_queued[i] = 0;
            return i;
        }
    }
    return -1;
}

#define MIN_APP_BUF_SIZE (1920 * 1080 * 2)

static int ensure_app_buffers_allocated(int fd, int req_count) {
    struct v4l2_format saved_fmt;

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (!cam) {
        pthread_mutex_unlock(&g_cams_lock);
        errno = EBADF;
        return -1;
    }
    if (cam->app_buf_count > 0) {
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    saved_fmt = cam->fmt;
    pthread_mutex_unlock(&g_cams_lock);

    if (req_count < 2) req_count = 4;
    if (req_count > MAX_APP_BUFS) req_count = MAX_APP_BUFS;

    size_t max_len = calc_fmt_sizeimage(&saved_fmt);
    if (max_len < MIN_APP_BUF_SIZE) max_len = MIN_APP_BUF_SIZE;
    size_t abuf_size = align_page_size(max_len);

    void *abufs[MAX_APP_BUFS] = {0};
    for (int i = 0; i < req_count; i++) {
        void *p = real_mmap
            ? real_mmap(NULL, abuf_size, PROT_READ | PROT_WRITE, MAP_SHARED | MAP_ANONYMOUS, -1, 0)
            : MAP_FAILED;
        if (p == MAP_FAILED) {
            for (int j = 0; j < i; j++) {
                if (abufs[j] && real_munmap) real_munmap(abufs[j], abuf_size);
            }
            errno = ENOMEM;
            return -1;
        }
        fill_black_frame(p, abuf_size, &saved_fmt);
        abufs[i] = p;
    }

    pthread_mutex_lock(&g_cams_lock);
    cam = find_cam_locked(fd);
    if (!cam) {
        pthread_mutex_unlock(&g_cams_lock);
        for (int i = 0; i < req_count; i++) {
            if (abufs[i] && real_munmap) real_munmap(abufs[i], abuf_size);
        }
        errno = EBADF;
        return -1;
    }
    if (cam->app_buf_count > 0) {
        pthread_mutex_unlock(&g_cams_lock);
        for (int i = 0; i < req_count; i++) {
            if (abufs[i] && real_munmap) real_munmap(abufs[i], abuf_size);
        }
        return 0;
    }

    cam->app_buf_size = abuf_size;
    cam->app_buf_count = req_count;
    cam->q_head = 0;
    cam->q_tail = 0;
    cam->q_count = 0;
    for (int i = 0; i < req_count; i++) {
        cam->app_bufs[i] = abufs[i];
        cam->buf_queued[i] = 0;
    }
    pthread_mutex_unlock(&g_cams_lock);
    return 0;
}

static int handle_dqbuf(int fd, struct v4l2_buffer *b) {
    for (;;) {
        pthread_mutex_lock(&g_cams_lock);
        struct virtual_cam *cam = find_cam_locked(fd);
        if (!cam) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EBADF;
            return -1;
        }
        if (cam->switching) {
            int nonblock = (cam->open_flags & O_NONBLOCK) != 0;
            int app_fd = cam->app_fd;
            pthread_mutex_unlock(&g_cams_lock);
            if (nonblock) {
                errno = EAGAIN;
                return -1;
            }
            struct pollfd pfd = { .fd = app_fd, .events = POLLIN, .revents = 0 };
            if (poll(&pfd, 1, -1) < 0 && errno != EINTR)
                return -1;
            continue;
        }

        if (cam->is_dummy) {
            uint64_t val = 0;
            if (read(cam->app_fd, &val, sizeof(val)) < 0 && errno == EAGAIN) {
                if (cam->open_flags & O_NONBLOCK) {
                    pthread_mutex_unlock(&g_cams_lock);
                    errno = EAGAIN;
                    return -1;
                }
                int app_fd = cam->app_fd;
                pthread_mutex_unlock(&g_cams_lock);
                struct pollfd pfd = { .fd = app_fd, .events = POLLIN, .revents = 0 };
                if (poll(&pfd, 1, -1) < 0 && errno != EINTR)
                    return -1;
                continue;
            }

            int idx = dequeue_app_buf_locked(cam);
            if (idx < 0) idx = 0;
            uint32_t bytesused = fill_black_frame(
                cam->app_bufs[idx], cam->app_buf_size, &cam->fmt);

            b->index = (uint32_t)idx;
            b->type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
            b->memory = V4L2_MEMORY_MMAP;
            b->m.offset = (uint32_t)idx * (uint32_t)cam->app_buf_size;
            b->length = (uint32_t)cam->app_buf_size;
            b->bytesused = bytesused;
            b->flags = V4L2_BUF_FLAG_DONE | V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC;
            b->sequence = cam->sequence++;
            gettimeofday(&b->timestamp, NULL);
            pthread_mutex_unlock(&g_cams_lock);
            return 0;
        }

        int rfd = cam->real_fd;
        int nonblock = (cam->open_flags & O_NONBLOCK) != 0;
        int app_fd = cam->app_fd;
        if (rfd < 0) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EAGAIN;
            return -1;
        }
        pthread_mutex_unlock(&g_cams_lock);

        struct v4l2_buffer rb;
        memset(&rb, 0, sizeof(rb));
        rb.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        rb.memory = V4L2_MEMORY_MMAP;

        int ret = v4l2_ioctl ? v4l2_ioctl(rfd, VIDIOC_DQBUF, &rb)
                             : real_ioctl(rfd, VIDIOC_DQBUF, &rb);
        if (ret < 0) {
            int saved_err = errno;
            pthread_mutex_lock(&g_cams_lock);
            cam = find_cam_locked(fd);
            int mode_changed = (cam && (cam->switching || cam->is_dummy || cam->real_fd != rfd));
            pthread_mutex_unlock(&g_cams_lock);
            if (mode_changed)
                continue;

            if (saved_err == EAGAIN && !nonblock) {
                uint64_t stale = 0;
                if (read(app_fd, &stale, sizeof(stale)) > 0) {
                    ret = v4l2_ioctl ? v4l2_ioctl(rfd, VIDIOC_DQBUF, &rb)
                                     : real_ioctl(rfd, VIDIOC_DQBUF, &rb);
                    if (ret >= 0)
                        goto dqbuf_ok;
                    saved_err = errno;
                    pthread_mutex_lock(&g_cams_lock);
                    cam = find_cam_locked(fd);
                    mode_changed = (cam && (cam->switching || cam->is_dummy || cam->real_fd != rfd));
                    pthread_mutex_unlock(&g_cams_lock);
                    if (mode_changed)
                        continue;
                    if (saved_err != EAGAIN) {
                        errno = saved_err;
                        return -1;
                    }
                }
                struct pollfd pfd = { .fd = app_fd, .events = POLLIN, .revents = 0 };
                if (poll(&pfd, 1, -1) < 0 && errno != EINTR)
                    return -1;
                continue;
            }
            errno = saved_err;
            return -1;
        }

    dqbuf_ok:;

        uint64_t drain = 0;
        if (read(app_fd, &drain, sizeof(drain)) < 0) {}

        pthread_mutex_lock(&g_cams_lock);
        cam = find_cam_locked(fd);
        if (!cam || cam->real_fd != rfd || !cam->is_active) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EAGAIN;
            return -1;
        }

        int app_idx = dequeue_app_buf_locked(cam);
        if (app_idx < 0) app_idx = 0;

        size_t copy_len = rb.bytesused;
        if ((int)rb.index < cam->real_buf_count && cam->real_bufs[rb.index] && cam->app_bufs[app_idx]) {
            if (copy_len > cam->real_buf_lens[rb.index])
                copy_len = cam->real_buf_lens[rb.index];
            if (copy_len > cam->app_buf_size)
                copy_len = cam->app_buf_size;
            memcpy(cam->app_bufs[app_idx], cam->real_bufs[rb.index], copy_len);
        } else {
            copy_len = 0;
        }

        b->index = (uint32_t)app_idx;
        b->type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        b->memory = V4L2_MEMORY_MMAP;
        b->m.offset = (uint32_t)app_idx * (uint32_t)cam->app_buf_size;
        b->length = (uint32_t)cam->app_buf_size;
        b->bytesused = (uint32_t)copy_len;
        b->flags = (rb.flags & ~V4L2_BUF_FLAG_QUEUED) | V4L2_BUF_FLAG_DONE;
        b->sequence = cam->sequence++;
        b->timestamp = rb.timestamp;
        pthread_mutex_unlock(&g_cams_lock);

        struct v4l2_buffer requeue_b;
        memset(&requeue_b, 0, sizeof(requeue_b));
        requeue_b.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        requeue_b.memory = V4L2_MEMORY_MMAP;
        requeue_b.index = rb.index;
        if (v4l2_ioctl) v4l2_ioctl(rfd, VIDIOC_QBUF, &requeue_b);
        else real_ioctl(rfd, VIDIOC_QBUF, &requeue_b);

        return 0;
    }
}

int ioctl(int fd, unsigned long request, ...) {
    init_fops();
    va_list args;
    va_start(args, request);
    void *arg = va_arg(args, void *);
    va_end(args);

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (!cam) {
        pthread_mutex_unlock(&g_cams_lock);
        return real_ioctl ? real_ioctl(fd, request, arg) : -1;
    }
    int slot = (int)(cam - g_cams);
    int rfd = cam->real_fd;

    switch (request & 0xffffffff) {
    case VIDIOC_QUERYCAP: {
        struct v4l2_capability *cap = (struct v4l2_capability *)arg;
        memset(cap, 0, sizeof(*cap));
        strncpy((char *)cap->driver, "PipeWire", sizeof(cap->driver) - 1);
        strncpy((char *)cap->card, cam->card_name, sizeof(cap->card) - 1);
        strncpy((char *)cap->bus_info, "platform:pipewire", sizeof(cap->bus_info) - 1);
        cap->capabilities = V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING | V4L2_CAP_DEVICE_CAPS;
        cap->device_caps = V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING;
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_ENUM_FMT: {
        if (rfd >= 0) {
            pthread_mutex_unlock(&g_cams_lock);
            return v4l2_ioctl ? v4l2_ioctl(rfd, request, arg) : real_ioctl(rfd, request, arg);
        }
        struct v4l2_fmtdesc *fmt = (struct v4l2_fmtdesc *)arg;
        int ret = -1;
        if (fmt->type != V4L2_BUF_TYPE_VIDEO_CAPTURE) {
            errno = EINVAL;
        } else if (fmt->index == 0) {
            fmt->pixelformat = V4L2_PIX_FMT_YUYV;
            strncpy((char *)fmt->description, "YUYV 4:2:2", sizeof(fmt->description) - 1);
            ret = 0;
        } else if (fmt->index == 1) {
            fmt->pixelformat = V4L2_PIX_FMT_MJPEG;
            strncpy((char *)fmt->description, "Motion-JPEG", sizeof(fmt->description) - 1);
            ret = 0;
        } else {
            errno = EINVAL;
        }
        pthread_mutex_unlock(&g_cams_lock);
        return ret;
    }
    case VIDIOC_ENUM_FRAMESIZES: {
        if (rfd >= 0) {
            pthread_mutex_unlock(&g_cams_lock);
            return v4l2_ioctl ? v4l2_ioctl(rfd, request, arg) : real_ioctl(rfd, request, arg);
        }
        struct v4l2_frmsizeenum *fsize = (struct v4l2_frmsizeenum *)arg;
        int ret = 0;
        if (fsize->index == 0) {
            fsize->type = V4L2_FRMSIZE_TYPE_DISCRETE;
            fsize->discrete.width = 1920; fsize->discrete.height = 1080;
        } else if (fsize->index == 1) {
            fsize->type = V4L2_FRMSIZE_TYPE_DISCRETE;
            fsize->discrete.width = 1280; fsize->discrete.height = 720;
        } else if (fsize->index == 2) {
            fsize->type = V4L2_FRMSIZE_TYPE_DISCRETE;
            fsize->discrete.width = 640; fsize->discrete.height = 480;
        } else {
            errno = EINVAL;
            ret = -1;
        }
        pthread_mutex_unlock(&g_cams_lock);
        return ret;
    }
    case VIDIOC_ENUMINPUT: {
        struct v4l2_input *inp = (struct v4l2_input *)arg;
        if (inp->index > 0) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EINVAL;
            return -1;
        }
        memset(inp, 0, sizeof(*inp));
        strncpy((char *)inp->name, "Camera", sizeof(inp->name) - 1);
        inp->type = V4L2_INPUT_TYPE_CAMERA;
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_G_INPUT: {
        int *inp = (int *)arg;
        *inp = 0;
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_S_INPUT: {
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_G_PARM:
    case VIDIOC_S_PARM: {
        struct v4l2_streamparm *p = (struct v4l2_streamparm *)arg;
        if (p->type == V4L2_BUF_TYPE_VIDEO_CAPTURE) {
            p->parm.capture.capability = V4L2_CAP_TIMEPERFRAME;
            p->parm.capture.timeperframe.numerator = 1;
            p->parm.capture.timeperframe.denominator = 30;
        }
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_G_FMT: {
        struct v4l2_format *f = (struct v4l2_format *)arg;
        *f = cam->fmt;
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_S_FMT:
    case VIDIOC_TRY_FMT: {
        struct v4l2_format *f = (struct v4l2_format *)arg;
        if (f->type == V4L2_BUF_TYPE_VIDEO_CAPTURE) {
            if (f->fmt.pix.width == 0) f->fmt.pix.width = DUMMY_WIDTH;
            if (f->fmt.pix.height == 0) f->fmt.pix.height = DUMMY_HEIGHT;
            if (f->fmt.pix.pixelformat == 0) f->fmt.pix.pixelformat = V4L2_PIX_FMT_YUYV;
            f->fmt.pix.field = V4L2_FIELD_NONE;
            if (f->fmt.pix.bytesperline == 0) {
                uint32_t bpp = (f->fmt.pix.pixelformat == V4L2_PIX_FMT_RGB24 ||
                                f->fmt.pix.pixelformat == V4L2_PIX_FMT_BGR24) ? 3 :
                               (f->fmt.pix.pixelformat == V4L2_PIX_FMT_RGB32 ||
                                f->fmt.pix.pixelformat == V4L2_PIX_FMT_BGR32 ||
                                f->fmt.pix.pixelformat == V4L2_PIX_FMT_XRGB32 ||
                                f->fmt.pix.pixelformat == V4L2_PIX_FMT_ABGR32) ? 4 : 2;
                f->fmt.pix.bytesperline = f->fmt.pix.width * bpp;
            }
            f->fmt.pix.sizeimage = calc_fmt_sizeimage(f);
            if ((request & 0xffffffff) == VIDIOC_S_FMT && cam->app_buf_count == 0)
                cam->fmt = *f;
        }
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_REQBUFS: {
        struct v4l2_requestbuffers *rb = (struct v4l2_requestbuffers *)arg;
        if (rb->type != V4L2_BUF_TYPE_VIDEO_CAPTURE || rb->memory != V4L2_MEMORY_MMAP) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EINVAL;
            return -1;
        }
        if (rb->count == 0) {
            int was_stream = cam->is_streaming;
            int was_dummy = cam->is_dummy;
            char dpath[64], cname[64];
            snprintf(dpath, sizeof(dpath), "%s", cam->path);
            snprintf(cname, sizeof(cname), "%s", cam->card_name);
            cam->is_streaming = 0;
            cam->authorized = 0;
            pthread_mutex_unlock(&g_cams_lock);

            stop_dummy_thread(cam);
            teardown_real_stream(cam);
            release_app_buffers(cam);
            if (was_stream)
                enqueue_state_report(slot, dpath, cname, was_dummy, 0);
            return 0;
        }

        int req_count = (int)rb->count;
        pthread_mutex_unlock(&g_cams_lock);
        if (ensure_app_buffers_allocated(fd, req_count) < 0)
            return -1;

        pthread_mutex_lock(&g_cams_lock);
        cam = find_cam_locked(fd);
        if (!cam) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EBADF;
            return -1;
        }
        rb->count = (uint32_t)cam->app_buf_count;
#ifdef V4L2_BUF_CAP_SUPPORTS_MMAP
        rb->capabilities = V4L2_BUF_CAP_SUPPORTS_MMAP;
#endif
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_QUERYBUF: {
        struct v4l2_buffer *b = (struct v4l2_buffer *)arg;
        if ((int)b->index >= cam->app_buf_count || cam->app_buf_count == 0) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EINVAL;
            return -1;
        }
        b->type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        b->memory = V4L2_MEMORY_MMAP;
        b->m.offset = b->index * (uint32_t)cam->app_buf_size;
        b->length = (uint32_t)cam->app_buf_size;
        b->flags = V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC;
        if (cam->buf_queued[b->index]) b->flags |= V4L2_BUF_FLAG_QUEUED;
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_QBUF: {
        struct v4l2_buffer *b = (struct v4l2_buffer *)arg;
        if ((int)b->index >= cam->app_buf_count || cam->app_buf_count == 0) {
            pthread_mutex_unlock(&g_cams_lock);
            errno = EINVAL;
            return -1;
        }
        enqueue_app_buf_locked(cam, (int)b->index);
        b->flags |= V4L2_BUF_FLAG_QUEUED;
        b->flags &= ~V4L2_BUF_FLAG_DONE;
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_DQBUF: {
        struct v4l2_buffer *b = (struct v4l2_buffer *)arg;
        pthread_mutex_unlock(&g_cams_lock);
        return handle_dqbuf(fd, b);
    }
    case VIDIOC_STREAMON: {
        if (cam->is_streaming) {
            pthread_mutex_unlock(&g_cams_lock);
            return 0;
        }
        if (cam->app_buf_count == 0) {
            pthread_mutex_unlock(&g_cams_lock);
            if (ensure_app_buffers_allocated(fd, 4) < 0)
                return -1;
            pthread_mutex_lock(&g_cams_lock);
            cam = find_cam_locked(fd);
            if (!cam) {
                pthread_mutex_unlock(&g_cams_lock);
                errno = EBADF;
                return -1;
            }
        }

        char dpath[64], cname[64];
        struct v4l2_format saved_fmt = cam->fmt;
        int desired_count = cam->app_buf_count > 0 ? cam->app_buf_count : 4;
        snprintf(dpath, sizeof(dpath), "%s", cam->path);
        snprintf(cname, sizeof(cname), "%s", cam->card_name);
        pthread_mutex_unlock(&g_cams_lock);

        int portal_fd = request_camera_remote_from_portal();
        int new_rfd = -1;
        void *new_rbufs[MAX_APP_BUFS] = {0};
        size_t new_rlens[MAX_APP_BUFS] = {0};
        int new_rcnt = 0;
        int dummy_mode = 1;

        if (portal_fd >= 0) {
            if (setup_real_stream_with_portal_fd(dpath, &saved_fmt, desired_count, portal_fd,
                                                 &new_rfd, new_rbufs, new_rlens, &new_rcnt) == 0) {
                if (start_real_stream_capture(new_rfd, new_rcnt) == 0) {
                    dummy_mode = 0;
                } else {
                    for (int i = 0; i < new_rcnt; i++) {
                        if (new_rbufs[i] && new_rbufs[i] != MAP_FAILED) {
                            if (v4l2_munmap) v4l2_munmap(new_rbufs[i], new_rlens[i]);
                            else if (real_munmap) real_munmap(new_rbufs[i], new_rlens[i]);
                        }
                    }
                    if (v4l2_close) v4l2_close(new_rfd);
                    else if (real_close) real_close(new_rfd);
                    new_rfd = -1;
                    new_rcnt = 0;
                }
            } else {
                fprintf(stderr, "[pw-portal-shim] Failed to open libpw-v4l2 stream - using dummy camera\n");
            }
        }

        pthread_mutex_lock(&g_cams_lock);
        cam = find_cam_locked(fd);
        if (!cam) {
            pthread_mutex_unlock(&g_cams_lock);
            if (new_rfd >= 0) {
                enum v4l2_buf_type type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
                if (v4l2_ioctl) v4l2_ioctl(new_rfd, VIDIOC_STREAMOFF, &type);
                else if (real_ioctl) real_ioctl(new_rfd, VIDIOC_STREAMOFF, &type);
                for (int i = 0; i < new_rcnt; i++) {
                    if (new_rbufs[i] && new_rbufs[i] != MAP_FAILED) {
                        if (v4l2_munmap) v4l2_munmap(new_rbufs[i], new_rlens[i]);
                        else if (real_munmap) real_munmap(new_rbufs[i], new_rlens[i]);
                    }
                }
                if (v4l2_close) v4l2_close(new_rfd);
                else if (real_close) real_close(new_rfd);
            }
            errno = EBADF;
            return -1;
        }

        cam->authorized = 1;
        cam->is_streaming = 1;
        cam->is_dummy = dummy_mode;
        if (!dummy_mode) {
            cam->real_fd = new_rfd;
            cam->real_buf_count = new_rcnt;
            for (int i = 0; i < new_rcnt; i++) {
                cam->real_bufs[i] = new_rbufs[i];
                cam->real_buf_lens[i] = new_rlens[i];
            }
            start_relay_thread_locked(cam);
        } else {
            for (int i = 0; i < cam->app_buf_count; i++) {
                if (cam->app_bufs[i])
                    fill_black_frame(cam->app_bufs[i], cam->app_buf_size, &cam->fmt);
            }
            start_dummy_thread_locked(cam);
        }
        pthread_mutex_unlock(&g_cams_lock);
        enqueue_state_report(slot, dpath, cname, dummy_mode, 1);
        return 0;
    }
    case VIDIOC_STREAMOFF: {
        int was_stream = cam->is_streaming;
        int was_dummy = cam->is_dummy;
        char dpath[64], cname[64];
        snprintf(dpath, sizeof(dpath), "%s", cam->path);
        snprintf(cname, sizeof(cname), "%s", cam->card_name);
        cam->is_streaming = 0;
        cam->authorized = 0;
        pthread_mutex_unlock(&g_cams_lock);

        stop_dummy_thread(cam);
        teardown_real_stream(cam);
        if (was_stream)
            enqueue_state_report(slot, dpath, cname, was_dummy, 0);
        return 0;
    }
    default:
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
}
