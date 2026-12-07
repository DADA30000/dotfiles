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
local jack_client_keys = {}
local stream_pending = {}
local stream_decisions = {}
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
local stream_output_owners = {}
local client_meta_cache = {}
local client_seen = {}

local function adjust_stream_output_owner (client_id, delta)
  if not client_id then
    return
  end
  local next_count = (stream_output_owners[client_id] or 0) + delta
  if next_count > 0 then
    stream_output_owners[client_id] = next_count
  else
    stream_output_owners[client_id] = nil
  end
end

local function record_node (node)
  local id = node["bound-id"]
  if not id then
    return
  end
  local prev = node_cache[id]
  if prev and prev.media_class == "Stream/Output/Audio" then
    adjust_stream_output_owner (prev.client_id, -1)
  end

  local client_id = tonumber (node.properties["client.id"])
  local mc = node.properties["media.class"]
  node_cache[id] = {
    client_id = client_id,
    media_class = mc,
    node_name = node.properties["node.name"],
  }
  if mc == "Stream/Output/Audio" then
    adjust_stream_output_owner (client_id, 1)
  end
end

local function unrecord_node (node)
  local id = node["bound-id"]
  if not id then
    return nil
  end
  local prev = node_cache[id]
  node_cache[id] = nil
  if prev and prev.media_class == "Stream/Output/Audio" then
    adjust_stream_output_owner (prev.client_id, -1)
  end
  return prev
end

local function record_client (client)
  local id = client["bound-id"]
  if not id then
    return
  end
  client_seen[id] = true
  client_meta_cache[id] = {
    parsed = sutils.parse_sandbox_access (client),
    app_id = client.properties["pipewire.access.portal.app_id"],
    instance_id = client.properties["pipewire.access.portal.instance_id"],
  }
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

local function get_client_meta (client_id)
  if not client_id then
    return nil
  end
  if client_seen[client_id] then
    return client_meta_cache[client_id]
  end
  local client = sutils.lookup_client (clients_om, client_id)
  if not client then
    return nil
  end
  record_client (client)
  return client_meta_cache[client_id]
end

local function is_restricted_client_id (client_id)
  if not client_id then
    return false
  end
  local meta = get_client_meta (client_id)
  if not meta then
    return true
  end
  return meta.parsed ~= nil
end

local function same_sandbox_ids (id_a, id_b)
  if not id_a or not id_b then
    return false
  end
  if id_a == id_b then
    return true
  end
  local ma = get_client_meta (id_a)
  local mb = get_client_meta (id_b)
  if not ma or not mb then
    return false
  end
  if ma.instance_id and ma.instance_id ~= "" and mb.instance_id and mb.instance_id ~= "" then
    return ma.instance_id == mb.instance_id
  end
  if ma.app_id and ma.app_id ~= "" and mb.app_id and mb.app_id ~= "" then
    return ma.app_id == mb.app_id
  end
  return false
end

local function client_allows_stream_audio (stream_mode, client_id)
  if stream_mode == "allow" then
    return true
  end
  if stream_mode == "portal" then
    return stream_decisions[client_id] == true
  end
  return false
end

local function client_has_stream_output (client_id)
  if stream_output_owners[client_id] then
    return true
  end
  local found = nodes_om:lookup {
    Constraint { "client.id", "=", tostring (client_id) },
    Constraint { "media.class", "=", "Stream/Output/Audio" },
  }
  if found then
    record_node (found)
    return true
  end
  return false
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
      local cid = client["bound-id"]
      local tid = target_client["bound-id"]
      if tid == cid then
        return Perm.ALL
      end
      if opts.stream_mode and opts.stream_mode ~= "off"
          and client_allows_stream_audio (opts.stream_mode, cid)
          and not same_sandbox_ids (cid, tid)
          and client_has_stream_output (tid) then
        return Perm.R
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
      if opts.stream_mode and opts.stream_mode ~= "off"
          and client_allows_stream_audio (opts.stream_mode, client_id)
          and out_info and out_info.media_class == "Stream/Output/Audio"
          and not same_sandbox_ids (client_id, out_info.client_id)
          and in_info
          and (in_info.media_class == "Audio/Sink" or in_info.media_class == "Audio/Duplex") then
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

      local mc = node.properties["media.class"]
      if mc == "Stream/Output/Audio"
          and opts.stream_mode and opts.stream_mode ~= "off"
          and client_allows_stream_audio (opts.stream_mode, client_id)
          and not same_sandbox_ids (client_id, owner_id) then
        return target_node_perm
      end

      if is_restricted_client_id (owner_id) then
        return Perm.NONE
      end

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

  if opts.stream_mode == "portal" then
    pm:connect ("client-properties-changed", function (_, c)
      if c:get_property ("pipewire.access.portal.stream_audio_requested") ~= "true" then
        return
      end
      local cid = c["bound-id"]
      if not cid or stream_decisions[cid] ~= nil or stream_pending[cid] then
        return
      end
      if not mic_portal then
        stream_decisions[cid] = false
        return
      end
      stream_pending[cid] = true
      local app_id, app_name = sutils.client_app_identity (c)
      local req_id = mic_portal:call ("request-stream-access", app_id, app_name)
      if not req_id or req_id == 0 then
        stream_pending[cid] = nil
        stream_decisions[cid] = false
        return
      end
      pending_reqs[req_id] = function (granted)
        stream_pending[cid] = nil
        if not sutils.lookup_client (clients_om, cid) then
          return
        end
        stream_decisions[cid] = granted
        mic_portal:call ("set-stream-grant", cid, granted)
        if granted then
          log:info (c, string.format (
              "Stream audio capture granted for '%s'", tostring (app_id)))
          pm:update_permissions ()
        else
          log:info (c, string.format (
              "Stream audio capture denied for '%s'", tostring (app_id)))
        end
      end
    end)
  end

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
  camera_portal = camera_portal_pm,
}
local stream_pms = {}

