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
static pthread_mutex_t g_cams_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t g_v4l2_lock = PTHREAD_MUTEX_INITIALIZER;
static pthread_mutex_t g_portal_open_lock = PTHREAD_MUTEX_INITIALIZER;
static atomic_int g_current_portal_fd = -1;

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

#define DUMMY_WIDTH 1280
#define DUMMY_HEIGHT 720
#define DUMMY_BUF_SIZE (DUMMY_WIDTH * DUMMY_HEIGHT * 2)
#define NUM_DUMMY_BUFS 4

struct virtual_cam {
    int app_fd;
    int is_active;
    int real_fd;
    int is_dummy;
    char path[64];
    char card_name[64];
    struct v4l2_format fmt;

    // Dummy mode state
    uint32_t sequence;
    void *dummy_bufs[NUM_DUMMY_BUFS];
    int buf_queued[NUM_DUMMY_BUFS];
    pthread_t dummy_thread;
    int dummy_stop_efd;
    atomic_int dummy_running;
};

#define MAX_VIRT_CAMS 16
static struct virtual_cam g_cams[MAX_VIRT_CAMS];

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
    strncpy(out_name, "GIGABYTE FHD CAMERA", max_len - 1);
    out_name[max_len - 1] = '\0';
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
                // Buffer full or closed
            }
        }
    }
    if (real_close) real_close(tfd);
    else close(tfd);
    return NULL;
}

