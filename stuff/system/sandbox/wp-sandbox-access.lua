-- Strict default-deny whitelist PermissionManager, portal gating, and live
-- privacy state/control for PipeWire/PulseAudio/JACK and Camera/Screenshare.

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
local links_om = ObjectManager { Interest { type = "link" } }

local node_cache = {}
local stream_output_owners = {}
local jack_sink_owners = {}
local jack_source_owners = {}
local client_meta_cache = {}
local client_seen = {}
local remembered_stream_audio = {}
local remembered_video_cat = {}
local prev_camera_apps = {}
local prev_video_clients = {}
local publish_idle_id = nil
local schedule_publish

local function adjust_owner_count (tbl, client_id, delta)
  if not client_id then
    return
  end
  local next_count = (tbl[client_id] or 0) + delta
  if next_count > 0 then
    tbl[client_id] = next_count
  else
    tbl[client_id] = nil
  end
end

local function is_jack_sink_node (mc)
  return mc == "Audio/Sink"
end

local function is_jack_source_node (mc, nname)
  return mc == "Audio/Source"
      or (mc == "Audio/Source/Virtual" and nname ~= "sandbox-null-mic")
      or mc == "Audio/Duplex"
end

local function record_node (node)
  local id = node["bound-id"]
  if not id then
    return
  end
  local prev = node_cache[id]
  if prev then
    if prev.media_class == "Stream/Output/Audio" then
      adjust_owner_count (stream_output_owners, prev.client_id, -1)
    end
    if is_jack_sink_node (prev.media_class) then
      adjust_owner_count (jack_sink_owners, prev.client_id, -1)
    end
    if is_jack_source_node (prev.media_class, prev.node_name) then
      adjust_owner_count (jack_source_owners, prev.client_id, -1)
    end
  end

  local client_id = tonumber (node.properties["client.id"])
  local mc = node.properties["media.class"]
  local nname = node.properties["node.name"]
  node_cache[id] = {
    client_id = client_id,
    media_class = mc,
    node_name = nname,
    node_desc = node.properties["node.description"] or node.properties["node.nick"],
    media_name = node.properties["media.name"],
    media_role = node.properties["media.role"],
  }
  if mc == "Stream/Output/Audio" then
    adjust_owner_count (stream_output_owners, client_id, 1)
  end
  if is_jack_sink_node (mc) then
    adjust_owner_count (jack_sink_owners, client_id, 1)
  end
  if is_jack_source_node (mc, nname) then
    adjust_owner_count (jack_source_owners, client_id, 1)
  end
end

local function unrecord_node (node)
  local id = node["bound-id"]
  if not id then
    return nil
  end
  local prev = node_cache[id]
  node_cache[id] = nil
  remembered_stream_audio[id] = nil
  remembered_video_cat[id] = nil
  if prev then
    if prev.media_class == "Stream/Output/Audio" then
      adjust_owner_count (stream_output_owners, prev.client_id, -1)
    end
    if is_jack_sink_node (prev.media_class) then
      adjust_owner_count (jack_sink_owners, prev.client_id, -1)
    end
    if is_jack_source_node (prev.media_class, prev.node_name) then
      adjust_owner_count (jack_source_owners, prev.client_id, -1)
    end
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

local function get_override (category, client_id)
  if not mic_portal or not client_id then
    return -1
  end
  local ovr = mic_portal:call ("get-override", category, client_id)
  return ovr ~= nil and ovr or -1
end

local function client_allows_stream_audio (stream_mode, client_id)
  if stream_decisions[client_id] ~= nil then
    return stream_decisions[client_id] == true
  end
  return stream_mode == "allow"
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

