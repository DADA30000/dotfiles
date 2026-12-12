local function defaultState()
  return {
    counts = {
      camera = { active = 0, revoked = 0 },
      microphone = { active = 0, revoked = 0 },
      stream_audio = { active = 0, revoked = 0 },
      screenshare = { active = 0, revoked = 0 },
    },
    items = {},
  }
end

noctalia.state.set("privacy", defaultState())

local function startWatch()
  noctalia.runStream("privacy-dbus-watch", function(line)
    if type(line) ~= "string" then
      return
    end
    local trimmed = noctalia.string.trim(line)
    if trimmed == "" then
      return
    end
    local parsed = noctalia.json.decode(trimmed)
    if type(parsed) == "table" and type(parsed.items) == "table" then
      if type(parsed.counts) ~= "table" then
        parsed.counts = defaultState().counts
      end
      noctalia.state.set("privacy", parsed)
    end
  end)
end

startWatch()

function onIpc(event, payload)
  if event == "set" and type(payload) == "string" then
    local cat, key, action = payload:match("^([^|]+)|([^|]+)|([^|]+)$")
    if cat and key and action then
      noctalia.runAsync({ "privacy-dbus-watch", "--set", cat, key, action })
    end
  end
end
