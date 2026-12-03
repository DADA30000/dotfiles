#include <wp/wp.h>

WP_DEFINE_LOCAL_LOG_TOPIC ("m-mic-portal")

#define PORTAL_DEST  "org.freedesktop.impl.portal.desktop.gtk"
#define PORTAL_PATH  "/org/freedesktop/portal/desktop"
#define PORTAL_IFACE "org.freedesktop.impl.portal.Access"

enum
{
  ACTION_REQUEST_ACCESS,
  ACTION_REQUEST_STREAM_ACCESS,
  ACTION_SET_STREAM_GRANT,
  ACTION_HAS_STREAM_GRANT,
  SIGNAL_RESPONSE,
  LAST_SIGNAL
};

static guint signals[LAST_SIGNAL] = { 0 };

struct _WpMicPortalPlugin
{
  WpPlugin parent;
  WpPlugin *dbus;
  GHashTable *stream_grants;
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
      120000,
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
wp_mic_portal_plugin_init (WpMicPortalPlugin *self)
{
  self->stream_grants = g_hash_table_new (g_direct_hash, g_direct_equal);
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

  wp_object_update_features (WP_OBJECT (self), WP_PLUGIN_FEATURE_ENABLED, 0);
}

static void
wp_mic_portal_plugin_disable (WpPlugin *plugin)
{
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (plugin);
  g_clear_object (&self->dbus);
  if (self->stream_grants)
    g_hash_table_remove_all (self->stream_grants);
  wp_object_update_features (WP_OBJECT (self), 0, WP_PLUGIN_FEATURE_ENABLED);
}

static void
wp_mic_portal_plugin_finalize (GObject *object)
{
  WpMicPortalPlugin *self = WP_MIC_PORTAL_PLUGIN (object);
  g_clear_pointer (&self->stream_grants, g_hash_table_unref);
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

  signals[SIGNAL_RESPONSE] = g_signal_new (
      "response", G_TYPE_FROM_CLASS (klass),
      G_SIGNAL_RUN_LAST,
      0, NULL, NULL, NULL,
      G_TYPE_NONE, 2, G_TYPE_UINT, G_TYPE_BOOLEAN);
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
