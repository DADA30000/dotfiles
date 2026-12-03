-- Strict default-deny whitelist PermissionManager and portal gating for
-- sandboxed PipeWire/PulseAudio/JACK clients and Camera portal connections.

local cutils = require ("common-utils")
local sutils = require ("sandbox-utils")
local log = Log.open_topic ("s-client")

local mic_portal = Plugin.find ("mic-portal")
local pps_plugin = Plugin.find ("portal-permissionstore")
local pending_reqs = {}
local jack_pending = {}
local jack_decisions = {}
local cached_camera_permissions = nil
local camera_permissions_loaded = false

if mic_portal then
  mic_portal:connect ("response", function (_, req_id, granted)
    local cb = pending_reqs[req_id]
    pending_reqs[req_id] = nil
    if cb then
      cb (granted)
    end
  end)
end

local nodes_om = ObjectManager { Interest { type = "node" } }
local clients_om = ObjectManager { Interest { type = "client" } }

local node_cache = {}
local client_access_cache = {}
local client_seen = {}

local function record_node (node)
  local id = node["bound-id"]
  if not id then
    return
  end
  node_cache[id] = {
    client_id = tonumber (node.properties["client.id"]),
    media_class = node.properties["media.class"],
    node_name = node.properties["node.name"],
  }
end

local function record_client (client)
  local id = client["bound-id"]
  if not id then
    return
  end
  client_seen[id] = true
  client_access_cache[id] = sutils.resolve_sandbox_access (client)
end

local function get_node_info (node_id_val)
  local id = tonumber (node_id_val)
  if not id then
    return nil
  end
  local cached = node_cache[id]
  if cached then
    return cached
  end
  local node = nodes_om:lookup {
    Constraint { "bound-id", "=", id, type = "gobject" },
  }
  if node then
    record_node (node)
    return node_cache[id]
  end
  return nil
end

local function is_restricted_client_id (client_id)
  if not client_id then
    return false
  end
  if client_seen[client_id] then
    return client_access_cache[client_id] ~= nil
  end
  local client = sutils.lookup_client (clients_om, client_id)
  if not client then
    return true
  end
  record_client (client)
  return client_access_cache[client_id] ~= nil
end

local function get_camera_permissions ()
  if not camera_permissions_loaded and pps_plugin then
    cached_camera_permissions = pps_plugin:call ("lookup", "devices", "camera")
    camera_permissions_loaded = true
  end
  return cached_camera_permissions
end

local function has_camera_permission (permissions, app_id)
  if not permissions or not app_id or app_id == "" then
    return false
  end
  for key, values in pairs (permissions) do
    if key == app_id then
      for _, v in pairs (values) do
        if v == "yes" then
          return true
        end
      end
    end
  end
  return false
end

local function add_common_own_rules (pm, opts)
  pm:set_default_permissions (Perm.NONE)
  pm:set_core_permissions (Perm.RX)

  pm:add_interest_match_simple (Perm.R,
    Interest {
      type = "factory",
      Constraint { "factory.name", "=", "client-node" },
    }
  )

  if opts.allow_link_factory then
    pm:add_interest_match_simple (Perm.R,
      Interest {
        type = "factory",
        Constraint { "factory.name", "=", "link-factory" },
      }
    )
  end

  if opts.allow_metadata then
    pm:add_interest_match_simple (Perm.R,
      Interest {
        type = "metadata",
        Constraint { "metadata.name", "c", "default", "settings" },
      }
    )
  end

  pm:add_interest_match (
    function (_, client, target_client)
      if target_client["bound-id"] == client["bound-id"] then
        return Perm.ALL
      end
      return Perm.NONE
    end,
    Interest { type = "client" }
  )

  pm:add_interest_match (
    function (_, client, link)
      local client_id = client["bound-id"]
      if tonumber (link.properties["client.id"]) == client_id then
        return Perm.ALL
      end
      local out_info = get_node_info (link.properties["link.output.node"])
      local in_info = get_node_info (link.properties["link.input.node"])
      if (out_info and out_info.client_id == client_id)
          or (in_info and in_info.client_id == client_id) then
        return Perm.RX
      end
      return Perm.NONE
    end,
    Interest { type = "link" }
  )
