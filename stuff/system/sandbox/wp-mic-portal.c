#include <wp/wp.h>
#include <errno.h>
#include <fcntl.h>
#include <stdio.h>
#include <string.h>
#include <sys/socket.h>
#include <sys/time.h>
#include <sys/un.h>
#include <unistd.h>

WP_DEFINE_LOCAL_LOG_TOPIC ("m-mic-portal")

#define PORTAL_DEST       "org.freedesktop.impl.portal.desktop.gtk"
#define PORTAL_PATH       "/org/freedesktop/portal/desktop"
#define PORTAL_IFACE      "org.freedesktop.impl.portal.Access"

#define XDP_DEST          "org.freedesktop.portal.Desktop"
#define XDP_PATH          "/org/freedesktop/portal/desktop"
#define XDP_SCREENCAST    "org.freedesktop.portal.ScreenCast"
#define XDP_REQUEST       "org.freedesktop.portal.Request"
#define XDP_SESSION       "org.freedesktop.portal.Session"

#define PERM_STORE_DEST   "org.freedesktop.impl.portal.PermissionStore"
#define PERM_STORE_PATH   "/org/freedesktop/impl/portal/PermissionStore"
#define PERM_STORE_IFACE  "org.freedesktop.impl.portal.PermissionStore"

#define PRIVACY_BUS_NAME  "org.local.PrivacyControl"
#define PRIVACY_OBJ_PATH  "/org/local/PrivacyControl"
#define PRIVACY_IFACE     "org.local.PrivacyControl"

#define SHIM_BUS_NAME     "org.local.PrivacyCameraShim"
#define SHIM_OBJ_PATH     "/org/local/PrivacyCameraShim"
#define SHIM_IFACE        "org.local.PrivacyCameraShim"

enum
{
  ACTION_REQUEST_ACCESS,
  ACTION_REQUEST_STREAM_ACCESS,
  ACTION_SET_STREAM_GRANT,
  ACTION_HAS_STREAM_GRANT,
  ACTION_SET_OVERRIDE,
  ACTION_GET_OVERRIDE,
  ACTION_CLEAR_CLIENT_OVERRIDES,
  ACTION_PUBLISH_PRIVACY_STATE,
  ACTION_EMIT_REFRESH_PERMISSIONS,
  ACTION_GET_SHIM_CAMERAS,
  ACTION_EMIT_CAMERA_CONTROL,
  ACTION_SET_CAMERA_PERMISSION,
  ACTION_START_SCREENSHARE_REPICK,
  ACTION_CLEAR_SCREENSHARE_REPICK,
  ACTION_GET_REPICK_TARGET,
  ACTION_IS_CGROUP_ALIVE,
  SIGNAL_RESPONSE,
  SIGNAL_PRIVACY_ACTION,
  SIGNAL_REFRESH_PERMISSIONS,
  SIGNAL_SHIM_CAMERAS_CHANGED,
  SIGNAL_SCREENSHARE_REPICKED,
  LAST_SIGNAL
};

enum
{
  OVR_MICROPHONE = 0,
  OVR_CAMERA = 1,
  OVR_STREAM_AUDIO = 2,
  OVR_SCREENSHARE = 3,
  OVR_COUNT
};

static guint signals[LAST_SIGNAL] = { 0 };

static const gchar privacy_introspection_xml[] =
  "<node>"
  "  <interface name='org.local.PrivacyControl'>"
  "    <method name='GetState'>"
  "      <arg type='s' name='json' direction='out'/>"
  "    </method>"
  "    <method name='SetAccess'>"
  "      <arg type='s' name='category' direction='in'/>"
  "      <arg type='s' name='key' direction='in'/>"
  "      <arg type='s' name='action' direction='in'/>"
  "      <arg type='b' name='ok' direction='out'/>"
  "    </method>"
  "    <signal name='StateChanged'>"
  "      <arg type='s' name='json'/>"
  "    </signal>"
  "  </interface>"
  "</node>";

static const gchar shim_introspection_xml[] =
  "<node>"
  "  <interface name='org.local.PrivacyCameraShim'>"
  "    <method name='UpdateState'>"
  "      <arg type='s' name='dev_path' direction='in'/>"
  "      <arg type='s' name='card_name' direction='in'/>"
  "      <arg type='b' name='dummy' direction='in'/>"
  "      <arg type='b' name='streaming' direction='in'/>"
  "      <arg type='u' name='host_pid' direction='out'/>"
  "      <arg type='s' name='app_id' direction='out'/>"
  "    </method>"
  "    <signal name='CameraAccessChanged'>"
  "      <arg type='u' name='pid'/>"
  "      <arg type='s' name='app_id'/>"
  "      <arg type='b' name='granted'/>"
  "    </signal>"
  "  </interface>"
  "</node>";

typedef struct
{
  gchar *sender;
  gchar *dev_path;
  gchar *card_name;
  gchar *app_id;
  gchar *app_name;
  guint32 pid;
  gboolean dummy;
  gboolean streaming;
} ShimCamEntry;

static void
shim_cam_entry_free (gpointer data)
{
  ShimCamEntry *e = data;
  if (!e)
    return;
  g_free (e->sender);
  g_free (e->dev_path);
  g_free (e->card_name);
  g_free (e->app_id);
  g_free (e->app_name);
  g_free (e);
}

struct _WpMicPortalPlugin
{
  WpPlugin parent;
  WpPlugin *dbus;
  gulong dbus_notify_id;
  GDBusConnection *dbus_conn;
  GDBusNodeInfo *introspection;
  GDBusNodeInfo *shim_introspection;
  guint reg_id;
  guint own_id;
  guint shim_reg_id;
  guint shim_own_id;
  guint name_owner_sub_id;
  GHashTable *stream_grants;
  GHashTable *overrides[OVR_COUNT];
  GHashTable *shim_cameras;
  GHashTable *repick_sessions;
  GHashTable *repick_targets;
  GHashTable *repick_pending;
  gchar *privacy_state_json;
  guint next_id;
};

G_DECLARE_FINAL_TYPE (WpMicPortalPlugin, wp_mic_portal_plugin,
    WP, MIC_PORTAL_PLUGIN, WpPlugin)
G_DEFINE_TYPE (WpMicPortalPlugin, wp_mic_portal_plugin, WP_TYPE_PLUGIN)

typedef struct
{
  WpMicPortalPlugin *self;
  guint req_id;
} RequestData;

typedef struct
{
  WpMicPortalPlugin *self;
  GDBusMethodInvocation *invocation;
  gchar *sender;
  gchar *dev_path;
  gchar *card_name;
  gboolean dummy;
  gboolean streaming;
} ShimUpdateCall;

static void
shim_update_call_free (ShimUpdateCall *call)
{
  if (!call)
    return;
  g_clear_object (&call->self);
  g_clear_object (&call->invocation);
  g_free (call->sender);
  g_free (call->dev_path);
  g_free (call->card_name);
  g_free (call);
}

static gint
override_index_from_name (const gchar *category)
{
  if (!category)
    return -1;
  if (g_strcmp0 (category, "microphone") == 0)
    return OVR_MICROPHONE;
  if (g_strcmp0 (category, "camera") == 0)
    return OVR_CAMERA;
  if (g_strcmp0 (category, "stream_audio") == 0)
    return OVR_STREAM_AUDIO;
  if (g_strcmp0 (category, "screenshare") == 0)
    return OVR_SCREENSHARE;
  return -1;
}

