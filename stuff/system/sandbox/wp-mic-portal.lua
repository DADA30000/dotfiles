-- Enforce microphone, stream-audio, monitor capture, camera, and screenshare
-- policies for sandboxed and privacy-controlled PipeWire clients:
-- - Allow portal/allow-authorized Stream/Input/Audio -> Stream/Output/Audio links (cross-sandbox)
-- - Redirect denied/revoked audio capture streams to sandbox-null-mic
-- - Prompt via XDG AccessDialog per active stream (never persisted for app lifetime)
-- - Apply live Noctalia privacy Grant/Revoke only to currently active streams
-- - Reject linking to spoofed non-stream or unauthorized restricted targets

local cutils = require ("common-utils")
local lutils = require ("linking-utils")
local sutils = require ("sandbox-utils")
local log = Log.open_topic ("s-linking")

local mic_portal = Plugin.find ("mic-portal")
local source_plugin = Plugin.find ("standard-event-source")
local pending = {}
local decisions = {}
local si_categories = {}
local si_clients = {}
local pending_repick_nodes = {}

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

local function find_si_by_node_id (om, node_id)
  if not om or not node_id or node_id == 0 then
    return nil
  end
  for cand in om:iterate { type = "SiLinkable" } do
    local cand_node = cand:get_associated_proxy ("node")
    if cand_node and cand_node["bound-id"] == node_id then
      return cand
    end
  end
  return nil
end

local function is_screenshare_target (target_node, target_props)
  if target_node and sutils.is_screenshare_video_source (target_node.properties) then
    return true
  end
  if target_props and sutils.is_screenshare_video_source (target_props) then
    return true
  end
  return false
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

        local clients_om = source:call ("get-object-manager", "client")

        if si_props["media.class"] == "Stream/Input/Video" then
          local target_node = target and target:get_associated_proxy ("node")
          local node = si:get_associated_proxy ("node")
          local client_id = node and node.properties["client.id"]
          local client = sutils.lookup_client (clients_om, client_id)
          local cid = client and client["bound-id"]
          local repick_nid = (mic_portal and cid)
              and mic_portal:call ("get-repick-target", cid) or 0

          local cat = si_categories[si.id]
          if target then
            cat = is_screenshare_target (target_node, target.properties)
                and "screenshare" or "camera"
          elseif not cat and repick_nid and repick_nid > 0 then
            cat = "screenshare"
          end

          if cat == "screenshare" and repick_nid and repick_nid > 0 then
            local repick_si = find_si_by_node_id (om, repick_nid)
            if repick_si then
              target = repick_si
              target_node = repick_si:get_associated_proxy ("node")
              event:set_data ("target", repick_si)
            end
          end

          if not target then
            transition:advance ()
            return
          end

          if target_node and sutils.is_restricted_node (clients_om, target_node) then
            log:warning (si, "Refusing video target owned by restricted client")
            event:set_data ("target", nil)
            transition:advance ()
            return
          end

          if cat then
            si_categories[si.id] = cat
          end
          si_clients[si.id] = cid

          if decisions[si.id] == false then
            log:info (si, tostring (cat) .. " revoked via privacy control; clearing target")
            event:set_data ("target", nil)
          end
          transition:advance ()
          return
        end

        if not target then
          transition:advance ()
          return
        end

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
        local cid = client and client["bound-id"]
        local parsed = sutils.parse_sandbox_access (client)
        local stream_id = si.id

        if target_mc == "Stream/Output/Audio" then
          si_categories[stream_id] = "stream_audio"
          si_clients[stream_id] = cid

          if not parsed then
            if decisions[stream_id] == false then
              redirect_to_null_mic (event, om, si, "Stream audio capture revoked")
            end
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

          if parsed.stream == "off" then
            redirect_to_null_mic (event, om, si, "Application stream audio capture denied")
            transition:advance ()
            return
          end

          local cached = decisions[stream_id]
          if cached == false then
            redirect_to_null_mic (event, om, si, "Application stream audio capture denied/revoked")
            transition:advance ()
            return
          end
          if cached == true or parsed.stream == "allow" then
            log:info (si, "Stream audio capture authorized")
            transition:advance ()
            return
          end

          -- parsed.stream == "portal" and no per-stream decision yet:
          -- Consume a pending picker grant if present; otherwise prompt for this stream.
          if mic_portal and cid and mic_portal:call ("has-stream-grant", cid) == true then
            decisions[stream_id] = true
            log:info (si, "Stream audio capture authorized (current share grant)")
            transition:advance ()
            return
          end

          local function finish_app_stream (granted)
            decisions[stream_id] = granted
            if not granted then
              redirect_to_null_mic (event, om, si, "Application stream audio capture denied")
            else
              log:info (si, "Application stream audio capture granted")
            end
            transition:advance ()
          end

          if not mic_portal then
            finish_app_stream (false)
            return
          end

          local app_id, app_name = sutils.client_app_identity (client)
          local req_id = mic_portal:call ("request-stream-access", app_id, app_name)
          if not req_id or req_id == 0 then
            finish_app_stream (false)
            return
          end

          pending[req_id] = finish_app_stream
          return
        end

        -- Never link non-stream-audio capture to a target node owned by a restricted client.
        if target_node and sutils.is_restricted_node (clients_om, target_node) then
          log:warning (si, "Refusing target owned by restricted client")
          event:set_data ("target", nil)
          transition:advance ()
          return
        end

        local is_sink_capture = cutils.parseBool (si_props["stream.capture.sink"])
            or (node and cutils.parseBool (node.properties["stream.capture.sink"]))
            or target_mc == "Audio/Sink"

        local cat = is_sink_capture and "stream_audio" or "microphone"
        si_categories[stream_id] = cat
        si_clients[stream_id] = cid

        if not parsed then
          if decisions[stream_id] == false then
            redirect_to_null_mic (event, om, si, cat .. " revoked via privacy control")
          end
          transition:advance ()
          return
        end

        if is_sink_capture then
          if parsed.stream == "off" then
            redirect_to_null_mic (event, om, si, "Monitor capture denied (stream_audio=off)")
            transition:advance ()
            return
          end

          local cached = decisions[stream_id]
          if cached == false then
            redirect_to_null_mic (event, om, si, "Monitor capture denied/revoked")
            transition:advance ()
            return
          end
          if cached == true or parsed.stream == "allow" then
            log:info (si, "Monitor capture authorized")
            transition:advance ()
            return
          end

          local function finish_stream (granted)
            decisions[stream_id] = granted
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

        local cached = decisions[stream_id]
        if cached == false then
          redirect_to_null_mic (event, om, si, "Microphone denied/revoked")
          transition:advance ()
          return
        end
        if cached == true or parsed.mic ~= "portal" then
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