end

local function make_sandbox_pm (opts)
  local pm = PermissionManager ()
  add_common_own_rules (pm, opts)

  local own_node_perm = opts.allow_link_factory and Perm.RWXML or Perm.ALL
  local target_node_perm = opts.allow_link_factory and (Perm.RX | Perm.L) or Perm.RX

  pm:add_interest_match (
    function (_, client, node)
      local client_id = client["bound-id"]
      local owner_id = tonumber (node.properties["client.id"])
      if owner_id == client_id then
        return own_node_perm
      end
      if is_restricted_client_id (owner_id) then
        return Perm.NONE
      end

      local mc = node.properties["media.class"]
      local nname = node.properties["node.name"]

      if mc == "Audio/Sink" and opts.allow_sinks then
        return target_node_perm
      end
      if nname == "sandbox-null-mic" and opts.expose_null_mic then
        return target_node_perm
      end
      if opts.allow_sources then
        if mc == "Audio/Source"
            or (mc == "Audio/Source/Virtual" and nname ~= "sandbox-null-mic")
            or mc == "Audio/Duplex" then
          return target_node_perm
        end
      end
      return Perm.NONE
    end,
    Interest { type = "node" }
  )

  pm:add_interest_match (
    function (_, client, port)
      local parent = get_node_info (port.properties["node.id"])
      if not parent then
        return Perm.NONE
      end

      if parent.client_id == client["bound-id"] then
        return Perm.ALL
      end
      if not opts.expose_ports or is_restricted_client_id (parent.client_id) then
        return Perm.NONE
      end

      local mc = parent.media_class
      local nname = parent.node_name
      local dir = port.properties["port.direction"]
      local is_mon = cutils.parseBool (port.properties["port.monitor"])

      if mc == "Audio/Sink" and opts.allow_sinks then
        return (dir == "in" and not is_mon) and Perm.RX or Perm.NONE
      end
      if nname == "sandbox-null-mic" and opts.expose_null_mic then
        return (dir == "out") and Perm.RX or Perm.NONE
      end
      if opts.allow_sources then
        if mc == "Audio/Source" and dir == "out" and not is_mon then
          return Perm.RX
        end
        if mc == "Audio/Source/Virtual" and nname ~= "sandbox-null-mic" and dir == "out" then
          return Perm.RX
        end
        if mc == "Audio/Duplex" and not is_mon and (dir == "in" or dir == "out") then
          return Perm.RX
        end
      end
      return Perm.NONE
    end,
    Interest { type = "port" }
  )

  return pm
end

local camera_portal_pm = PermissionManager ()
add_common_own_rules (camera_portal_pm, {
  allow_link_factory = false,
  allow_metadata = false,
})

camera_portal_pm:add_interest_match (
  function (_, client, node)
    if tonumber (node.properties["client.id"]) == client["bound-id"] then
      return Perm.ALL
    end
    if node.properties["media.class"] == "Video/Source"
        and node.properties["media.role"] == "Camera" then
      local app_id = client:get_property ("pipewire.access.portal.app_id")
      if has_camera_permission (get_camera_permissions (), app_id) then
        return Perm.ALL
      end
    end
    return Perm.NONE
  end,
  Interest { type = "node" }
)

camera_portal_pm:add_interest_match (
  function (_, client, port)
    local parent = get_node_info (port.properties["node.id"])
    if parent and parent.client_id == client["bound-id"] then
      return Perm.ALL
    end
    return Perm.NONE
  end,
  Interest { type = "port" }
)

camera_portal_pm:connect ("client-properties-changed", function (_, c)
  if c:get_property ("pipewire.access.portal.gated") == "true" then
    c:update_permissions { [0] = Perm.RX }
    log:info (c, string.format (
        "Ungated camera portal client '%s'",
        tostring (c:get_property ("application.name"))))
  end
end)