static void
append_json_escaped (GString *out, const gchar *str)
{
  g_string_append_c (out, '"');
  if (str) {
    for (const guchar *p = (const guchar *) str; *p; p++) {
      switch (*p) {
      case '"':
        g_string_append (out, "\\\"");
        break;
      case '\\':
        g_string_append (out, "\\\\");
        break;
      case '\b':
        g_string_append (out, "\\b");
        break;
      case '\f':
        g_string_append (out, "\\f");
        break;
      case '\n':
        g_string_append (out, "\\n");
        break;
      case '\r':
        g_string_append (out, "\\r");
        break;
      case '\t':
        g_string_append (out, "\\t");
        break;
      default:
        if (*p < 0x20)
          g_string_append_printf (out, "\\u%04x", (guint) *p);
        else
          g_string_append_c (out, (gchar) *p);
        break;
      }
    }
  }
  g_string_append_c (out, '"');
}

static void
resolve_pid_identity (guint32 pid, gchar **out_app_id, gchar **out_app_name)
{
  gchar *app_id = NULL;
  gchar *app_name = NULL;

  if (pid > 0) {
    const gchar *rt = g_get_user_runtime_dir ();
    if (rt && *rt) {
      int fd = socket (AF_UNIX, SOCK_STREAM | SOCK_CLOEXEC, 0);
      if (fd >= 0) {
        struct timeval tv = { .tv_sec = 0, .tv_usec = 80000 };
        struct sockaddr_un addr;
        setsockopt (fd, SOL_SOCKET, SO_RCVTIMEO, &tv, sizeof (tv));
        setsockopt (fd, SOL_SOCKET, SO_SNDTIMEO, &tv, sizeof (tv));
        memset (&addr, 0, sizeof (addr));
        addr.sun_family = AF_UNIX;
        if (snprintf (addr.sun_path, sizeof (addr.sun_path),
                "%s/sb-sandbox-id.sock", rt) < (int) sizeof (addr.sun_path) &&
            connect (fd, (struct sockaddr *) &addr, sizeof (addr)) == 0) {
          guint32 u_pid = pid;
          size_t off = 0;
          gboolean ok = TRUE;
          while (off < sizeof (u_pid)) {
            ssize_t w = send (fd, (const char *) &u_pid + off,
                sizeof (u_pid) - off, MSG_NOSIGNAL);
            if (w < 0) {
              if (errno == EINTR)
                continue;
              ok = FALSE;
              break;
            }
            off += (size_t) w;
          }
          if (ok) {
            gchar buf[512];
            off = 0;
            while (off + 1 < sizeof (buf)) {
              ssize_t r = recv (fd, buf + off, sizeof (buf) - 1 - off, 0);
              if (r < 0) {
                if (errno == EINTR)
                  continue;
                break;
              }
              if (r == 0)
                break;
              off += (size_t) r;
              if (memchr (buf, '\n', off) != NULL)
                break;
            }
            buf[off] = '\0';
            gchar *nl = strchr (buf, '\n');
            if (nl)
              *nl = '\0';
            gchar *t1 = strchr (buf, '\t');
            if (t1) {
              *t1++ = '\0';
              gchar *t2 = strchr (t1, '\t');
              if (t2)
                *t2 = '\0';
              if ((g_strcmp0 (buf, "sb") == 0 || g_strcmp0 (buf, "flatpak") == 0) &&
                  *t1 != '\0') {
                app_id = g_strdup (t1);
              }
            }
          }
        }
        close (fd);
      }
    }

    g_autofree gchar *comm_path = g_strdup_printf ("/proc/%u/comm", pid);
    g_autofree gchar *comm = NULL;
    if (g_file_get_contents (comm_path, &comm, NULL, NULL)) {
      g_strstrip (comm);
      if (*comm && g_strcmp0 (comm, "xdg-dbus-proxy") != 0 &&
          g_strcmp0 (comm, "bwrap") != 0)
        app_name = g_strdup (comm);
    }
  }

  if (!app_name && app_id && *app_id) {
    const gchar *dot = strrchr (app_id, '.');
    app_name = g_strdup ((dot && dot[1] != '\0') ? (dot + 1) : app_id);
  }
  if (!app_name)
    app_name = g_strdup ("Application");
  if (!app_id)
    app_id = g_strdup ("");

  *out_app_id = app_id;
  *out_app_name = app_name;
}

static void
on_access_dialog_done (GObject *source, GAsyncResult *res, gpointer user_data)
{
  RequestData *rd = user_data;
  g_autoptr (GError) error = NULL;
  g_autoptr (GVariant) reply = NULL;
  gboolean granted = FALSE;

  reply = g_dbus_connection_call_finish (G_DBUS_CONNECTION (source), res, &error);
  if (error) {
    wp_warning_object (rd->self, "AccessDialog failed: %s", error->message);
  } else if (reply) {
    guint32 response = 1;
    g_autoptr (GVariant) results = NULL;
    g_variant_get (reply, "(u@a{sv})", &response, &results);
    granted = (response == 0);
  }

  g_signal_emit (rd->self, signals[SIGNAL_RESPONSE], 0, rd->req_id, granted);
  g_object_unref (rd->self);
  g_free (rd);
}

static guint
request_access_dialog (WpMicPortalPlugin *self,
    const gchar *app_id, const gchar *app_name, gboolean stream_audio)
{
  g_autoptr (GDBusConnection) conn = NULL;
  g_autofree gchar *handle_path = NULL;
  g_autofree gchar *display = NULL;
  g_autofree gchar *title = NULL;
  g_autofree gchar *subtitle = NULL;
  GVariantBuilder opts;
  RequestData *rd;
  guint req_id;

  if (!self->dbus)
    return 0;

  g_object_get (self->dbus, "connection", &conn, NULL);
  if (!conn) {
    wp_warning_object (self, "D-Bus session connection not ready");
    return 0;
  }

  if (app_id && *app_id) {
    if (app_name && *app_name && g_strcmp0 (app_id, app_name) != 0)
      display = g_strdup_printf ("%s (%s)", app_id, app_name);
    else
      display = g_strdup (app_id);
  } else if (app_name && *app_name) {
    display = g_strdup (app_name);
  } else {
    display = g_strdup ("An application");
  }

  req_id = ++self->next_id;
  if (stream_audio) {
    handle_path = g_strdup_printf (
        "/org/freedesktop/portal/desktop/request/wp_stream/r%u", req_id);
    title = g_strdup_printf ("Allow %s to Capture Application Audio?", display);
    subtitle = g_strdup_printf (
        "%s wants to capture audio from other applications.", display);
  } else {
    handle_path = g_strdup_printf (
        "/org/freedesktop/portal/desktop/request/wp_mic/r%u", req_id);
    title = g_strdup_printf ("Allow %s to Use the Microphone?", display);
    subtitle = g_strdup_printf ("%s wants to access the microphone.", display);
  }

  g_variant_builder_init (&opts, G_VARIANT_TYPE ("a{sv}"));
  g_variant_builder_add (&opts, "{sv}", "icon",
      g_variant_new_string (stream_audio
          ? "audio-speakers-symbolic"
          : "audio-input-microphone-symbolic"));
  g_variant_builder_add (&opts, "{sv}", "grant_label",
      g_variant_new_string ("Allow"));
  g_variant_builder_add (&opts, "{sv}", "deny_label",
      g_variant_new_string ("Deny"));

  rd = g_new0 (RequestData, 1);
  rd->self = g_object_ref (self);
  rd->req_id = req_id;

  g_dbus_connection_call (conn,
      PORTAL_DEST,
      PORTAL_PATH,
      PORTAL_IFACE,
      "AccessDialog",
      g_variant_new ("(osssssa{sv})",
          handle_path,
          app_id ? app_id : "",
          "",
          title,
          subtitle,
          stream_audio
              ? "This permission applies only to the current sharing session."
              : "This permission applies only to the current recording session.",
          &opts),
      G_VARIANT_TYPE ("(ua{sv})"),
      G_DBUS_CALL_FLAGS_NONE,
      -1,
      NULL,
      on_access_dialog_done,
      rd);

  return req_id;
}