local function client_has_jack_target (client_id, opts)
  if opts.allow_sinks and jack_sink_owners[client_id] then
    return true
  end
  if opts.allow_sources and jack_source_owners[client_id] then
    return true
  end
  for node in nodes_om:iterate {
    Constraint { "client.id", "=", tostring (client_id) },
  } do
    record_node (node)
    local mc = node.properties["media.class"]
    local nname = node.properties["node.name"]
    if (opts.allow_sinks and is_jack_sink_node (mc))
        or (opts.allow_sources and is_jack_source_node (mc, nname)) then
      return true
    end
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
      if opts.allow_link_factory
          and not is_restricted_client_id (tid)
          and client_has_jack_target (tid, opts) then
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

  pm:connect ("client-properties-changed", function (_, c)
    if c:get_property ("pipewire.access.portal.stream_audio_requested") ~= "true" then
      return
    end
    local cid = c["bound-id"]
    if not cid then
      return
    end
    if opts.stream_mode ~= "portal" then
      if schedule_publish then
        schedule_publish ()
      end
      return
    end
    if stream_decisions[cid] ~= nil or stream_pending[cid] then
      if schedule_publish then
        schedule_publish ()
      end
      return
    end
    if not mic_portal then
      stream_decisions[cid] = false
      if schedule_publish then
        schedule_publish ()
      end
      return
    end
    stream_pending[cid] = true
    local app_id, app_name = sutils.client_app_identity (c)
    local req_id = mic_portal:call ("request-stream-access", app_id, app_name)
    if not req_id or req_id == 0 then
      stream_pending[cid] = nil
      stream_decisions[cid] = false
      if schedule_publish then
        schedule_publish ()
      end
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
      if schedule_publish then
        schedule_publish ()
      end
    end
  end)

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
      local cid = client["bound-id"]
      local ovr = get_override ("camera", cid)
      if ovr == 0 then
        return Perm.NONE
      end
      if ovr == 1 then
        return Perm.ALL
      end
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
local jack_pms = {}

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
      if is_jack then
        table.insert (jack_pms, pm)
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

local function refresh_jack_pms ()
  for _, pm in ipairs (jack_pms) do
    pm:update_permissions ()
  end
end

local function json_escape (str)
  local s = tostring (str or "")
  s = s:gsub ("\\", "\\\\")
       :gsub ('"', '\\"')
       :gsub ("\b", "\\b")
       :gsub ("\f", "\\f")
       :gsub ("\n", "\\n")
       :gsub ("\r", "\\r")
       :gsub ("\t", "\\t")
       :gsub ("[%z\1-\31]", function (c)
         return string.format ("\\u%04x", string.byte (c))
       end)
  return '"' .. s .. '"'
end

local function clean_app_label (raw, app_id)
  if raw and raw ~= "" then
    local stripped = raw:match ("^%.(.+)%-wrapped$")
    if stripped and stripped ~= "" then
      return stripped
    end
    if raw ~= "xdg-dbus-proxy" and raw ~= "bwrap" then
      return raw
    end
  end
  if app_id and app_id ~= "" then
    local tail = app_id:match ("%.([^%.]+)$")
    return (tail and tail ~= "") and tail or app_id
  end
  return "Application"
end

local function client_display_info (client)
  if not client then
    return "", "Application", nil
  end
  local app_id = client.properties["pipewire.access.portal.app_id"] or ""
  local raw_name = client.properties["application.name"]
      or client.properties["application.process.binary"]
      or client.properties["client.name"]
  local app_name = clean_app_label (raw_name, app_id)
  local sec_pid = tonumber (client.properties["pipewire.sec.pid"]
      or client.properties["pipewire.access.portal.peer_pid"]
      or client.properties["application.process.id"])
  return app_id, app_name, sec_pid
end

local function is_ignored_capture_node (node)
  local p = node.properties
  if p["node.link-group"] or cutils.parseBool (p["node.passive"]) then
    return true
  end
  local nname = p["node.name"] or ""
  if nname:match ("^ee_") then
    return true
  end
  return false
end