if pps_plugin then
  pps_plugin:connect ("changed", function (_, tbl, id, _, permissions)
    if tbl == "devices" and id == "camera" then
      cached_camera_permissions = permissions
      camera_permissions_loaded = true
      camera_portal_pm:update_permissions ()
    end
  end)
end

local pms = {
  native_nomic = make_sandbox_pm {
    allow_link_factory = false,
    allow_metadata = true,
    allow_sinks = true,
    allow_sources = false,
    expose_ports = false,
    expose_null_mic = true,
  },
  native_mic_portal = make_sandbox_pm {
    allow_link_factory = false,
    allow_metadata = true,
    allow_sinks = true,
    allow_sources = true,
    expose_ports = false,
    expose_null_mic = true,
  },
  native_allow = make_sandbox_pm {
    allow_link_factory = false,
    allow_metadata = true,
    allow_sinks = true,
    allow_sources = true,
    expose_ports = false,
    expose_null_mic = false,
  },
  jack_nomic = make_sandbox_pm {
    allow_link_factory = true,
    allow_metadata = true,
    allow_sinks = true,
    allow_sources = false,
    expose_ports = true,
    expose_null_mic = true,
  },
  jack_allow = make_sandbox_pm {
    allow_link_factory = true,
    allow_metadata = true,
    allow_sinks = true,
    allow_sources = true,
    expose_ports = true,
    expose_null_mic = false,
  },
  camera_portal = camera_portal_pm,
}

local function refresh_all_pms ()
  for _, pm in pairs (pms) do
    pm:update_permissions ()
  end
end

nodes_om:connect ("object-added", function (_, node)
  record_node (node)
end)
nodes_om:connect ("object-removed", function (_, node)
  local id = node["bound-id"]
  if id then
    node_cache[id] = nil
  end
end)
clients_om:connect ("object-added", function (_, client)
  local id = client["bound-id"]
  local prev = id and client_access_cache[id]
  record_client (client)
  if id and client_access_cache[id] ~= prev then
    refresh_all_pms ()
  end
end)
clients_om:connect ("object-removed", function (_, client)
  local id = client["bound-id"]
  if id then
    client_access_cache[id] = nil
    client_seen[id] = nil
  end
end)

nodes_om:connect ("installed", function ()
  for node in nodes_om:iterate () do
    record_node (node)
  end
  refresh_all_pms ()
end)
clients_om:connect ("installed", function ()
  for client in clients_om:iterate () do
    record_client (client)
  end
  refresh_all_pms ()
end)

clients_om:activate ()
nodes_om:activate ()

for pm_name, pm in pairs (pms) do
  pm:activate (Features.ALL, function (_, e)
    if e then
      log:warning (string.format (
          "failed to activate '%s' sandbox permission manager: %s",
          pm_name, tostring (e)))
    end
  end)
end

local function jack_session_key (client)
  local pid = tonumber (client.properties["pipewire.sec.pid"])
  if not pid then
    return nil
  end
  local pinfo = ProcUtils.get_proc_info (pid)
  local cgroup = pinfo and pinfo:get_cgroup () or ""
  if cgroup ~= "" and cgroup:match ("%.scope/inside$") then
    return "cgroup:" .. cgroup
  end
  return "pid:" .. tostring (pid) .. ":" .. cgroup
end