static guint
wp_mic_portal_plugin_request_access (WpMicPortalPlugin *self,
    const gchar *app_id, const gchar *app_name)
{
  return request_access_dialog (self, app_id, app_name, FALSE);
}

static guint
wp_mic_portal_plugin_request_stream_access (WpMicPortalPlugin *self,
    const gchar *app_id, const gchar *app_name)
{
  return request_access_dialog (self, app_id, app_name, TRUE);
}

static void
wp_mic_portal_plugin_set_stream_grant (WpMicPortalPlugin *self,
    guint client_id, gboolean granted)
{
  if (!self->stream_grants)
    return;
  if (granted)
    g_hash_table_insert (self->stream_grants,
        GUINT_TO_POINTER (client_id), GINT_TO_POINTER (1));
  else
    g_hash_table_remove (self->stream_grants, GUINT_TO_POINTER (client_id));
}

static gboolean
wp_mic_portal_plugin_has_stream_grant (WpMicPortalPlugin *self,
    guint client_id)
{
  if (!self->stream_grants)
    return FALSE;
  return g_hash_table_contains (self->stream_grants, GUINT_TO_POINTER (client_id));
}

static void
wp_mic_portal_plugin_set_override (WpMicPortalPlugin *self,
    const gchar *category, guint client_id, gint state)
{
  gint idx = override_index_from_name (category);
  if (idx < 0 || !self->overrides[idx])
    return;
  if (state < 0) {
    g_hash_table_remove (self->overrides[idx], GUINT_TO_POINTER (client_id));
  } else {
    gint stored = state ? 2 : 1;
    g_hash_table_insert (self->overrides[idx],
        GUINT_TO_POINTER (client_id), GINT_TO_POINTER (stored));
  }
}

static gint
wp_mic_portal_plugin_get_override (WpMicPortalPlugin *self,
    const gchar *category, guint client_id)
{
  gint idx = override_index_from_name (category);
  gpointer val = NULL;
  if (idx < 0 || !self->overrides[idx])
    return -1;
  if (!g_hash_table_lookup_extended (self->overrides[idx],
          GUINT_TO_POINTER (client_id), NULL, &val))
    return -1;
  return GPOINTER_TO_INT (val) == 2 ? 1 : 0;
}

static void
close_portal_session (GDBusConnection *conn, const gchar *session_handle)
{
  if (!conn || !session_handle || *session_handle == '\0')
    return;
  g_dbus_connection_call (conn,
      XDP_DEST,
      session_handle,
      XDP_SESSION,
      "Close",
      NULL,
      NULL,
      G_DBUS_CALL_FLAGS_NONE,
      5000,
      NULL,
      NULL,
      NULL);
}

static void
wp_mic_portal_plugin_clear_screenshare_repick (WpMicPortalPlugin *self,
    guint client_id)
{
  if (self->repick_targets)
    g_hash_table_remove (self->repick_targets, GUINT_TO_POINTER (client_id));
  if (self->repick_sessions) {
    gpointer val = NULL;
    if (g_hash_table_steal_extended (self->repick_sessions,
            GUINT_TO_POINTER (client_id), NULL, &val)) {
      gchar *session_handle = val;
      close_portal_session (self->dbus_conn, session_handle);
      g_free (session_handle);
    }
  }
}

static guint
wp_mic_portal_plugin_get_repick_target (WpMicPortalPlugin *self,
    guint client_id)
{
  if (!self->repick_targets)
    return 0;
  return GPOINTER_TO_UINT (
      g_hash_table_lookup (self->repick_targets, GUINT_TO_POINTER (client_id)));
}

static gboolean
wp_mic_portal_plugin_is_cgroup_alive (WpMicPortalPlugin *self,
    const gchar *cgroup)
{
  (void) self;
  if (!cgroup || *cgroup == '\0')
    return FALSE;

  const gchar *rel = cgroup;
  const gchar *dcolon = strstr (rel, "::");
  if (dcolon)
    rel = dcolon + 2;

  g_autofree gchar *clean = g_strdup (rel);
  g_strchomp (clean);
  if (*clean != '/' || strstr (clean, "..") != NULL)
    return FALSE;

  g_autofree gchar *events_path = g_strdup_printf ("/sys/fs/cgroup%s/cgroup.events", clean);
  g_autofree gchar *contents = NULL;
  if (!g_file_get_contents (events_path, &contents, NULL, NULL) || !contents)
    return FALSE;

  return strstr (contents, "populated 1") != NULL;
}

typedef struct
{
  WpMicPortalPlugin *self;
  GDBusConnection *conn;
  guint client_id;
  gchar *sender_token;
  gchar *session_handle;
  guint sub_id;
  gint step;
  gboolean done;
  gint refcount;
} RepickCall;

static RepickCall *
repick_call_ref (RepickCall *rc)
{
  g_atomic_int_inc (&rc->refcount);
  return rc;
}

static void
repick_call_unref (gpointer data)
{
  RepickCall *rc = data;
  if (!rc)
    return;
  if (g_atomic_int_dec_and_test (&rc->refcount)) {
    g_clear_object (&rc->self);
    g_clear_object (&rc->conn);
    g_free (rc->sender_token);
    g_free (rc->session_handle);
    g_free (rc);
  }
}

static void
repick_call_fail_and_close (RepickCall *rc)
{
  if (!rc || rc->done)
    return;
  rc->done = TRUE;
  if (rc->sub_id != 0) {
    guint id = rc->sub_id;
    rc->sub_id = 0;
    g_dbus_connection_signal_unsubscribe (rc->conn, id);
  }
  if (rc->session_handle) {
    close_portal_session (rc->conn, rc->session_handle);
    g_clear_pointer (&rc->session_handle, g_free);
  }
  if (rc->self->repick_pending)
    g_hash_table_remove (rc->self->repick_pending, GUINT_TO_POINTER (rc->client_id));
}

static void
on_repick_method_done (GObject *source, GAsyncResult *res, gpointer user_data)
{
  RepickCall *rc = user_data;
  g_autoptr (GError) err = NULL;
  g_autoptr (GVariant) reply = g_dbus_connection_call_finish (
      G_DBUS_CONNECTION (source), res, &err);
  if (err && !rc->done) {
    wp_warning_object (rc->self, "ScreenCast repick step %d failed: %s",
        rc->step, err->message);
    repick_call_fail_and_close (rc);
  }
  repick_call_unref (rc);
}