local function is_generic_client_name (name)
  if not name or name == "" then
    return true
  end
  return name == "WEBRTC VoiceEngine"
      or name == "Chromium"
      or name == "PipeWire"
      or name == "xdg-dbus-proxy"
      or name == "bwrap"
      or name == "Application"
end

local function is_screenshare_source (info)
  if not info then
    return false
  end
  return sutils.is_screenshare_video_source {
    ["media.class"] = info.media_class,
    ["media.role"] = info.media_role,
    ["media.name"] = info.media_name,
    ["node.name"] = info.node_name,
  }
end

local function format_video_source_detail (info, cat)
  if not info then
    return cat == "screenshare" and "Screen Cast" or "Camera"
  end
  if cat == "screenshare" then
    local desc = info.node_desc or ""
    if desc ~= "" and not desc:lower ():match ("xdg%-desktop%-portal") then
      return clean_app_label (desc, "")
    end
    local nname = info.node_name or ""
    if nname == "" or nname:lower ():match ("xdg%-desktop%-portal")
        or nname:lower ():match ("^xdph%-") or nname:lower ():match ("^xdpw%-") then
      return "Screen Cast"
    end
    return clean_app_label (nname, "")
  end
  return info.node_desc or info.node_name or "Camera"
end

local function publish_privacy_state ()
  if not mic_portal then
    return
  end

  local shim_cams = {}
  local raw_shim = mic_portal:call ("get-shim-cameras")
  if raw_shim and raw_shim ~= "" and Json and Json.Raw then
    local ok, parsed = pcall (function ()
      return Json.Raw (raw_shim):parse (2)
    end)
    if ok and type (parsed) == "table" then
      shim_cams = parsed
    end
  end

  local shim_pids = {}
  local shim_app_ids = {}
  local current_camera_apps = {}
  local current_video_clients = {}
  local client_by_pid = {}
  local client_by_appid = {}
  for client in clients_om:iterate () do
    local app_id, app_name, sec_pid = client_display_info (client)
    local is_portal = (client:get_property ("pipewire.access") == "portal")
    local generic = is_generic_client_name (app_name)
    if sec_pid and sec_pid > 0 and not generic then
      client_by_pid[sec_pid] = app_name
    end
    if app_id ~= "" and not generic then
      if is_portal or not client_by_appid[app_id] then
        client_by_appid[app_id] = app_name
      end
    end
  end

  local items = {}
  local counts = {
    camera = { active = 0, revoked = 0 },
    microphone = { active = 0, revoked = 0 },
    stream_audio = { active = 0, revoked = 0 },
    screenshare = { active = 0, revoked = 0 },
  }

  for _, e in ipairs (shim_cams) do
    if type (e) == "table" and e.streaming then
      local pid = tonumber (e.pid) or 0
      if pid > 0 then
        shim_pids[pid] = true
      end
      local app_id = tostring (e.app_id or "")
      if app_id ~= "" then
        shim_app_ids[app_id] = true
        current_camera_apps[app_id] = true
      end
      local raw_shim_name = tostring (e.app_name or "")
      local app_name = (app_id ~= "" and client_by_appid[app_id])
          or (pid > 0 and client_by_pid[pid])
          or (not is_generic_client_name (raw_shim_name) and clean_app_label (raw_shim_name, app_id))
          or clean_app_label ("", app_id)
      local dummy = (e.dummy == true)
      local status = dummy and "revoked" or "active"
      counts.camera[status] = counts.camera[status] + 1
      table.insert (items, {
        category = "camera",
        key = "shim:" .. tostring (pid) .. ":" .. tostring (e.dev_path or ""),
        app_id = app_id,
        app_name = app_name,
        detail = tostring (e.card_name or "Camera"),
        status = status,
        dummy = dummy,
        can_revoke = not dummy,
        can_grant = dummy,
      })
    end
  end

  local links_by_in_node = {}
  for link in links_om:iterate () do
    local in_id = tonumber (link.properties["link.input.node"])
    local out_id = tonumber (link.properties["link.output.node"])
    if in_id and out_id then
      links_by_in_node[in_id] = links_by_in_node[in_id] or {}
      table.insert (links_by_in_node[in_id], out_id)
    end
  end

  local grouped_pw = {}

  local function upsert_pw_item (cat, cid, app_id, app_name, detail, status, dummy, can_revoke, can_grant)
    local gkey = cat .. "|pw:" .. tostring (cid)
    local cur = grouped_pw[gkey]
    if not cur then
      grouped_pw[gkey] = {
        category = cat,
        key = "pw:" .. tostring (cid),
        app_id = app_id,
        app_name = app_name,
        detail = detail,
        status = status,
        dummy = dummy,
        can_revoke = can_revoke,
        can_grant = can_grant,
      }
      return
    end
    if status == "active" then
      cur.status = "active"
      cur.dummy = false
      cur.can_revoke = true
      cur.can_grant = false
      if detail and detail ~= "" then
        cur.detail = detail
      end
    end
  end

  for node in nodes_om:iterate () do
    local node_id = node["bound-id"]
    local mc = node.properties["media.class"]
    if node_id and not is_ignored_capture_node (node)
        and (mc == "Stream/Input/Audio" or mc == "Stream/Input/Video") then
      local cid = tonumber (node.properties["client.id"])
      local client = cid and sutils.lookup_client (clients_om, cid)
      if cid and client then
        local app_id, app_name, sec_pid = client_display_info (client)
        local parsed = sutils.parse_sandbox_access (client)
        local in_links = links_by_in_node[node_id] or {}

        if mc == "Stream/Input/Audio" then
          local linked_null = false
          local linked_real = false
          local linked_stream_audio = false
          local detail = ""

          for _, out_id in ipairs (in_links) do
            local out_info = get_node_info (out_id)
            if out_info then
              if out_info.node_name == "sandbox-null-mic" then
                linked_null = true
              elseif out_info.media_class == "Stream/Output/Audio"
                  or out_info.media_class == "Audio/Sink" then
                linked_stream_audio = true
                linked_real = true
                detail = out_info.node_desc or out_info.node_name or ""
              else
                linked_real = true
                detail = out_info.node_desc or out_info.node_name or ""
              end
            end
          end

          local target_obj = node.properties["target.object"]
          local target_info = target_obj and get_node_info (target_obj)
          local target_is_stream = target_info and (
              target_info.media_class == "Stream/Output/Audio"
              or target_info.media_class == "Audio/Sink")

          local is_stream = cutils.parseBool (node.properties["stream.capture.sink"])
              or linked_stream_audio
              or target_is_stream
              or (remembered_stream_audio[node_id] == true)
          if is_stream then
            remembered_stream_audio[node_id] = true
          end

          local cat = is_stream and "stream_audio" or "microphone"

          if linked_real then
            upsert_pw_item (cat, cid, app_id, app_name, detail, "active", false, true, false)
          elseif linked_null then
            local policy_off = parsed and ((is_stream and parsed.stream == "off")
                or (not is_stream and parsed.mic == "off"))
            upsert_pw_item (cat, cid, app_id, app_name, "Silent (Dummy)", "revoked", true, false, not policy_off)
          end
        else
          -- Stream/Input/Video
          local linked_real = false
          local cat = remembered_video_cat[node_id]
          local detail = ""

          for _, out_id in ipairs (in_links) do
            local out_info = get_node_info (out_id)
            if out_info then
              linked_real = true
              if is_screenshare_source (out_info) then
                cat = "screenshare"
              else
                cat = "camera"
              end
              detail = format_video_source_detail (out_info, cat)
            end
          end

          if not cat then
            local target_obj = node.properties["target.object"]
            local target_info = target_obj and get_node_info (target_obj)
            if target_info then
              if is_screenshare_source (target_info) then
                cat = "screenshare"
              else
                cat = "camera"
              end
              detail = format_video_source_detail (target_info, cat)
            elseif client:get_property ("pipewire.access") == "portal" then
              local roles = client:get_property ("pipewire.access.portal.media_roles") or ""
              if roles:match ("%f[%w]Camera%f[%W]") then
                cat = "camera"
              else
                cat = "screenshare"
              end
            end
          end

          if cat then
            remembered_video_cat[node_id] = cat
            if cat == "camera" and app_id ~= "" then
              current_camera_apps[app_id] = true
            end
            current_video_clients[cat .. ":" .. tostring (cid)] = true

            local is_shim_dup = (cat == "camera") and (
                (sec_pid and shim_pids[sec_pid])
                or (app_id ~= "" and shim_app_ids[app_id]))

            if not is_shim_dup then
              local ovr = get_override (cat, cid)
              if linked_real then
                upsert_pw_item (cat, cid, app_id, app_name, detail, "active", false, true, false)
              elseif ovr == 0 then
                upsert_pw_item (cat, cid, app_id, app_name, "Disconnected", "revoked", false, false, true)
              end
            end
          end
        end
      end
    end
  end

  -- Surface sandboxed clients actively requesting/monitoring app audio
  -- (e.g. Discord's discord_capture client) even when no other app is currently
  -- playing audio or when PermissionManager hides sink-inputs after denial.
  for client in clients_om:iterate () do
    local cid = client["bound-id"]
    if cid and not grouped_pw["stream_audio|pw:" .. tostring (cid)]
        and not stream_pending[cid]
        and client:get_property ("pipewire.access.portal.stream_audio_requested") == "true" then
      local parsed = sutils.parse_sandbox_access (client)
      if parsed then
        local app_id, app_name = client_display_info (client)
        local allowed = client_allows_stream_audio (parsed.stream, cid)
        if allowed then
          upsert_pw_item ("stream_audio", cid, app_id, app_name, "Application Audio", "active", false, true, false)
        else
          upsert_pw_item ("stream_audio", cid, app_id, app_name, "Application Audio", "revoked", false, false, parsed.stream ~= "off")
        end
      end
    end
  end

  -- Ephemeral cleanup: wipe PermissionStore devices/camera entry as soon as an
  -- app stops all camera streams, and clear per-video-stream overrides when the
  -- video node disappears so permissions never outlive the active usage.
  for app_id in pairs (prev_camera_apps) do
    if not current_camera_apps[app_id] then
      mic_portal:call ("set-camera-permission", app_id, "", 0, false)
    end
  end
  prev_camera_apps = current_camera_apps

  for vkey in pairs (prev_video_clients) do
    if not current_video_clients[vkey] then
      local vcat, vcid = vkey:match ("^([^:]+):(%d+)$")
      if vcat and vcid then
        local num_cid = tonumber (vcid)
        mic_portal:call ("set-override", vcat, num_cid, -1)
        if vcat == "screenshare" then
          mic_portal:call ("clear-screenshare-repick", num_cid)
        end
      end
    end
  end
  prev_video_clients = current_video_clients

  for _, item in pairs (grouped_pw) do
    counts[item.category][item.status] = counts[item.category][item.status] + 1
    table.insert (items, item)
  end

  local cat_order = {
    camera = 1,
    microphone = 2,
    stream_audio = 3,
    screenshare = 4,
  }
  table.sort (items, function (a, b)
    local oa = cat_order[a.category] or 9
    local ob = cat_order[b.category] or 9
    if oa ~= ob then
      return oa < ob
    end
    if a.status ~= b.status then
      return a.status == "active"
    end
    if a.app_name ~= b.app_name then
      return a.app_name < b.app_name
    end
    return a.key < b.key
  end)

  local parts = {
    '{"counts":{"camera":{"active":', tostring (counts.camera.active),
    ',"revoked":', tostring (counts.camera.revoked),
    '},"microphone":{"active":', tostring (counts.microphone.active),
    ',"revoked":', tostring (counts.microphone.revoked),
    '},"stream_audio":{"active":', tostring (counts.stream_audio.active),
    ',"revoked":', tostring (counts.stream_audio.revoked),
    '},"screenshare":{"active":', tostring (counts.screenshare.active),
    ',"revoked":', tostring (counts.screenshare.revoked),
    '}},"items":[',
  }
  for idx, item in ipairs (items) do
    if idx > 1 then
      table.insert (parts, ",")
    end
    table.insert (parts, '{"category":' .. json_escape (item.category))
    table.insert (parts, ',"key":' .. json_escape (item.key))
    table.insert (parts, ',"app_id":' .. json_escape (item.app_id))
    table.insert (parts, ',"app_name":' .. json_escape (item.app_name))
    table.insert (parts, ',"detail":' .. json_escape (item.detail))
    table.insert (parts, ',"status":' .. json_escape (item.status))
    table.insert (parts, ',"dummy":' .. (item.dummy and "true" or "false"))
    table.insert (parts, ',"can_revoke":' .. (item.can_revoke and "true" or "false"))
    table.insert (parts, ',"can_grant":' .. (item.can_grant and "true" or "false"))
    table.insert (parts, ',"can_repick":' .. (item.category == "screenshare" and "true" or "false") .. "}")
  end
  table.insert (parts, "]}")

  mic_portal:call ("publish-privacy-state", table.concat (parts))
end

schedule_publish = function ()
  if publish_idle_id ~= nil then
    return
  end
  publish_idle_id = Core.idle_add (function ()
    publish_idle_id = nil
    publish_privacy_state ()
    return false
  end)
end

if mic_portal then
  mic_portal:connect ("shim-cameras-changed", function ()
    schedule_publish ()
  end)

  mic_portal:connect ("screenshare-repicked", function (_, cid, _target_node_id)
    if not cid or cid == 0 then
      return
    end
    if not sutils.lookup_client (clients_om, cid) then
      mic_portal:call ("clear-screenshare-repick", cid)
      return
    end
    mic_portal:call ("set-override", "screenshare", cid, -1)
    schedule_publish ()
  end)

  mic_portal:connect ("privacy-action", function (_, category, key, action)
    if action ~= "revoke" and action ~= "grant" and action ~= "repick" then
      return false
    end
    local grant = (action == "grant")

    if category == "camera" and key and key:match ("^shim:") then
      local pid_str, dev_path = key:match ("^shim:(%d+):(.*)$")
      local pid = tonumber (pid_str)
      if not pid then
        return false
      end
      local raw_shim = mic_portal:call ("get-shim-cameras")
      local shim_cams = {}
      if raw_shim and raw_shim ~= "" and Json and Json.Raw then
        local ok, parsed = pcall (function ()
          return Json.Raw (raw_shim):parse (2)
        end)
        if ok and type (parsed) == "table" then
          shim_cams = parsed
        end
      end
      local app_id = ""
      local found = false
      for _, e in ipairs (shim_cams) do
        if type (e) == "table" and tonumber (e.pid) == pid
            and tostring (e.dev_path or "") == dev_path then
          app_id = tostring (e.app_id or "")
          found = true
          break
        end
      end
      if not found then
        return false
      end
      if app_id ~= "" then
        mic_portal:call ("set-camera-permission", app_id, grant and "yes" or "no", pid, true)
      else
        mic_portal:call ("emit-camera-control", pid, "", grant)
      end
      schedule_publish ()
      return true
    end

    local cid = key and tonumber (key:match ("^pw:(%d+)$"))
    if not cid then
      return false
    end
    local client = sutils.lookup_client (clients_om, cid)
    if not client then
      return false
    end

    local parsed = sutils.parse_sandbox_access (client)
    local act_val = grant and 1 or 0
    if category == "microphone" then
      if grant and parsed and parsed.mic == "off" then
        return false
      end
      mic_portal:call ("emit-refresh-permissions", "microphone", cid, act_val)
      schedule_publish ()
      return true
    elseif category == "stream_audio" then
      if grant and parsed and parsed.stream == "off" then
        return false
      end
      if parsed and parsed.stream ~= "off" then
        stream_decisions[cid] = grant
        mic_portal:call ("set-stream-grant", cid, grant)
        refresh_stream_pms ()
      end
      mic_portal:call ("emit-refresh-permissions", "stream_audio", cid, act_val)
      schedule_publish ()
      return true
    elseif category == "camera" then
      mic_portal:call ("set-override", "camera", cid, grant and -1 or 0)
      if client:get_property ("pipewire.access") == "portal" then
        local app_id = client:get_property ("pipewire.access.portal.app_id") or ""
        if app_id ~= "" then
          mic_portal:call ("set-camera-permission", app_id, grant and "yes" or "no", 0, false)
        end
        camera_portal_pm:update_permissions ()
      end
      mic_portal:call ("emit-refresh-permissions", "camera", cid, act_val)
      schedule_publish ()
      return true
    elseif category == "screenshare" then
      if action == "repick" then
        return mic_portal:call ("start-screenshare-repick", cid) == true
      end
      mic_portal:call ("set-override", "screenshare", cid, grant and -1 or 0)
      mic_portal:call ("emit-refresh-permissions", "screenshare", cid, act_val)
      schedule_publish ()
      return true
    end

    return false
  end)
end

nodes_om:connect ("object-added", function (_, node)
  record_node (node)
  local mc = node.properties["media.class"]
  local nname = node.properties["node.name"]
  if mc == "Stream/Output/Audio" then
    refresh_stream_pms ()
  elseif is_jack_sink_node (mc) or is_jack_source_node (mc, nname) then
    refresh_jack_pms ()
  end
  schedule_publish ()
end)
nodes_om:connect ("object-removed", function (_, node)
  local prev = unrecord_node (node)
  if prev then
    if prev.media_class == "Stream/Output/Audio" then
      refresh_stream_pms ()
    elseif is_jack_sink_node (prev.media_class)
        or is_jack_source_node (prev.media_class, prev.node_name) then
      refresh_jack_pms ()
    end
  end
  schedule_publish ()
end)
links_om:connect ("object-added", function ()
  schedule_publish ()
end)
links_om:connect ("object-removed", function ()
  schedule_publish ()
end)
clients_om:connect ("object-added", function (_, client)
  local id = client["bound-id"]
  local prev = id and client_meta_cache[id] and client_meta_cache[id].parsed and client_meta_cache[id].parsed.raw
  record_client (client)
  local curr = id and client_meta_cache[id] and client_meta_cache[id].parsed and client_meta_cache[id].parsed.raw
  if id and curr ~= prev then
    refresh_all_pms ()
  end
  schedule_publish ()
end)

local function is_jack_session_alive (key)
  if key:sub (1, 7) == "cgroup:" then
    if mic_portal then
      return mic_portal:call ("is-cgroup-alive", key:sub (8)) == true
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
      mic_portal:call ("clear-client-overrides", id)
    end
    prune_stale_jack_decisions ()
    schedule_publish ()
  end
end)

nodes_om:connect ("installed", function ()
  for node in nodes_om:iterate () do
    record_node (node)
  end
  refresh_all_pms ()
  schedule_publish ()
end)
clients_om:connect ("installed", function ()
  for client in clients_om:iterate () do
    record_client (client)
  end
  refresh_all_pms ()
  schedule_publish ()
end)
links_om:connect ("installed", function ()
  schedule_publish ()
end)

clients_om:activate ()
nodes_om:activate ()
links_om:activate ()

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