local function pm_key (is_jack, mic_eff, stream_mode)
  return (is_jack and "jack" or "native") .. ":" .. mic_eff .. ":" .. stream_mode
end

for _, is_jack in ipairs ({ false, true }) do
  local mic_list = is_jack and { "off", "allow" } or { "off", "portal", "allow" }
  for _, mic_eff in ipairs (mic_list) do
    for _, stream_mode in ipairs ({ "off", "portal", "allow" }) do
      local key = pm_key (is_jack, mic_eff, stream_mode)
      local pm = make_sandbox_pm {
        allow_link_factory = is_jack,
        allow_metadata = true,
        allow_sinks = true,
        allow_sources = (mic_eff ~= "off"),
        expose_ports = is_jack,
        expose_null_mic = (mic_eff ~= "allow"),
        stream_mode = stream_mode,
      }
      pms[key] = pm
      if stream_mode ~= "off" then
        table.insert (stream_pms, pm)
      end
    end
  end
end

local function refresh_all_pms ()
  for _, pm in pairs (pms) do
    pm:update_permissions ()
  end
end

local function refresh_stream_pms ()
  for _, pm in ipairs (stream_pms) do
    pm:update_permissions ()
  end
end

nodes_om:connect ("object-added", function (_, node)
  record_node (node)
  if node.properties["media.class"] == "Stream/Output/Audio" then
    refresh_stream_pms ()
  end
end)
nodes_om:connect ("object-removed", function (_, node)
  local prev = unrecord_node (node)
  if prev and prev.media_class == "Stream/Output/Audio" then
    refresh_stream_pms ()
  end
end)
clients_om:connect ("object-added", function (_, client)
  local id = client["bound-id"]
  local prev = id and client_meta_cache[id] and client_meta_cache[id].parsed and client_meta_cache[id].parsed.raw
  record_client (client)
  local curr = id and client_meta_cache[id] and client_meta_cache[id].parsed and client_meta_cache[id].parsed.raw
  if id and curr ~= prev then
    refresh_all_pms ()
  end
end)
local function is_jack_session_alive (key)
  if key:sub (1, 7) == "cgroup:" then
    if io and io.open then
      local rel = key:sub (8)
      if rel:sub (1, 1) ~= "/" then
        rel = "/" .. rel
      end
      local f = io.open ("/sys/fs/cgroup" .. rel .. "/cgroup.procs", "r")
      if f then
        f:close ()
        return true
      end
      return false
    end
    for _, active_key in pairs (jack_client_keys) do
      if active_key == key then
        return true
      end
    end
    return false
  end
  local pid = tonumber (key:match ("^pid:(%d+):"))
  if pid then
    return ProcUtils.get_proc_info (pid) ~= nil
  end
  return false
end

local function prune_stale_jack_decisions ()
  for key in pairs (jack_decisions) do
    if not jack_pending[key] and not is_jack_session_alive (key) then
      jack_decisions[key] = nil
    end
  end
end

clients_om:connect ("object-removed", function (_, client)
  local id = client["bound-id"]
  if id then
    client_meta_cache[id] = nil
    client_seen[id] = nil
    stream_decisions[id] = nil
    stream_pending[id] = nil
    jack_client_keys[id] = nil
    if mic_portal then
      mic_portal:call ("set-stream-grant", id, false)
    end
    prune_stale_jack_decisions ()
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

        local parsed = sutils.parse_sandbox_access (client)
        if not parsed then
          transition:advance ()
          return
        end

        if event:get_data ("effective-access") == nil then
          event:set_data ("effective-access", parsed.raw)
        end

        if parsed.stream == "allow" and mic_portal and client["bound-id"] then
          mic_portal:call ("set-stream-grant", client["bound-id"], true)
        end

        local is_jack = client:get_property ("client.api") == "jack"

        if not is_jack or parsed.mic ~= "portal" then
          event:set_data ("permission-manager", pms[pm_key (is_jack, parsed.mic, parsed.stream)])
          transition:advance ()
          return
        end

        -- Gate pw-jack clients with mic=portal before completing core sync so
        -- jack_get_ports() immediately reflects the user's AccessDialog decision.
        local key = jack_session_key (client)
        if key and client["bound-id"] then
          jack_client_keys[client["bound-id"]] = key
        end
        if key and jack_decisions[key] ~= nil then
          local granted = jack_decisions[key]
          local eff = granted and "allow" or "off"
          event:set_data ("permission-manager", pms[pm_key (true, eff, parsed.stream)])
          transition:advance ()
          return
        end

        if not mic_portal then
          if key then
            jack_decisions[key] = false
          end
          event:set_data ("permission-manager", pms[pm_key (true, "off", parsed.stream)])
          transition:advance ()
          return
        end

        local wait_entry = {
          client_id = client["bound-id"],
          event = event,
          transition = transition,
          stream_mode = parsed.stream,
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
          event:set_data ("permission-manager", pms[pm_key (true, "off", parsed.stream)])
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
          local eff = granted and "allow" or "off"
          for _, w in ipairs (waiters) do
            if sutils.lookup_client (clients_om, w.client_id) then
              w.event:set_data ("permission-manager", pms[pm_key (true, eff, w.stream_mode)])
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