static void on_repick_response (GDBusConnection *conn,
    const gchar *sender_name,
    const gchar *object_path,
    const gchar *interface_name,
    const gchar *signal_name,
    GVariant *parameters,
    gpointer user_data);

static gchar *
repick_subscribe_token (RepickCall *rc, const gchar *prefix)
{
  if (rc->sub_id != 0) {
    guint old_id = rc->sub_id;
    rc->sub_id = 0;
    g_dbus_connection_signal_unsubscribe (rc->conn, old_id);
  }
  guint seq = ++rc->self->next_id;
  gchar *token = g_strdup_printf ("%s_%u", prefix, seq);
  g_autofree gchar *req_path = g_strdup_printf (
      "/org/freedesktop/portal/desktop/request/%s/%s",
      rc->sender_token, token);
  rc->sub_id = g_dbus_connection_signal_subscribe (rc->conn,
      XDP_DEST,
      XDP_REQUEST,
      "Response",
      req_path,
      NULL,
      G_DBUS_SIGNAL_FLAGS_NONE,
      on_repick_response,
      repick_call_ref (rc),
      repick_call_unref);
  return token;
}

static void
on_repick_response (GDBusConnection *conn,
    const gchar *sender_name,
    const gchar *object_path,
    const gchar *interface_name,
    const gchar *signal_name,
    GVariant *parameters,
    gpointer user_data)
{
  (void) conn;
  (void) sender_name;
  (void) object_path;
  (void) interface_name;
  (void) signal_name;
  RepickCall *rc = repick_call_ref (user_data);

  if (rc->done) {
    repick_call_unref (rc);
    return;
  }

  if (rc->sub_id != 0) {
    guint id = rc->sub_id;
    rc->sub_id = 0;
    g_dbus_connection_signal_unsubscribe (rc->conn, id);
  }

  guint32 response = 2;
  g_autoptr (GVariant) results = NULL;
  if (parameters)
    g_variant_get (parameters, "(u@a{sv})", &response, &results);

  if (response != 0 || !results) {
    repick_call_fail_and_close (rc);
    repick_call_unref (rc);
    return;
  }

  if (rc->step == 1) {
    const gchar *sess = NULL;
    if (!g_variant_lookup (results, "session_handle", "&s", &sess) || !sess || !*sess) {
      repick_call_fail_and_close (rc);
      repick_call_unref (rc);
      return;
    }
    rc->session_handle = g_strdup (sess);
    rc->step = 2;

    g_autofree gchar *token = repick_subscribe_token (rc, "wp_repick_ss");
    GVariantBuilder opts;
    g_variant_builder_init (&opts, G_VARIANT_TYPE ("a{sv}"));
    g_variant_builder_add (&opts, "{sv}", "handle_token", g_variant_new_string (token));
    g_variant_builder_add (&opts, "{sv}", "types", g_variant_new_uint32 (1u | 2u | 4u));
    g_variant_builder_add (&opts, "{sv}", "multiple", g_variant_new_boolean (FALSE));
    g_variant_builder_add (&opts, "{sv}", "cursor_mode", g_variant_new_uint32 (2u));

    g_dbus_connection_call (rc->conn,
        XDP_DEST,
        XDP_PATH,
        XDP_SCREENCAST,
        "SelectSources",
        g_variant_new ("(oa{sv})", rc->session_handle, &opts),
        G_VARIANT_TYPE ("(o)"),
        G_DBUS_CALL_FLAGS_NONE,
        10000,
        NULL,
        on_repick_method_done,
        repick_call_ref (rc));
  } else if (rc->step == 2) {
    rc->step = 3;

    g_autofree gchar *token = repick_subscribe_token (rc, "wp_repick_st");
    GVariantBuilder opts;
    g_variant_builder_init (&opts, G_VARIANT_TYPE ("a{sv}"));
    g_variant_builder_add (&opts, "{sv}", "handle_token", g_variant_new_string (token));

    g_dbus_connection_call (rc->conn,
        XDP_DEST,
        XDP_PATH,
        XDP_SCREENCAST,
        "Start",
        g_variant_new ("(osa{sv})", rc->session_handle, "", &opts),
        G_VARIANT_TYPE ("(o)"),
        G_DBUS_CALL_FLAGS_NONE,
        -1,
        NULL,
        on_repick_method_done,
        repick_call_ref (rc));
  } else if (rc->step == 3) {
    g_autoptr (GVariantIter) streams_iter = NULL;
    guint32 node_id = 0;
    if (g_variant_lookup (results, "streams", "a(ua{sv})", &streams_iter) && streams_iter) {
      guint32 sid = 0;
      g_autoptr (GVariant) sprops = NULL;
      if (g_variant_iter_next (streams_iter, "(u@a{sv})", &sid, &sprops))
        node_id = sid;
    }

    if (node_id == 0) {
      repick_call_fail_and_close (rc);
      repick_call_unref (rc);
      return;
    }

    rc->done = TRUE;
    if (rc->self->repick_pending)
      g_hash_table_remove (rc->self->repick_pending, GUINT_TO_POINTER (rc->client_id));

    gchar *old_session = NULL;
    if (rc->self->repick_sessions) {
      gpointer old_val = NULL;
      if (g_hash_table_steal_extended (rc->self->repick_sessions,
              GUINT_TO_POINTER (rc->client_id), NULL, &old_val))
        old_session = old_val;
      g_hash_table_replace (rc->self->repick_sessions,
          GUINT_TO_POINTER (rc->client_id), g_steal_pointer (&rc->session_handle));
    }
    if (rc->self->repick_targets) {
      g_hash_table_replace (rc->self->repick_targets,
          GUINT_TO_POINTER (rc->client_id), GUINT_TO_POINTER (node_id));
    }

    g_signal_emit (rc->self, signals[SIGNAL_SCREENSHARE_REPICKED], 0,
        rc->client_id, (guint) node_id);

    if (old_session) {
      close_portal_session (rc->conn, old_session);
      g_free (old_session);
    }
  }

  repick_call_unref (rc);
}

