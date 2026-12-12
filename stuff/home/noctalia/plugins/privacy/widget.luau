local CATEGORIES = {
  { key = "camera", label = "Camera", glyph = "camera" },
  { key = "microphone", label = "Microphone", glyph = "microphone" },
  { key = "stream_audio", label = "App Audio", glyph = "headphones" },
  { key = "screenshare", label = "Screenshare", glyph = "screen-share" },
}

local function safeCount(state, catKey, kind)
  if type(state) ~= "table" or type(state.counts) ~= "table" then
    return 0
  end
  local c = state.counts[catKey]
  if type(c) ~= "table" then
    return 0
  end
  local n = c[kind]
  return type(n) == "number" and n or 0
end

local function buildTooltip(state)
  if type(state) ~= "table" or type(state.items) ~= "table" or #state.items == 0 then
    return "Privacy: No active capture"
  end

  local byCat = {}
  for _, item in ipairs(state.items) do
    if type(item) == "table" and type(item.category) == "string" then
      byCat[item.category] = byCat[item.category] or {}
      local name = tostring(item.app_name or item.app_id or "App")
      if item.status == "revoked" then
        name = name .. " (revoked)"
      end
      table.insert(byCat[item.category], name)
    end
  end

  local rows = {}
  for _, cat in ipairs(CATEGORIES) do
    local list = byCat[cat.key]
    if list and #list > 0 then
      table.insert(rows, { cat.label, table.concat(list, ", ") })
    end
  end

  if #rows == 0 then
    return "Privacy: No active capture"
  end
  return rows
end

local function renderWidget(state)
  local container = barWidget.isVertical() and ui.column or ui.row
  local children = {}
  local totalActive = 0

  for _, cat in ipairs(CATEGORIES) do
    local active = safeCount(state, cat.key, "active")
    if active > 0 then
      totalActive = totalActive + active
      table.insert(
        children,
        ui.row({ align = "center", gap = 3 }, {
          ui.glyph({ name = cat.glyph, color = "primary" }),
          ui.label({
            text = tostring(active),
            fontSize = 11,
            fontWeight = "bold",
            color = "primary",
          }),
        })
      )
    end
  end

  if totalActive == 0 then
    barWidget.render(container({ gap = 4, align = "center" }, {
      ui.glyph({ name = "shield-lock" }),
    }))
  else
    barWidget.render(container({ gap = 6, align = "center" }, children))
  end

  barWidget.setTooltip(buildTooltip(state))
end

renderWidget(noctalia.state.get("privacy"))

noctalia.state.watch("privacy", function(state)
  renderWidget(state)
end)

function onClick()
  noctalia.togglePanel("local/privacy:panel")
end