AsyncEventHook {
  name = "client/find-sandbox-access",
  after = "client/find-config-access",
  before = {
    "client/find-flatpak-access",
    "client/find-snap-access",
    "client/find-portal-access",
    "client/find-default-access",
    "client/apply-access",
  },
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-access" },
    },
  },
  steps = {
    start = {
      next = "none",
      execute = function (event, transition)
        local client = event:get_subject ()

        if event:get_data ("permission-manager") ~= nil
            or event:get_data ("default-permissions") ~= nil then
          transition:advance ()
          return
        end

        if client:get_property ("pipewire.access") == "portal" then
          local is_portal = client:get_property ("pipewire.access.portal.is_portal")
          if is_portal ~= "yes" and is_portal ~= "true" then
            local roles = client:get_property ("pipewire.access.portal.media_roles") or ""
            if roles:match ("%f[%w]Camera%f[%W]") and pps_plugin ~= nil then
              event:set_data ("permission-manager", pms.camera_portal)
              transition:advance ()
              return
            end
          end
        end

        local access = sutils.resolve_sandbox_access (client)
        if not access then
          transition:advance ()
          return
        end

        if event:get_data ("effective-access") == nil then
          event:set_data ("effective-access", access)
        end

        local is_jack = client:get_property ("client.api") == "jack"

        if access == "restricted-nomic" then
          event:set_data ("permission-manager", is_jack and pms.jack_nomic or pms.native_nomic)
          transition:advance ()
          return
        elseif access == "restricted" then
          event:set_data ("permission-manager", is_jack and pms.jack_allow or pms.native_allow)
          transition:advance ()
          return
        end

        -- access == "restricted-mic-portal"
        if not is_jack then
          event:set_data ("permission-manager", pms.native_mic_portal)
          transition:advance ()
          return
        end

        -- Gate pw-jack clients before completing core sync so jack_get_ports()
        -- immediately reflects the user's AccessDialog decision.
        local key = jack_session_key (client)
        if key and jack_decisions[key] ~= nil then
          local granted = jack_decisions[key]
          event:set_data ("permission-manager", granted and pms.jack_allow or pms.jack_nomic)
          transition:advance ()
          return
        end

        if not mic_portal then
          if key then
            jack_decisions[key] = false
          end
          event:set_data ("permission-manager", pms.jack_nomic)
          transition:advance ()
          return
        end

        local wait_entry = {
          client_id = client["bound-id"],
          event = event,
          transition = transition,
        }
        if key and jack_pending[key] then
          table.insert (jack_pending[key], wait_entry)
          return
        end

        local app_id, app_name = sutils.client_app_identity (client)
        local req_id = mic_portal:call ("request-access", app_id, app_name)
        if not req_id or req_id == 0 then
          if key then
            jack_decisions[key] = false
          end
          event:set_data ("permission-manager", pms.jack_nomic)
          transition:advance ()
          return
        end

        local waiters = { wait_entry }
        if key then
          jack_pending[key] = waiters
        end

        pending_reqs[req_id] = function (granted)
          if key then
            jack_pending[key] = nil
            jack_decisions[key] = granted
          end
          local pm = granted and pms.jack_allow or pms.jack_nomic
          for _, w in ipairs (waiters) do
            if sutils.lookup_client (clients_om, w.client_id) then
              w.event:set_data ("permission-manager", pm)
              w.transition:advance ()
            else
              w.transition:return_error ("client disconnected during mic-portal prompt")
            end
          end
        end
      end,
    },
  },
}:register ()

-- Prevent sandboxed clients from registering spoofed device nodes (e.g.
-- media.class = "Audio/Sink" or "Audio/Source" or "Video/*").
SimpleEventHook {
  name = "node/reject-sandbox-device-spoof",
  before = "node/create-item",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "node-added" },
    },
  },
  execute = function (event)
    local node = event:get_subject ()
    local mc = node.properties["media.class"]
    if not mc or mc:match ("^Stream/") then
      return
    end

    local client_id = node.properties["client.id"]
    if not client_id then
      return
    end

    local source = event:get_source ()
    local c_om = source:call ("get-object-manager", "client")
    local client = sutils.lookup_client (c_om, client_id)
    if client and sutils.resolve_sandbox_access (client) ~= nil then
      log:warning (node, string.format (
          "Destroying spoofed non-stream node '%s' (%s) from sandboxed client",
          tostring (node.properties["node.name"]), tostring (mc)))
      node:request_destroy ()
      event:stop_processing ()
    end
  end,
}:register ()
