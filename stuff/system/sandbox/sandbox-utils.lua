-- Shared sandbox access classification helpers for PipeWire/WirePlumber.

local cutils = require ("common-utils")

local sutils = {}

local function parse_restricted_string (s)
  if not s then
    return nil
  end
  local rest = s:match ("^restricted(.*)$")
  if not rest then
    return nil
  end

  local stream = "off"
  local suf_portal = "-stream-portal"
  local suf_allow = "-stream"
  if #rest >= #suf_portal and rest:sub (#rest - #suf_portal + 1) == suf_portal then
    stream = "portal"
    rest = rest:sub (1, #rest - #suf_portal)
  elseif #rest >= #suf_allow and rest:sub (#rest - #suf_allow + 1) == suf_allow then
    stream = "allow"
    rest = rest:sub (1, #rest - #suf_allow)
  end

  local mic
  if rest == "" then
    mic = "allow"
  elseif rest == "-nomic" then
    mic = "off"
  elseif rest == "-mic-portal" then
    mic = "portal"
  else
    return nil
  end

  return { raw = s, mic = mic, stream = stream }
end

-- Parse sandbox access without allowing untrusted sockets to spoof
-- unrestricted or manager access.
-- Returns { raw = <string>, mic = "off"|"portal"|"allow", stream = "off"|"portal"|"allow" } or nil.
function sutils.parse_sandbox_access (client)
  if not client then
    return nil
  end

  local sock = client.properties["pipewire.sec.socket"]
  if sock then
    local sock_access = sock:match ("^pipewire%-0%-(restricted.*)$")
    local parsed = parse_restricted_string (sock_access)
    if parsed then
      return parsed
    end
  end

  local access = cutils.get_client_access (client.properties)
  local parsed = parse_restricted_string (access)
  if parsed then
    return parsed
  end

  if access == "flatpak" and client:get_property ("media.category") ~= "Manager" then
    return { raw = "restricted", mic = "allow", stream = "off" }
  end

  return nil
end

function sutils.resolve_sandbox_access (client)
  local parsed = sutils.parse_sandbox_access (client)
  return parsed and parsed.raw or nil
end

function sutils.lookup_client (clients_om, client_id)
  if not clients_om or not client_id then
    return nil
  end
  return clients_om:lookup {
    Constraint { "bound-id", "=", client_id, type = "gobject" },
  }
end

-- Fail-closed check: returns true if the node is owned by a sandboxed client
-- (or its owner client is not yet known).
function sutils.is_restricted_node (clients_om, node)
  if not node then
    return false
  end
  local owner_id = node.properties["client.id"]
  if not owner_id then
    return false
  end
  local owner = sutils.lookup_client (clients_om, owner_id)
  if not owner then
    return true
  end
  return sutils.resolve_sandbox_access (owner) ~= nil
end

function sutils.same_sandbox (client_a, client_b)
  if not client_a or not client_b then
    return false
  end
  if client_a["bound-id"] == client_b["bound-id"] then
    return true
  end
  local inst_a = client_a.properties["pipewire.access.portal.instance_id"]
  local inst_b = client_b.properties["pipewire.access.portal.instance_id"]
  if inst_a and inst_a ~= "" and inst_b and inst_b ~= "" then
    return inst_a == inst_b
  end
  local app_a = client_a.properties["pipewire.access.portal.app_id"]
  local app_b = client_b.properties["pipewire.access.portal.app_id"]
  if app_a and app_a ~= "" and app_b and app_b ~= "" then
    return app_a == app_b
  end
  return false
end

function sutils.client_app_identity (client)
  local app_id = client.properties["pipewire.access.portal.app_id"]
      or client.properties["application.name"]
      or client.properties["client.name"]
      or ""
  local app_name = client.properties["application.name"]
      or client.properties["client.name"]
      or app_id
  return app_id, app_name
end

function sutils.is_camera_video_source (props)
  if not props then
    return false
  end
  if props["media.role"] == "Camera" then
    return true
  end
  local nname = props["node.name"] or ""
  if nname:match ("^v4l2_input%.") or nname:match ("^libcamera_input%.") then
    return true
  end
  return false
end

function sutils.is_screenshare_video_source (props)
  if not props then
    return false
  end
  if sutils.is_camera_video_source (props) then
    return false
  end
  if props["media.role"] == "Screen" then
    return true
  end
  local mname = (props["media.name"] or ""):lower ()
  if mname:match ("^xdph%-streaming") or mname:match ("^xdpw%-stream")
      or mname:match ("screen") or mname:match ("desktop") or mname:match ("cast") then
    return true
  end
  local nname = (props["node.name"] or ""):lower ()
  if nname:match ("xdg%-desktop%-portal") or nname:match ("^xdph%-") or nname:match ("^xdpw%-")
      or nname:match ("screen") or nname:match ("desktop") or nname:match ("cast") then
    return true
  end
  return props["media.class"] == "Video/Source"
end

return sutils
