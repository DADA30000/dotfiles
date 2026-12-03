-- Enforce microphone & monitor capture policies for sandboxed clients:
-- - Block sink monitor capture on all restricted* clients
-- - Redirect restricted-nomic capture streams to sandbox-null-mic
-- - Prompt via XDG AccessDialog for restricted-mic-portal capture streams
-- - Reject linking to spoofed targets owned by restricted clients

local cutils = require ("common-utils")
local lutils = require ("linking-utils")
local sutils = require ("sandbox-utils")
local log = Log.open_topic ("s-linking")

local mic_portal = Plugin.find ("mic-portal")
local pending = {}
local decisions = {}

if mic_portal then
  mic_portal:connect ("response", function (_, req_id, granted)
    local cb = pending[req_id]
    pending[req_id] = nil
    if cb then
      cb (granted)
    end
  end)
end

local function find_null_mic (om)
  for target in om:iterate {
    type = "SiLinkable",
    Constraint { "node.name", "=", "sandbox-null-mic" },
  } do
    return target
  end
  return nil
end

local function redirect_to_null_mic (event, om, si, reason)
  local null_mic = find_null_mic (om)
  if null_mic then
    log:info (si, reason .. "; redirecting stream to sandbox-null-mic")
    event:set_data ("target", null_mic)
  else
    log:warning (si, reason .. " and sandbox-null-mic not found; dropping target")
    event:set_data ("target", nil)
  end
end

AsyncEventHook {
  name = "linking/mic-portal-gate",
  after = {
    "linking/find-defined-target",
    "linking/find-filter-target",
    "linking/find-media-role-target",
    "linking/find-default-target",
    "linking/find-best-target",
  },
  before = "linking/prepare-link",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "select-target" },
    },
  },
  steps = {
    start = {
      next = "none",
      execute = function (event, transition)
        local source, om, si, si_props, _, target =
            lutils:unwrap_select_target_event (event)

        if not target then
          transition:advance ()
          return
        end

        local clients_om = source:call ("get-object-manager", "client")

        -- Never link any stream to a target node owned by a restricted client.
        local target_node = target:get_associated_proxy ("node")
        if target_node and sutils.is_restricted_node (clients_om, target_node) then
          log:warning (si, "Refusing target owned by restricted client")
          event:set_data ("target", nil)
          transition:advance ()
          return
        end

        if si_props["media.class"] ~= "Stream/Input/Audio" then
          transition:advance ()
          return
        end

        if target.properties["node.name"] == "sandbox-null-mic" then
          transition:advance ()
          return
        end

        local node = si:get_associated_proxy ("node")
        local client_id = node and node.properties["client.id"]
        local client = sutils.lookup_client (clients_om, client_id)
        local access = sutils.resolve_sandbox_access (client)
        if not access then
          transition:advance ()
          return
        end

        -- Block desktop audio monitor capture (stream.capture.sink / Audio/Sink)
        -- for all restricted* clients regardless of microphone setting.
        local is_sink_capture = cutils.parseBool (si_props["stream.capture.sink"])
            or (node and cutils.parseBool (node.properties["stream.capture.sink"]))
            or target.properties["media.class"] == "Audio/Sink"
        if is_sink_capture then
          redirect_to_null_mic (event, om, si, "Monitor capture denied for sandboxed client")
          transition:advance ()
          return
        end

        if access == "restricted-nomic" then
          redirect_to_null_mic (event, om, si, "Microphone disabled (restricted-nomic)")
          transition:advance ()
          return
        end

        if access ~= "restricted-mic-portal" then
          transition:advance ()
          return
        end

        local stream_id = si.id
        local cached = decisions[stream_id]
        if cached ~= nil then
          if not cached then
            redirect_to_null_mic (event, om, si, "Microphone denied (cached)")
          end
          transition:advance ()
          return
        end

        local function finish (granted)
          decisions[stream_id] = granted
          if not granted then
            redirect_to_null_mic (event, om, si, "Microphone denied")
          else
            log:info (si, "Microphone access granted")
          end
          transition:advance ()
        end

        if not mic_portal then
          finish (false)
          return
        end

        local app_id, app_name = sutils.client_app_identity (client)
        local req_id = mic_portal:call ("request-access", app_id, app_name)
        if not req_id or req_id == 0 then
          finish (false)
          return
        end

        pending[req_id] = finish
      end,
    },
  },
}:register ()

SimpleEventHook {
  name = "linking/mic-portal-cleanup",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "session-item-removed" },
    },
  },
  execute = function (event)
    local si = event:get_subject ()
    if si then
      decisions[si.id] = nil
    end
  end,
}:register ()