static gboolean
wp_mic_portal_plugin_start_screenshare_repick (WpMicPortalPlugin *self,
    guint client_id)
{
  if (!self->dbus_conn || client_id == 0)
    return FALSE;
  if (self->repick_pending &&
      g_hash_table_contains (self->repick_pending, GUINT_TO_POINTER (client_id)))
    return TRUE;

  const gchar *uniq = g_dbus_connection_get_unique_name (self->dbus_conn);
  if (!uniq || *uniq == '\0')
    return FALSE;

  gchar *sender_tok = g_strdup (uniq[0] == ':' ? (uniq + 1) : uniq);
  for (gchar *p = sender_tok; *p; p++) {
    if (*p == '.')
      *p = '_';
  }

  RepickCall *rc = g_new0 (RepickCall, 1);
  rc->self = g_object_ref (self);
  rc->conn = g_object_ref (self->dbus_conn);
  rc->client_id = client_id;
  rc->sender_token = sender_tok;
  rc->step = 1;
  rc->refcount = 1;

  if (self->repick_pending)
    g_hash_table_insert (self->repick_pending,
        GUINT_TO_POINTER (client_id), GINT_TO_POINTER (1));

  g_autofree gchar *req_tok = repick_subscribe_token (rc, "wp_repick_cs");
  g_autofree gchar *sess_tok = g_strdup_printf ("wp_repick_s_%u", ++self->next_id);

  GVariantBuilder opts;
  g_variant_builder_init (&opts, G_VARIANT_TYPE ("a{sv}"));
  g_variant_builder_add (&opts, "{sv}", "handle_token", g_variant_new_string (req_tok));
  g_variant_builder_add (&opts, "{sv}", "session_handle_token", g_variant_new_string (sess_tok));

  g_dbus_connection_call (rc->conn,
      XDP_DEST,
      XDP_PATH,
      XDP_SCREENCAST,
      "CreateSession",
      g_variant_new ("(a{sv})", &opts),
      G_VARIANT_TYPE ("(o)"),
      G_DBUS_CALL_FLAGS_NONE,
      10000,
      NULL,
      on_repick_method_done,
      repick_call_ref (rc));

  repick_call_unref (rc);
  return TRUE;
}

static void
wp_mic_portal_plugin_clear_client_overrides (WpMicPortalPlugin *self,
    guint client_id)
{
  for (int i = 0; i < OVR_COUNT; i++) {
    if (self->overrides[i])
      g_hash_table_remove (self->overrides[i], GUINT_TO_POINTER (client_id));
  }
  if (self->stream_grants)
    g_hash_table_remove (self->stream_grants, GUINT_TO_POINTER (client_id));
  wp_mic_portal_plugin_clear_screenshare_repick (self, client_id);
}

static void
wp_mic_portal_plugin_publish_privacy_state (WpMicPortalPlugin *self,
    const gchar *json)
{
  const gchar *next = (json && *json) ? json : "{\"items\":[]}";
  if (g_strcmp0 (self->privacy_state_json, next) == 0)
    return;

  g_free (self->privacy_state_json);
  self->privacy_state_json = g_strdup (next);

  if (self->dbus_conn && self->reg_id != 0) {
    g_autoptr (GError) err = NULL;
    if (!g_dbus_connection_emit_signal (self->dbus_conn,
            NULL,
            PRIVACY_OBJ_PATH,
            PRIVACY_IFACE,
            "StateChanged",
            g_variant_new ("(s)", self->privacy_state_json),
            &err)) {
      wp_warning_object (self, "Failed to emit StateChanged: %s", err->message);
    }
  }
}

static void
wp_mic_portal_plugin_emit_refresh_permissions (WpMicPortalPlugin *self,
    const gchar *category, guint client_id, gint action)
{
  g_signal_emit (self, signals[SIGNAL_REFRESH_PERMISSIONS], 0,
      category ? category : "", client_id, action);
}

static gchar *
wp_mic_portal_plugin_get_shim_cameras (WpMicPortalPlugin *self)
{
  GString *out = g_string_new ("[");
  gboolean first = TRUE;
  GHashTableIter iter;
  gpointer key, val;

  if (self->shim_cameras) {
    g_hash_table_iter_init (&iter, self->shim_cameras);
    while (g_hash_table_iter_next (&iter, &key, &val)) {
      ShimCamEntry *e = val;
      if (!e || !e->streaming)
        continue;
      if (!first)
        g_string_append_c (out, ',');
      first = FALSE;
      g_string_append (out, "{\"pid\":");
      g_string_append_printf (out, "%u", e->pid);
      g_string_append (out, ",\"app_id\":");
      append_json_escaped (out, e->app_id);
      g_string_append (out, ",\"app_name\":");
      append_json_escaped (out, e->app_name);
      g_string_append (out, ",\"dev_path\":");
      append_json_escaped (out, e->dev_path);
      g_string_append (out, ",\"card_name\":");
      append_json_escaped (out, e->card_name);
      g_string_append (out, ",\"dummy\":");
      g_string_append (out, e->dummy ? "true" : "false");
      g_string_append (out, ",\"streaming\":");
      g_string_append (out, e->streaming ? "true" : "false");
      g_string_append_c (out, '}');
    }
  }
  g_string_append_c (out, ']');
  return g_string_free (out, FALSE);
}

static void
wp_mic_portal_plugin_emit_camera_control (WpMicPortalPlugin *self,
    guint pid, const gchar *app_id, gboolean granted)
{
  if (!self->dbus_conn || self->shim_reg_id == 0)
    return;
  g_autoptr (GError) err = NULL;
  if (!g_dbus_connection_emit_signal (self->dbus_conn,
          NULL,
          SHIM_OBJ_PATH,
          SHIM_IFACE,
          "CameraAccessChanged",
          g_variant_new ("(usb)", (guint32) pid, app_id ? app_id : "", granted),
          &err)) {
    wp_warning_object (self, "Failed to emit CameraAccessChanged: %s",
        err ? err->message : "unknown");
  }
}

typedef struct
{
  WpMicPortalPlugin *self;
  guint pid;
  gchar *app_id;
  gboolean granted;
  gboolean emit_signal;
} SetPermCall;

static void
on_permission_store_done (GObject *source, GAsyncResult *res, gpointer user_data)
{
  SetPermCall *call = user_data;
  g_autoptr (GError) err = NULL;
  g_autoptr (GVariant) reply = g_dbus_connection_call_finish (
      G_DBUS_CONNECTION (source), res, &err);
  if (err)
    wp_warning_object (call->self, "PermissionStore update failed: %s", err->message);
  if (call->emit_signal) {
    wp_mic_portal_plugin_emit_camera_control (call->self,
        call->pid, call->app_id, call->granted);
  }
  g_object_unref (call->self);
  g_free (call->app_id);
  g_free (call);
}

static void
wp_mic_portal_plugin_set_camera_permission (WpMicPortalPlugin *self,
    const gchar *app_id, const gchar *perm, guint notify_pid, gboolean emit_signal)
{
  if (!self->dbus_conn) {
    if (emit_signal) {
      wp_mic_portal_plugin_emit_camera_control (self,
          notify_pid, app_id, g_strcmp0 (perm, "yes") == 0);
    }
    return;
  }

  const gchar *target_app = app_id ? app_id : "";
  if (*target_app == '\0') {
    if (emit_signal) {
      wp_mic_portal_plugin_emit_camera_control (self,
          notify_pid, "", g_strcmp0 (perm, "yes") == 0);
    }
    return;
  }

  SetPermCall *call = g_new0 (SetPermCall, 1);
  call->self = g_object_ref (self);
  call->pid = notify_pid;
  call->app_id = g_strdup (target_app);
  call->granted = (g_strcmp0 (perm, "yes") == 0);
  call->emit_signal = emit_signal;

  if (perm && *perm) {
    const gchar *perms[2] = { perm, NULL };
    g_dbus_connection_call (self->dbus_conn,
        PERM_STORE_DEST,
        PERM_STORE_PATH,
        PERM_STORE_IFACE,
        "SetPermission",
        g_variant_new ("(sbss^as)",
            "devices", TRUE, "camera", target_app, perms),
        NULL,
        G_DBUS_CALL_FLAGS_NONE,
        5000,
        NULL,
        on_permission_store_done,
        call);
  } else {
    g_dbus_connection_call (self->dbus_conn,
        PERM_STORE_DEST,
        PERM_STORE_PATH,
        PERM_STORE_IFACE,
        "DeletePermission",
        g_variant_new ("(sss)", "devices", "camera", target_app),
        NULL,
        G_DBUS_CALL_FLAGS_NONE,
        5000,
        NULL,
        on_permission_store_done,
        call);
  }
}