static int request_camera_remote_from_portal(void) {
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

    msg = dbus_message_new_method_call(
        "org.freedesktop.portal.Desktop",
        "/org/freedesktop/portal/desktop",
        "org.freedesktop.portal.Camera",
        "OpenPipeWireRemote"
    );
    if (!msg) goto out;
    dbus_message_iter_init_append(msg, &iter);
    dbus_message_iter_open_container(&iter, DBUS_TYPE_ARRAY, "{sv}", &dict);
    dbus_message_iter_close_container(&iter, &dict);

    reply = dbus_connection_send_with_reply_and_block(conn, msg, DBUS_TIMEOUT_USE_DEFAULT, &err);
    dbus_message_unref(msg);
    if (!reply) {
        fprintf(stderr, "[pw-portal-shim] OpenPipeWireRemote failed: %s\n", err.message);
        dbus_error_free(&err);
        goto out;
    }

    if (!dbus_message_get_args(reply, &err, DBUS_TYPE_UNIX_FD, &pw_fd, DBUS_TYPE_INVALID)) {
        if (dbus_error_is_set(&err)) {
            fprintf(stderr, "[pw-portal-shim] OpenPipeWireRemote parse failed: %s\n", err.message);
            dbus_error_free(&err);
        }
        pw_fd = -1;
    }
    dbus_message_unref(reply);

out:
    free(path_copy);
    dbus_connection_close(conn);
    dbus_connection_unref(conn);
    return pw_fd;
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

static int create_virtual_cam(const char *path) {
    init_fops();
    // Create an eventfd for poll/select/epoll support
    int fd = eventfd(0, EFD_CLOEXEC | EFD_NONBLOCK);
    if (fd < 0) return -1;

    char card_name[64];
    read_hardware_camera_name(path, card_name, sizeof(card_name));

    pthread_mutex_lock(&g_cams_lock);
    for (int i = 0; i < MAX_VIRT_CAMS; i++) {
        if (!g_cams[i].is_active) {
            struct virtual_cam *cam = &g_cams[i];
            cam->app_fd = fd;
            cam->is_active = 1;
            cam->real_fd = -1;
            cam->is_dummy = 0;
            cam->sequence = 0;
            cam->dummy_stop_efd = -1;
            atomic_store(&cam->dummy_running, 0);
            strncpy(cam->path, path, sizeof(cam->path) - 1);
            cam->path[sizeof(cam->path) - 1] = '\0';
            strncpy(cam->card_name, card_name, sizeof(cam->card_name) - 1);
            cam->card_name[sizeof(cam->card_name) - 1] = '\0';

            memset(&cam->fmt, 0, sizeof(cam->fmt));
            cam->fmt.type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
            cam->fmt.fmt.pix.width = DUMMY_WIDTH;
            cam->fmt.fmt.pix.height = DUMMY_HEIGHT;
            cam->fmt.fmt.pix.pixelformat = V4L2_PIX_FMT_YUYV;
            cam->fmt.fmt.pix.field = V4L2_FIELD_NONE;
            cam->fmt.fmt.pix.bytesperline = DUMMY_WIDTH * 2;
            cam->fmt.fmt.pix.sizeimage = DUMMY_BUF_SIZE;
            cam->fmt.fmt.pix.colorspace = V4L2_COLORSPACE_SRGB;

            for (int b = 0; b < NUM_DUMMY_BUFS; b++) {
                cam->dummy_bufs[b] = NULL;
                cam->buf_queued[b] = 0;
            }
            pthread_mutex_unlock(&g_cams_lock);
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
        // Return a virtual camera immediately: ZERO prompts during device probing!
        return create_virtual_cam(path);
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
        return create_virtual_cam(path);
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
        return create_virtual_cam(path);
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
        return create_virtual_cam(path);
    }
    if (!real_openat64) {
        errno = ENOSYS;
        return -1;
    }
    return has_mode ? real_openat64(dirfd, path, flags, mode) : real_openat64(dirfd, path, flags);
}

int close(int fd) {
    init_fops();
    int had_dummy = 0;
    pthread_t dummy_thread = 0;
    int stop_efd = -1;
    void *dummy_bufs[NUM_DUMMY_BUFS] = {0};
    int real_fd = -1;

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (cam) {
        cam->is_active = 0;
        if (atomic_exchange(&cam->dummy_running, 0)) {
            had_dummy = 1;
            dummy_thread = cam->dummy_thread;
        }
        stop_efd = cam->dummy_stop_efd;
        cam->dummy_stop_efd = -1;
        for (int b = 0; b < NUM_DUMMY_BUFS; b++) {
            dummy_bufs[b] = cam->dummy_bufs[b];
            cam->dummy_bufs[b] = NULL;
        }
        real_fd = cam->real_fd;
        cam->real_fd = -1;
    }
    pthread_mutex_unlock(&g_cams_lock);

    if (had_dummy) {
        if (stop_efd >= 0) {
            uint64_t one = 1;
            if (write(stop_efd, &one, sizeof(one)) < 0) {
                // Best-effort wakeup
            }
        }
        pthread_join(dummy_thread, NULL);
    }
    if (stop_efd >= 0) {
        if (real_close) real_close(stop_efd);
        else close(stop_efd);
    }
    for (int b = 0; b < NUM_DUMMY_BUFS; b++) {
        if (dummy_bufs[b]) {
            free(dummy_bufs[b]);
        }
    }
    if (real_fd >= 0) {
        if (v4l2_close) v4l2_close(real_fd);
        else if (real_close) real_close(real_fd);
    }
    return real_close ? real_close(fd) : -1;
}

void *mmap(void *addr, size_t length, int prot, int flags, int fd, off_t offset) {
    init_fops();
    int is_dummy = 0;
    void *dummy_ptr = MAP_FAILED;
    int real_fd = -1;

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (cam) {
        if (cam->is_dummy) {
            is_dummy = 1;
            off_t index = offset / DUMMY_BUF_SIZE;
            if (index >= 0 && index < NUM_DUMMY_BUFS && cam->dummy_bufs[index]) {
                dummy_ptr = cam->dummy_bufs[index];
            }
        } else if (cam->real_fd >= 0) {
            real_fd = cam->real_fd;
        }
    }
    pthread_mutex_unlock(&g_cams_lock);

    if (is_dummy) {
        if (dummy_ptr == MAP_FAILED) errno = EINVAL;
        return dummy_ptr;
    }
    if (real_fd >= 0) {
        if (v4l2_mmap) return v4l2_mmap(addr, length, prot, flags, real_fd, offset);
        return real_mmap ? real_mmap(addr, length, prot, flags, real_fd, offset) : MAP_FAILED;
    }
    return real_mmap ? real_mmap(addr, length, prot, flags, fd, offset) : MAP_FAILED;
}

void *mmap64(void *addr, size_t length, int prot, int flags, int fd, off_t offset) {
    init_fops();
    int is_dummy = 0;
    void *dummy_ptr = MAP_FAILED;
    int real_fd = -1;

    pthread_mutex_lock(&g_cams_lock);
    struct virtual_cam *cam = find_cam_locked(fd);
    if (cam) {
        if (cam->is_dummy) {
            is_dummy = 1;
            off_t index = offset / DUMMY_BUF_SIZE;
            if (index >= 0 && index < NUM_DUMMY_BUFS && cam->dummy_bufs[index]) {
                dummy_ptr = cam->dummy_bufs[index];
            }
        } else if (cam->real_fd >= 0) {
            real_fd = cam->real_fd;
        }
    }
    pthread_mutex_unlock(&g_cams_lock);

    if (is_dummy) {
        if (dummy_ptr == MAP_FAILED) errno = EINVAL;
        return dummy_ptr;
    }
    if (real_fd >= 0) {
        if (v4l2_mmap64) return v4l2_mmap64(addr, length, prot, flags, real_fd, offset);
        if (v4l2_mmap) return v4l2_mmap(addr, length, prot, flags, real_fd, offset);
        return real_mmap64 ? real_mmap64(addr, length, prot, flags, real_fd, offset) : MAP_FAILED;
    }
    return real_mmap64 ? real_mmap64(addr, length, prot, flags, fd, offset) : MAP_FAILED;
}

int munmap(void *addr, size_t length) {
    init_fops();
    pthread_mutex_lock(&g_cams_lock);
    for (int i = 0; i < MAX_VIRT_CAMS; i++) {
        if (g_cams[i].is_active && g_cams[i].is_dummy) {
            for (int b = 0; b < NUM_DUMMY_BUFS; b++) {
                if (g_cams[i].dummy_bufs[b] == addr) {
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
static void activate_dummy_mode_locked(struct virtual_cam *cam) {
    cam->is_dummy = 1;
    for (int b = 0; b < NUM_DUMMY_BUFS; b++) {
        if (!cam->dummy_bufs[b]) {
            cam->dummy_bufs[b] = malloc(DUMMY_BUF_SIZE);
            if (!cam->dummy_bufs[b]) continue;
            uint8_t *p = (uint8_t *)cam->dummy_bufs[b];
            for (size_t j = 0; j < DUMMY_BUF_SIZE; j += 4) {
                p[j] = 0;     // Y0 (black)
                p[j+1] = 128; // U
                p[j+2] = 0;   // Y1 (black)
                p[j+3] = 128; // V
            }
        }
        cam->buf_queued[b] = 0;
    }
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
static int handle_dummy_ioctl_locked(struct virtual_cam *cam, unsigned long request, void *arg) {
    switch (request & 0xffffffff) {
    case VIDIOC_QUERYCAP: {
        struct v4l2_capability *cap = (struct v4l2_capability *)arg;
        memset(cap, 0, sizeof(*cap));
        strncpy((char *)cap->driver, "PipeWire", sizeof(cap->driver) - 1);
        strncpy((char *)cap->card, cam->card_name, sizeof(cap->card) - 1);
        strncpy((char *)cap->bus_info, "platform:pipewire", sizeof(cap->bus_info) - 1);
        cap->capabilities = V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING | V4L2_CAP_DEVICE_CAPS;
        cap->device_caps = V4L2_CAP_VIDEO_CAPTURE | V4L2_CAP_STREAMING;
        return 0;
    }
    case VIDIOC_G_FMT:
    case VIDIOC_S_FMT:
    case VIDIOC_TRY_FMT: {
        struct v4l2_format *f = (struct v4l2_format *)arg;
        *f = cam->fmt;
        return 0;
    }
    case VIDIOC_REQBUFS: {
        struct v4l2_requestbuffers *rb = (struct v4l2_requestbuffers *)arg;
        rb->count = NUM_DUMMY_BUFS;
        rb->type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        rb->memory = V4L2_MEMORY_MMAP;
        return 0;
    }
    case VIDIOC_QUERYBUF: {
        struct v4l2_buffer *b = (struct v4l2_buffer *)arg;
        if (b->index >= NUM_DUMMY_BUFS) {
            errno = EINVAL;
            return -1;
        }
        b->type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        b->memory = V4L2_MEMORY_MMAP;
        b->m.offset = b->index * DUMMY_BUF_SIZE;
        b->length = DUMMY_BUF_SIZE;
        b->flags = V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC;
        if (cam->buf_queued[b->index]) b->flags |= V4L2_BUF_FLAG_QUEUED;
        return 0;
    }
    case VIDIOC_QBUF: {
        struct v4l2_buffer *b = (struct v4l2_buffer *)arg;
        if (b->index >= NUM_DUMMY_BUFS) {
            errno = EINVAL;
            return -1;
        }
        cam->buf_queued[b->index] = 1;
        b->flags |= V4L2_BUF_FLAG_QUEUED;
        b->flags &= ~V4L2_BUF_FLAG_DONE;
        return 0;
    }
    case VIDIOC_DQBUF: {
        struct v4l2_buffer *b = (struct v4l2_buffer *)arg;
        // Drain eventfd token
        uint64_t val;
        if (read(cam->app_fd, &val, sizeof(val)) < 0) {
            // Non-blocking drain
        }

        int found = -1;
        for (int i = 0; i < NUM_DUMMY_BUFS; i++) {
            if (cam->buf_queued[i]) {
                found = i;
                break;
            }
        }
        if (found < 0) found = 0;
        cam->buf_queued[found] = 0;

        b->index = found;
        b->type = V4L2_BUF_TYPE_VIDEO_CAPTURE;
        b->memory = V4L2_MEMORY_MMAP;
        b->m.offset = found * DUMMY_BUF_SIZE;
        b->length = DUMMY_BUF_SIZE;
        b->bytesused = DUMMY_BUF_SIZE;
        b->flags = V4L2_BUF_FLAG_DONE | V4L2_BUF_FLAG_TIMESTAMP_MONOTONIC;
        b->sequence = cam->sequence++;
        gettimeofday(&b->timestamp, NULL);
        return 0;
    }
    case VIDIOC_STREAMON:
    case VIDIOC_STREAMOFF:
        return 0;
    default:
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

    // If live PipeWire stream is active, delegate directly to real fd!
    if (cam->real_fd >= 0) {
        int rfd = cam->real_fd;
        pthread_mutex_unlock(&g_cams_lock);
        return v4l2_ioctl ? v4l2_ioctl(rfd, request, arg) : real_ioctl(rfd, request, arg);
    }

    // If dummy stream is active:
    if (cam->is_dummy) {
        int ret = handle_dummy_ioctl_locked(cam, request, arg);
        pthread_mutex_unlock(&g_cams_lock);
        return ret;
    }

    // In probing state:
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
        cam->fmt = *f;
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
    case VIDIOC_REQBUFS:
    case VIDIOC_STREAMON: {
        char cam_path[64];
        struct v4l2_format saved_fmt = cam->fmt;
        strncpy(cam_path, cam->path, sizeof(cam_path) - 1);
        cam_path[sizeof(cam_path) - 1] = '\0';
        pthread_mutex_unlock(&g_cams_lock);

        // ACTUAL STREAM DATA FLOW INITIATED!
        // This is the trigger: prompt the user now!
        int portal_fd = request_camera_remote_from_portal();
        if (portal_fd < 0) {
            // User denied camera access: activate graceful dummy camera!
            pthread_mutex_lock(&g_cams_lock);
            cam = find_cam_locked(fd);
            if (!cam) {
                pthread_mutex_unlock(&g_cams_lock);
                errno = EBADF;
                return -1;
            }
            activate_dummy_mode_locked(cam);
            int ret = handle_dummy_ioctl_locked(cam, request, arg);
            pthread_mutex_unlock(&g_cams_lock);
            return ret;
        }

        // User allowed: connect libpw-v4l2 to PipeWire using this fresh portal remote fd!
        int real_cam_fd = -1;
        pthread_mutex_lock(&g_portal_open_lock);
        atomic_store(&g_current_portal_fd, portal_fd);
        if (ensure_v4l2_loaded() && v4l2_open) {
            real_cam_fd = v4l2_open(cam_path, O_RDWR);
        }
        int leftover = atomic_exchange(&g_current_portal_fd, -1);
        pthread_mutex_unlock(&g_portal_open_lock);

        if (leftover >= 0) {
            if (real_close) real_close(leftover);
            else close(leftover);
        }

        if (real_cam_fd < 0) {
            fprintf(stderr, "[pw-portal-shim] Failed to open libpw-v4l2 stream\n");
            pthread_mutex_lock(&g_cams_lock);
            cam = find_cam_locked(fd);
            if (!cam) {
                pthread_mutex_unlock(&g_cams_lock);
                errno = EBADF;
                return -1;
            }
            activate_dummy_mode_locked(cam);
            int ret = handle_dummy_ioctl_locked(cam, request, arg);
            pthread_mutex_unlock(&g_cams_lock);
            return ret;
        }

        // Apply saved format
        if (v4l2_ioctl) v4l2_ioctl(real_cam_fd, VIDIOC_S_FMT, &saved_fmt);
        else real_ioctl(real_cam_fd, VIDIOC_S_FMT, &saved_fmt);

        pthread_mutex_lock(&g_cams_lock);
        cam = find_cam_locked(fd);
        if (!cam) {
            pthread_mutex_unlock(&g_cams_lock);
            if (v4l2_close) v4l2_close(real_cam_fd);
            else if (real_close) real_close(real_cam_fd);
            errno = EBADF;
            return -1;
        }
        // Replace dummy eventfd with the real stream eventfd in the kernel table
        dup2(real_cam_fd, cam->app_fd);
        cam->real_fd = real_cam_fd;
        pthread_mutex_unlock(&g_cams_lock);

        return v4l2_ioctl ? v4l2_ioctl(real_cam_fd, request, arg) : real_ioctl(real_cam_fd, request, arg);
    }
    default:
        pthread_mutex_unlock(&g_cams_lock);
        return 0;
    }
}
