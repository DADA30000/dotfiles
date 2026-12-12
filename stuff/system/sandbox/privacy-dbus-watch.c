#include <gio/gio.h>
#include <glib-unix.h>
#include <signal.h>
#include <stdio.h>
#include <string.h>

#define PRIVACY_BUS_NAME   "org.local.PrivacyControl"
#define PRIVACY_OBJ_PATH   "/org/local/PrivacyControl"
#define PRIVACY_IFACE_NAME "org.local.PrivacyControl"

typedef struct
{
  GMainLoop *loop;
  GDBusProxy *proxy;
  guint name_watch_id;
} WatchApp;

static void
emit_json_line (const gchar *json)
{
  if (!json || !*json)
    json = "{\"items\":[]}";
  printf ("%s\n", json);
  fflush (stdout);
}

static void
on_get_state_done (GObject *source, GAsyncResult *res, gpointer user_data)
{
  (void) user_data;
  g_autoptr (GError) error = NULL;
  g_autoptr (GVariant) reply = g_dbus_proxy_call_finish (G_DBUS_PROXY (source), res, &error);
  if (error) {
    if (!g_error_matches (error, G_IO_ERROR, G_IO_ERROR_CANCELLED))
      emit_json_line ("{\"items\":[]}");
    return;
  }
  if (reply) {
    const gchar *json = NULL;
    g_variant_get (reply, "(&s)", &json);
    emit_json_line (json);
  }
}

static void
fetch_state (WatchApp *app)
{
  if (!app->proxy)
    return;
  g_dbus_proxy_call (app->proxy,
      "GetState",
      NULL,
      G_DBUS_CALL_FLAGS_NONE,
      5000,
      NULL,
      on_get_state_done,
      app);
}

static void
on_signal (GDBusProxy *proxy,
    const gchar *sender_name,
    const gchar *signal_name,
    GVariant *parameters,
    gpointer user_data)
{
  (void) proxy;
  (void) sender_name;
  (void) user_data;
  if (g_strcmp0 (signal_name, "StateChanged") == 0 && parameters) {
    const gchar *json = NULL;
    g_variant_get (parameters, "(&s)", &json);
    emit_json_line (json);
  }
}

static void
on_name_appeared (GDBusConnection *conn,
    const gchar *name,
    const gchar *name_owner,
    gpointer user_data)
{
  (void) conn;
  (void) name;
  (void) name_owner;
  WatchApp *app = user_data;
  fetch_state (app);
}

static void
on_name_vanished (GDBusConnection *conn,
    const gchar *name,
    gpointer user_data)
{
  (void) conn;
  (void) name;
  (void) user_data;
  emit_json_line ("{\"items\":[]}");
}

static gboolean
on_unix_signal (gpointer user_data)
{
  WatchApp *app = user_data;
  if (app->loop)
    g_main_loop_quit (app->loop);
  return G_SOURCE_REMOVE;
}

static int
run_set_access (const gchar *category, const gchar *key, const gchar *action)
{
  g_autoptr (GError) error = NULL;
  g_autoptr (GDBusConnection) conn = g_bus_get_sync (G_BUS_TYPE_SESSION, NULL, &error);
  if (!conn) {
    fprintf (stderr, "privacy-dbus-watch: %s\n", error ? error->message : "bus failed");
    return 1;
  }

  g_autoptr (GVariant) reply = g_dbus_connection_call_sync (
      conn,
      PRIVACY_BUS_NAME,
      PRIVACY_OBJ_PATH,
      PRIVACY_IFACE_NAME,
      "SetAccess",
      g_variant_new ("(sss)", category, key, action),
      G_VARIANT_TYPE ("(b)"),
      G_DBUS_CALL_FLAGS_NONE,
      5000,
      NULL,
      &error);
  if (!reply) {
    fprintf (stderr, "privacy-dbus-watch: SetAccess failed: %s\n",
        error ? error->message : "unknown");
    return 1;
  }

  gboolean ok = FALSE;
  g_variant_get (reply, "(b)", &ok);
  return ok ? 0 : 1;
}

int
main (int argc, char **argv)
{
  if (argc == 5 && strcmp (argv[1], "--set") == 0)
    return run_set_access (argv[2], argv[3], argv[4]);

  WatchApp app = { 0 };
  g_autoptr (GError) error = NULL;

  app.loop = g_main_loop_new (NULL, FALSE);
  g_unix_signal_add (SIGTERM, on_unix_signal, &app);
  g_unix_signal_add (SIGINT, on_unix_signal, &app);

  app.proxy = g_dbus_proxy_new_for_bus_sync (
      G_BUS_TYPE_SESSION,
      G_DBUS_PROXY_FLAGS_DO_NOT_LOAD_PROPERTIES,
      NULL,
      PRIVACY_BUS_NAME,
      PRIVACY_OBJ_PATH,
      PRIVACY_IFACE_NAME,
      NULL,
      &error);
  if (!app.proxy) {
    fprintf (stderr, "privacy-dbus-watch: %s\n", error ? error->message : "proxy failed");
    emit_json_line ("{\"items\":[]}");
    g_main_loop_unref (app.loop);
    return 1;
  }

  g_signal_connect (app.proxy, "g-signal", G_CALLBACK (on_signal), &app);

  app.name_watch_id = g_bus_watch_name (
      G_BUS_TYPE_SESSION,
      PRIVACY_BUS_NAME,
      G_BUS_NAME_WATCHER_FLAGS_NONE,
      on_name_appeared,
      on_name_vanished,
      &app,
      NULL);

  g_main_loop_run (app.loop);

  if (app.name_watch_id)
    g_bus_unwatch_name (app.name_watch_id);
  g_clear_object (&app.proxy);
  g_clear_pointer (&app.loop, g_main_loop_unref);
  return 0;
}