static void
on_dbus_method_call (GDBusConnection *connection,
    const gchar *sender,
    const gchar *object_path,
    const gchar *interface_name,
    const gchar *method_name,
    GVariant *parameters,
    GDBusMethodInvocation *invocation,
    gpointer user_data)
{
  (void) connection;
  (void) sender;
  (void) object_path;
  (void) interface_name;
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (user_data);

  if (g_strcmp0 (method_name, "GetState") == 0) {
    const gchar *json = self->privacy_state_json
        ? self->privacy_state_json
        : "{\"items\":[]}";
    g_dbus_method_invocation_return_value (invocation,
        g_variant_new ("(s)", json));
    return;
  }

  if (g_strcmp0 (method_name, "SetAccess") == 0) {
    const gchar *category = NULL;
    const gchar *key = NULL;
    const gchar *action = NULL;
    gboolean ok = FALSE;

    g_variant_get (parameters, "(&s&s&s)", &category, &key, &action);
    g_signal_emit (self, signals[SIGNAL_PRIVACY_ACTION], 0,
        category, key, action, &ok);
    g_dbus_method_invocation_return_value (invocation,
        g_variant_new ("(b)", ok));
    return;
  }

  g_dbus_method_invocation_return_error (invocation,
      G_DBUS_ERROR, G_DBUS_ERROR_UNKNOWN_METHOD,
      "Unknown method: %s", method_name);
}

static void
on_shim_pid_resolved (GObject *source, GAsyncResult *res, gpointer user_data)
{
  ShimUpdateCall *call = user_data;
  g_autoptr (GError) err = NULL;
  g_autoptr (GVariant) reply = g_dbus_connection_call_finish (
      G_DBUS_CONNECTION (source), res, &err);
  guint32 pid = 0;

  if (reply && !err)
    g_variant_get (reply, "(u)", &pid);

  gchar *app_id = NULL;
  gchar *app_name = NULL;
  resolve_pid_identity (pid, &app_id, &app_name);

  WpMicPortalPlugin *self = call->self;
  if (self->shim_cameras) {
    g_autofree gchar *entry_key = g_strdup_printf ("%s|%s",
        call->sender ? call->sender : "",
        call->dev_path ? call->dev_path : "");
    if (!call->streaming) {
      g_hash_table_remove (self->shim_cameras, entry_key);
    } else {
      ShimCamEntry *e = g_new0 (ShimCamEntry, 1);
      e->sender = g_strdup (call->sender ? call->sender : "");
      e->dev_path = g_strdup (call->dev_path ? call->dev_path : "");
      e->card_name = g_strdup (call->card_name ? call->card_name : "Camera");
      e->app_id = g_strdup (app_id);
      e->app_name = g_strdup (app_name);
      e->pid = pid;
      e->dummy = call->dummy;
      e->streaming = call->streaming;
      g_hash_table_replace (self->shim_cameras, g_strdup (entry_key), e);
    }
    g_signal_emit (self, signals[SIGNAL_SHIM_CAMERAS_CHANGED], 0);
  }

  g_dbus_method_invocation_return_value (call->invocation,
      g_variant_new ("(us)", pid, app_id ? app_id : ""));

  g_free (app_id);
  g_free (app_name);
  shim_update_call_free (call);
}

static void
on_shim_method_call (GDBusConnection *connection,
    const gchar *sender,
    const gchar *object_path,
    const gchar *interface_name,
    const gchar *method_name,
    GVariant *parameters,
    GDBusMethodInvocation *invocation,
    gpointer user_data)
{
  (void) object_path;
  (void) interface_name;
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (user_data);

  if (g_strcmp0 (method_name, "UpdateState") == 0) {
    const gchar *dev_path = NULL;
    const gchar *card_name = NULL;
    gboolean dummy = FALSE;
    gboolean streaming = FALSE;
    g_variant_get (parameters, "(&s&sbb)", &dev_path, &card_name, &dummy, &streaming);

    ShimUpdateCall *call = g_new0 (ShimUpdateCall, 1);
    call->self = g_object_ref (self);
    call->invocation = g_object_ref (invocation);
    call->sender = g_strdup (sender ? sender : "");
    call->dev_path = g_strdup (dev_path ? dev_path : "");
    call->card_name = g_strdup (card_name ? card_name : "Camera");
    call->dummy = dummy;
    call->streaming = streaming;

    g_dbus_connection_call (connection,
        "org.freedesktop.DBus",
        "/org/freedesktop/DBus",
        "org.freedesktop.DBus",
        "GetConnectionUnixProcessID",
        g_variant_new ("(s)", call->sender),
        G_VARIANT_TYPE ("(u)"),
        G_DBUS_CALL_FLAGS_NONE,
        2000,
        NULL,
        on_shim_pid_resolved,
        call);
    return;
  }

  g_dbus_method_invocation_return_error (invocation,
      G_DBUS_ERROR, G_DBUS_ERROR_UNKNOWN_METHOD,
      "Unknown method: %s", method_name);
}

static void
on_name_owner_changed (GDBusConnection *connection,
    const gchar *sender_name,
    const gchar *object_path,
    const gchar *interface_name,
    const gchar *signal_name,
    GVariant *parameters,
    gpointer user_data)
{
  (void) connection;
  (void) sender_name;
  (void) object_path;
  (void) interface_name;
  (void) signal_name;
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (user_data);
  const gchar *name = NULL;
  const gchar *old_owner = NULL;
  const gchar *new_owner = NULL;

  if (!self->shim_cameras || !parameters)
    return;

  g_variant_get (parameters, "(&s&s&s)", &name, &old_owner, &new_owner);
  if (!name || name[0] != ':' || (new_owner && *new_owner != '\0'))
    return;

  gboolean removed = FALSE;
  GHashTableIter iter;
  gpointer k, v;
  g_hash_table_iter_init (&iter, self->shim_cameras);
  while (g_hash_table_iter_next (&iter, &k, &v)) {
    ShimCamEntry *e = v;
    if (e && g_strcmp0 (e->sender, name) == 0) {
      g_hash_table_iter_remove (&iter);
      removed = TRUE;
    }
  }
  if (removed)
    g_signal_emit (self, signals[SIGNAL_SHIM_CAMERAS_CHANGED], 0);
}

static const GDBusInterfaceVTable privacy_vtable = {
  .method_call = on_dbus_method_call,
  .get_property = NULL,
  .set_property = NULL,
};

static const GDBusInterfaceVTable shim_vtable = {
  .method_call = on_shim_method_call,
  .get_property = NULL,
  .set_property = NULL,
};