local function apply_screenshare_repick (cid, target_node_id)
  source_plugin = source_plugin or Plugin.find ("standard-event-source")
  if not source_plugin or not cid or cid == 0 or not target_node_id or target_node_id == 0 then
    return
  end
  local si_om = source_plugin:call ("get-object-manager", "session-item")
  if not si_om then
    return
  end

  if not find_si_by_node_id (si_om, target_node_id) then
    pending_repick_nodes[target_node_id] = cid
    return
  end
  pending_repick_nodes[target_node_id] = nil

  for si in si_om:iterate { type = "SiLinkable" } do
    local node = si:get_associated_proxy ("node")
    local n_cid = node and tonumber (node.properties["client.id"])
    if n_cid == cid and si.properties["media.class"] == "Stream/Input/Video" then
      local si_id = si.id
      local cat = si_categories[si_id]
      if not cat or cat == "screenshare" then
        decisions[si_id] = true
        si_categories[si_id] = "screenshare"
        si_clients[si_id] = cid

        local to_remove = {}
        for silink in si_om:iterate { type = "SiLink" } do
          if silink.properties:get_int ("in.item.id") == si_id then
            table.insert (to_remove, silink)
          end
        end
        for _, silink in ipairs (to_remove) do
          silink:remove ()
        end

        local in_flags = lutils:get_flags (si_id)
        if in_flags then
          in_flags.peer_id = nil
          in_flags.was_handled = nil
          in_flags.failed_peer_id = nil
          in_flags.failed_count = nil
        end
      end
    end
  end

  source_plugin:call ("schedule-rescan", "linking")
