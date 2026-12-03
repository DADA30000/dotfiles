-- Enforce microphone, stream-audio & monitor capture policies for sandboxed clients:
-- - Allow portal/allow-authorized Stream/Input/Audio -> Stream/Output/Audio links (cross-sandbox)
-- - Block sink monitor capture (stream.capture.sink / Audio/Sink) on all restricted* clients
-- - Redirect restricted-nomic capture streams to sandbox-null-mic
-- - Prompt via XDG AccessDialog for restricted-mic-portal microphone streams
-- - Reject linking to spoofed non-stream or unauthorized restricted targets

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
        local target_node = target:get_associated_proxy ("node")
        local target_mc = (target_node and target_node.properties["media.class"])
            or target.properties["media.class"]

        if si_props["media.class"] ~= "Stream/Input/Audio" then
          if target_node and sutils.is_restricted_node (clients_om, target_node) then
            log:warning (si, "Refusing target owned by restricted client")
            event:set_data ("target", nil)
          end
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
        local parsed = sutils.parse_sandbox_access (client)

        if target_mc == "Stream/Output/Audio" then
          if not parsed then
            transition:advance ()
            return
          end

          local target_owner_id = target_node and target_node.properties["client.id"]
          local target_owner = sutils.lookup_client (clients_om, target_owner_id)
          if not target_owner or sutils.same_sandbox (client, target_owner) then
            redirect_to_null_mic (event, om, si, "Same-sandbox or unknown stream capture denied")
            transition:advance ()
            return
          end

          local cid = client and client["bound-id"]
          local allowed = parsed.stream == "allow"
              or (parsed.stream == "portal" and mic_portal and cid
                  and mic_portal:call ("has-stream-grant", cid) == true)
          if allowed then
            log:info (si, "Stream audio capture authorized")
          else
            redirect_to_null_mic (event, om, si, "Application stream audio capture denied")
          end
          transition:advance ()
          return
        end

        -- Never link non-stream-audio capture to a target node owned by a restricted client.
        if target_node and sutils.is_restricted_node (clients_om, target_node) then
          log:warning (si, "Refusing target owned by restricted client")
          event:set_data ("target", nil)
          transition:advance ()
          return
        end

        if not parsed then
          transition:advance ()
          return
        end

        -- Desktop audio / sink monitor capture (stream.capture.sink / Audio/Sink):
        -- gated by stream_audio policy (off -> deny, allow -> allow, portal -> stream AccessDialog).
        local is_sink_capture = cutils.parseBool (si_props["stream.capture.sink"])
            or (node and cutils.parseBool (node.properties["stream.capture.sink"]))
            or target_mc == "Audio/Sink"
        if is_sink_capture then
          if parsed.stream == "off" then
            redirect_to_null_mic (event, om, si, "Monitor capture denied (stream_audio=off)")
            transition:advance ()
            return
          end
          if parsed.stream == "allow" then
            log:info (si, "Monitor capture authorized (stream_audio=allow)")
            transition:advance ()
            return
          end

          local cid = client and client["bound-id"]
          if mic_portal and cid and mic_portal:call ("has-stream-grant", cid) == true then
            log:info (si, "Monitor capture authorized (cached stream grant)")
            transition:advance ()
            return
          end

          local stream_id = si.id
          if decisions[stream_id] == false then
            redirect_to_null_mic (event, om, si, "Monitor capture denied (cached)")
            transition:advance ()
            return
          end

          local function finish_stream (granted)
            decisions[stream_id] = granted
            if mic_portal and cid and granted then
              mic_portal:call ("set-stream-grant", cid, true)
            end
            if not granted then
              redirect_to_null_mic (event, om, si, "Monitor capture denied")
            else
              log:info (si, "Monitor capture access granted")
            end
            transition:advance ()
          end

          if not mic_portal then
            finish_stream (false)
            return
          end

          local app_id, app_name = sutils.client_app_identity (client)
          local req_id = mic_portal:call ("request-stream-access", app_id, app_name)
          if not req_id or req_id == 0 then
            finish_stream (false)
            return
          end

          pending[req_id] = finish_stream
          return
        end

        if parsed.mic == "off" then
          redirect_to_null_mic (event, om, si, "Microphone disabled (nomic)")
          transition:advance ()
          return
        end

        if parsed.mic ~= "portal" then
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