static void
teardown_dbus_export (WpMicPortalPlugin *self)
{
  if (self->own_id != 0) {
    g_bus_unown_name (self->own_id);
    self->own_id = 0;
  }
  if (self->shim_own_id != 0) {
    g_bus_unown_name (self->shim_own_id);
    self->shim_own_id = 0;
  }
  if (self->dbus_conn && self->name_owner_sub_id != 0) {
    g_dbus_connection_signal_unsubscribe (self->dbus_conn, self->name_owner_sub_id);
    self->name_owner_sub_id = 0;
  }
  if (self->dbus_conn && self->reg_id != 0) {
    g_dbus_connection_unregister_object (self->dbus_conn, self->reg_id);
    self->reg_id = 0;
  }
  if (self->dbus_conn && self->shim_reg_id != 0) {
    g_dbus_connection_unregister_object (self->dbus_conn, self->shim_reg_id);
    self->shim_reg_id = 0;
  }
  g_clear_object (&self->dbus_conn);
}

static void
sync_dbus_export (WpMicPortalPlugin *self)
{
  g_autoptr (GDBusConnection) conn = NULL;
  g_autoptr (GError) error = NULL;

  if (!self->dbus)
    return;

  g_object_get (self->dbus, "connection", &conn, NULL);
  if (conn == self->dbus_conn)
    return;

  teardown_dbus_export (self);
  if (!conn)
    return;

  if (!self->introspection) {
    self->introspection = g_dbus_node_info_new_for_xml (
        privacy_introspection_xml, &error);
    if (!self->introspection) {
      wp_warning_object (self, "Failed to parse D-Bus XML: %s",
          error ? error->message : "unknown");
      return;
    }
  }

  if (!self->shim_introspection) {
    self->shim_introspection = g_dbus_node_info_new_for_xml (
        shim_introspection_xml, &error);
    if (!self->shim_introspection) {
      wp_warning_object (self, "Failed to parse shim D-Bus XML: %s",
          error ? error->message : "unknown");
      return;
    }
  }

  self->reg_id = g_dbus_connection_register_object (conn,
      PRIVACY_OBJ_PATH,
      self->introspection->interfaces[0],
      &privacy_vtable,
      self,
      NULL,
      &error);
  if (self->reg_id == 0) {
    wp_warning_object (self, "Failed to register PrivacyControl D-Bus object: %s",
        error ? error->message : "unknown");
    return;
  }

  self->shim_reg_id = g_dbus_connection_register_object (conn,
      SHIM_OBJ_PATH,
      self->shim_introspection->interfaces[0],
      &shim_vtable,
      self,
      NULL,
      &error);
  if (self->shim_reg_id == 0) {
    wp_warning_object (self, "Failed to register PrivacyCameraShim D-Bus object: %s",
        error ? error->message : "unknown");
  }

  self->dbus_conn = g_object_ref (conn);
  self->name_owner_sub_id = g_dbus_connection_signal_subscribe (conn,
      "org.freedesktop.DBus",
      "org.freedesktop.DBus",
      "NameOwnerChanged",
      "/org/freedesktop/DBus",
      NULL,
      G_DBUS_SIGNAL_FLAGS_NONE,
      on_name_owner_changed,
      self,
      NULL);

  self->own_id = g_bus_own_name_on_connection (conn,
      PRIVACY_BUS_NAME,
      G_BUS_NAME_OWNER_FLAGS_ALLOW_REPLACEMENT | G_BUS_NAME_OWNER_FLAGS_REPLACE,
      NULL, NULL, NULL, NULL);

  if (self->shim_reg_id != 0) {
    self->shim_own_id = g_bus_own_name_on_connection (conn,
        SHIM_BUS_NAME,
        G_BUS_NAME_OWNER_FLAGS_ALLOW_REPLACEMENT | G_BUS_NAME_OWNER_FLAGS_REPLACE,
        NULL, NULL, NULL, NULL);
  }
}

static void
on_dbus_connection_notify (GObject *obj, GParamSpec *pspec, gpointer user_data)
{
  (void) obj;
  (void) pspec;
  sync_dbus_export (WP_MIC_PORTAL_PLUGIN (user_data));
}

static void
wp_mic_portal_plugin_init (WpMicPortalPlugin *self)
{
  self->stream_grants = g_hash_table_new (g_direct_hash, g_direct_equal);
  for (int i = 0; i < OVR_COUNT; i++)
    self->overrides[i] = g_hash_table_new (g_direct_hash, g_direct_equal);
  self->shim_cameras = g_hash_table_new_full (
      g_str_hash, g_str_equal, g_free, shim_cam_entry_free);
  self->repick_sessions = g_hash_table_new_full (
      g_direct_hash, g_direct_equal, NULL, g_free);
  self->repick_targets = g_hash_table_new (g_direct_hash, g_direct_equal);
  self->repick_pending = g_hash_table_new (g_direct_hash, g_direct_equal);
  self->privacy_state_json = g_strdup ("{\"items\":[]}");
  self->next_id = 0;
}

static void
wp_mic_portal_plugin_enable (WpPlugin *plugin, WpTransition *transition)
{
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (plugin);
  g_autoptr (WpCore) core = wp_object_get_core (WP_OBJECT (self));

  self->dbus = wp_plugin_find (core, "dbus-connection");
  if (!self->dbus) {
    wp_transition_return_error (transition, g_error_new (WP_DOMAIN_LIBRARY,
        WP_LIBRARY_ERROR_INVARIANT,
        "dbus-connection module must be loaded before mic-portal"));
    return;
  }

  self->dbus_notify_id = g_signal_connect (self->dbus,
      "notify::connection", G_CALLBACK (on_dbus_connection_notify), self);
  sync_dbus_export (self);

  wp_object_update_features (WP_OBJECT (self), WP_PLUGIN_FEATURE_ENABLED, 0);
}

static void
wp_mic_portal_plugin_disable (WpPlugin *plugin)
{
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (plugin);
  if (self->dbus && self->dbus_notify_id != 0) {
    g_signal_handler_disconnect (self->dbus, self->dbus_notify_id);
    self->dbus_notify_id = 0;
  }
  if (self->repick_sessions) {
    GHashTableIter iter;
    gpointer k, v;
    g_hash_table_iter_init (&iter, self->repick_sessions);
    while (g_hash_table_iter_next (&iter, &k, &v))
      close_portal_session (self->dbus_conn, (const gchar *) v);
    g_hash_table_remove_all (self->repick_sessions);
  }
  if (self->repick_targets)
    g_hash_table_remove_all (self->repick_targets);
  if (self->repick_pending)
    g_hash_table_remove_all (self->repick_pending);
  teardown_dbus_export (self);
  g_clear_object (&self->dbus);
  if (self->stream_grants)
    g_hash_table_remove_all (self->stream_grants);
  for (int i = 0; i < OVR_COUNT; i++) {
    if (self->overrides[i])
      g_hash_table_remove_all (self->overrides[i]);
  }
  if (self->shim_cameras)
    g_hash_table_remove_all (self->shim_cameras);
  wp_object_update_features (WP_OBJECT (self), 0, WP_PLUGIN_FEATURE_ENABLED);
}