end

if mic_portal then
  mic_portal:connect ("screenshare-repicked", function (_, cid, target_node_id)
    apply_screenshare_repick (cid, target_node_id)
  end)

  mic_portal:connect ("refresh-permissions", function (_, category, cid, action)
    source_plugin = source_plugin or Plugin.find ("standard-event-source")
    if not source_plugin then
      return
    end
    local grant = (action == 1)
    local si_om = source_plugin:call ("get-object-manager", "session-item")
    if si_om and cid and cid > 0 then
      for si in si_om:iterate { type = "SiLinkable" } do
        local node = si:get_associated_proxy ("node")
        local n_cid = node and tonumber (node.properties["client.id"])
        if n_cid == cid then
          local si_id = si.id
          local mc = si.properties["media.class"]
          local cat = si_categories[si_id]
          if not cat then
            if mc == "Stream/Input/Audio" then
              local is_sink = cutils.parseBool (si.properties["stream.capture.sink"])
                  or (node and cutils.parseBool (node.properties["stream.capture.sink"]))
              cat = is_sink and "stream_audio" or "microphone"
            elseif mc == "Stream/Input/Video" then
              cat = category
            end
          end

          if cat == category then
            decisions[si_id] = grant
            si_categories[si_id] = cat
            si_clients[si_id] = cid

            local in_flags = lutils:get_flags (si_id)
            if mc == "Stream/Input/Audio" then
              local to_remove = {}
              for silink in si_om:iterate { type = "SiLink" } do
                if silink.properties:get_int ("in.item.id") == si_id then
                  table.insert (to_remove, silink)
                end
              end
              for _, silink in ipairs (to_remove) do
                if silink.properties:get_boolean ("is.role.policy.link") then
                  lutils.clearPriorityMediaRoleLink (silink)
                end
                silink:remove ()
              end
              if in_flags then
                in_flags.peer_id = nil
                in_flags.was_handled = nil
                in_flags.failed_peer_id = nil
                in_flags.failed_count = nil
              end
            elseif mc == "Stream/Input/Video" then
              if not grant then
                local to_remove = {}
                for silink in si_om:iterate { type = "SiLink" } do
                  local sp = silink.properties
                  if sp:get_int ("in.item.id") == si_id then
                    local out_id = sp:get_int ("out.item.id")
                    local out_si = si_om:lookup {
                      Constraint { "id", "=", out_id, type = "gobject" },
                    }
                    local out_node = out_si and out_si:get_associated_proxy ("node")
                    local is_scr = is_screenshare_target (out_node, out_si and out_si.properties)
                    if (category == "screenshare" and is_scr)
                        or (category == "camera" and not is_scr) then
                      table.insert (to_remove, silink)
                    end
                  end
                end
                for _, silink in ipairs (to_remove) do
                  silink:remove ()
                end
                if in_flags then
                  in_flags.peer_id = nil
                  in_flags.was_handled = true
                end
              elseif in_flags then
                in_flags.was_handled = nil
                in_flags.failed_peer_id = nil
                in_flags.failed_count = nil
              end
            end
          end
        end
      end
    end
    source_plugin:call ("schedule-rescan", "linking")
  end)
end

SimpleEventHook {
  name = "linking/mic-portal-repick-ready",
  interests = {
    EventInterest {
      Constraint { "event.type", "=", "session-item-added" },
      Constraint { "event.session-item.interface", "=", "linkable" },
    },
  },
  execute = function (event)
    local si = event:get_subject ()
    local node = si and si:get_associated_proxy ("node")
    local nid = node and node["bound-id"]
    if nid and pending_repick_nodes[nid] then
      local cid = pending_repick_nodes[nid]
      pending_repick_nodes[nid] = nil
      apply_screenshare_repick (cid, nid)
    end
  end,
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
      local si_id = si.id
      decisions[si_id] = nil
      si_categories[si_id] = nil
      si_clients[si_id] = nil
    end
  end,
}:register ()
