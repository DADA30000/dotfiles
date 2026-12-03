-- Shared sandbox access classification helpers for PipeWire/WirePlumber.

local cutils = require ("common-utils")

local sutils = {}

-- Resolve the effective sandbox access level for a client without allowing
-- untrusted sockets to spoof unrestricted or manager access.
function sutils.resolve_sandbox_access (client)
  if not client then
    return nil
  end

  local sock = client.properties["pipewire.sec.socket"]
  if sock == "pipewire-0-restricted" then
    return "restricted"
  elseif sock == "pipewire-0-restricted-nomic" then
    return "restricted-nomic"
  elseif sock == "pipewire-0-restricted-mic-portal" then
    return "restricted-mic-portal"
  end

  local access = cutils.get_client_access (client.properties)
  if access == "restricted"
      or access == "restricted-nomic"
      or access == "restricted-mic-portal" then
    return access
  end

  if access == "flatpak" and client:get_property ("media.category") ~= "Manager" then
    return "restricted"
  end

  return nil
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

return sutils