static void
wp_mic_portal_plugin_finalize (GObject *object)
{
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (object);
  teardown_dbus_export (self);
  g_clear_pointer (&self->introspection, g_dbus_node_info_unref);
  g_clear_pointer (&self->shim_introspection, g_dbus_node_info_unref);
  g_clear_pointer (&self->privacy_state_json, g_free);
  g_clear_pointer (&self->stream_grants, g_hash_table_unref);
  for (int i = 0; i < OVR_COUNT; i++)
    g_clear_pointer (&self->overrides[i], g_hash_table_unref);
  g_clear_pointer (&self->shim_cameras, g_hash_table_unref);
  g_clear_pointer (&self->repick_sessions, g_hash_table_unref);
  g_clear_pointer (&self->repick_targets, g_hash_table_unref);
  g_clear_pointer (&self->repick_pending, g_hash_table_unref);
  G_OBJECT_CLASS (wp_mic_portal_plugin_parent_class)->finalize (object);
}

static void
wp_mic_portal_plugin_class_init (WpMicPortalPluginClass *klass)
{
  GObjectClass *object_class = (GObjectClass *) klass;
  WpPluginClass *plugin_class = (WpPluginClass *) klass;

  object_class->finalize = wp_mic_portal_plugin_finalize;
  plugin_class->enable = wp_mic_portal_plugin_enable;
  plugin_class->disable = wp_mic_portal_plugin_disable;

  signals[ACTION_REQUEST_ACCESS] = g_signal_new_class_handler (
      "request-access", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_request_access,
      NULL, NULL, NULL,
      G_TYPE_UINT, 2, G_TYPE_STRING, G_TYPE_STRING);

  signals[ACTION_REQUEST_STREAM_ACCESS] = g_signal_new_class_handler (
      "request-stream-access", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_request_stream_access,
      NULL, NULL, NULL,
      G_TYPE_UINT, 2, G_TYPE_STRING, G_TYPE_STRING);

  signals[ACTION_SET_STREAM_GRANT] = g_signal_new_class_handler (
      "set-stream-grant", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_set_stream_grant,
      NULL, NULL, NULL,
      G_TYPE_NONE, 2, G_TYPE_UINT, G_TYPE_BOOLEAN);

  signals[ACTION_HAS_STREAM_GRANT] = g_signal_new_class_handler (
      "has-stream-grant", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_has_stream_grant,
      NULL, NULL, NULL,
      G_TYPE_BOOLEAN, 1, G_TYPE_UINT);

  signals[ACTION_SET_OVERRIDE] = g_signal_new_class_handler (
      "set-override", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_set_override,
      NULL, NULL, NULL,
      G_TYPE_NONE, 3, G_TYPE_STRING, G_TYPE_UINT, G_TYPE_INT);

  signals[ACTION_GET_OVERRIDE] = g_signal_new_class_handler (
      "get-override", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_get_override,
      NULL, NULL, NULL,
      G_TYPE_INT, 2, G_TYPE_STRING, G_TYPE_UINT);

  signals[ACTION_CLEAR_CLIENT_OVERRIDES] = g_signal_new_class_handler (
      "clear-client-overrides", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_clear_client_overrides,
      NULL, NULL, NULL,
      G_TYPE_NONE, 1, G_TYPE_UINT);

  signals[ACTION_PUBLISH_PRIVACY_STATE] = g_signal_new_class_handler (
      "publish-privacy-state", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_publish_privacy_state,
      NULL, NULL, NULL,
      G_TYPE_NONE, 1, G_TYPE_STRING);

  signals[ACTION_EMIT_REFRESH_PERMISSIONS] = g_signal_new_class_handler (
      "emit-refresh-permissions", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_emit_refresh_permissions,
      NULL, NULL, NULL,
      G_TYPE_NONE, 3, G_TYPE_STRING, G_TYPE_UINT, G_TYPE_INT);

  signals[ACTION_GET_SHIM_CAMERAS] = g_signal_new_class_handler (
      "get-shim-cameras", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_get_shim_cameras,
      NULL, NULL, NULL,
      G_TYPE_STRING, 0);

  signals[ACTION_EMIT_CAMERA_CONTROL] = g_signal_new_class_handler (
      "emit-camera-control", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_emit_camera_control,
      NULL, NULL, NULL,
      G_TYPE_NONE, 3, G_TYPE_UINT, G_TYPE_STRING, G_TYPE_BOOLEAN);

  signals[ACTION_SET_CAMERA_PERMISSION] = g_signal_new_class_handler (
      "set-camera-permission", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_set_camera_permission,
      NULL, NULL, NULL,
      G_TYPE_NONE, 4, G_TYPE_STRING, G_TYPE_STRING, G_TYPE_UINT, G_TYPE_BOOLEAN);

  signals[ACTION_START_SCREENSHARE_REPICK] = g_signal_new_class_handler (
      "start-screenshare-repick", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_start_screenshare_repick,
      NULL, NULL, NULL,
      G_TYPE_BOOLEAN, 1, G_TYPE_UINT);

  signals[ACTION_CLEAR_SCREENSHARE_REPICK] = g_signal_new_class_handler (
      "clear-screenshare-repick", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_clear_screenshare_repick,
      NULL, NULL, NULL,
      G_TYPE_NONE, 1, G_TYPE_UINT);

  signals[ACTION_GET_REPICK_TARGET] = g_signal_new_class_handler (
      "get-repick-target", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_get_repick_target,
      NULL, NULL, NULL,
      G_TYPE_UINT, 1, G_TYPE_UINT);

  signals[ACTION_IS_CGROUP_ALIVE] = g_signal_new_class_handler (
      "is-cgroup-alive", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST | G_SIGNAL_ACTION,
      (GCallback) wp_mic_portal_plugin_is_cgroup_alive,
      NULL, NULL, NULL,
      G_TYPE_BOOLEAN, 1, G_TYPE_STRING);

  signals[SIGNAL_RESPONSE] = g_signal_new (
      "response", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST,
      0, NULL, NULL, NULL,
      G_TYPE_NONE, 2, G_TYPE_UINT, G_TYPE_BOOLEAN);

  signals[SIGNAL_PRIVACY_ACTION] = g_signal_new (
      "privacy-action", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST,
      0, g_signal_accumulator_true_handled, NULL, NULL,
      G_TYPE_BOOLEAN, 3, G_TYPE_STRING, G_TYPE_STRING, G_TYPE_STRING);

  signals[SIGNAL_REFRESH_PERMISSIONS] = g_signal_new (
      "refresh-permissions", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST,
      0, NULL, NULL, NULL,
      G_TYPE_NONE, 3, G_TYPE_STRING, G_TYPE_UINT, G_TYPE_INT);

  signals[SIGNAL_SHIM_CAMERAS_CHANGED] = g_signal_new (
      "shim-cameras-changed", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST,
      0, NULL, NULL, NULL,
      G_TYPE_NONE, 0);

  signals[SIGNAL_SCREENSHARE_REPICKED] = g_signal_new (
      "screenshare-repicked", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST,
      0, NULL, NULL, NULL,
      G_TYPE_NONE, 2, G_TYPE_UINT, G_TYPE_UINT);
}

WP_PLUGIN_EXPORT GObject *
wireplumber__module_init (WpCore *core, WpSpaJson *args, GError **error)
{
  (void) args;
  (void) error;
  return G_OBJECT (g_object_new (
      wp_mic_portal_plugin_get_type (),
      "name", "mic-portal",
      "core", core,
      NULL));
}
