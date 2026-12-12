local CATEGORIES = {
  { key = "camera", label = "Camera", activeGlyph = "camera", revokedGlyph = "camera-off" },
  { key = "microphone", label = "Microphone", activeGlyph = "microphone", revokedGlyph = "microphone-off" },
  { key = "stream_audio", label = "App & System Audio", activeGlyph = "headphones", revokedGlyph = "headphones-off" },
  { key = "screenshare", label = "Screenshare", activeGlyph = "screen-share", revokedGlyph = "screen-share-off" },
}

local currentState = noctalia.state.get("privacy")
local pendingKeys = {}
local isOpen = false

local function cardFill()
  local op = noctalia.getSetting("shell.panel.card_opacity")
  if type(op) ~= "number" then
    op = 0.30
  end
  return "surface_container/" .. tostring(op)
end

local function triggerAction(item, action)
  local itemKey = tostring(item.category) .. "|" .. tostring(item.key)
  if pendingKeys[itemKey] then
    return
  end
  if action == "repick" then
    noctalia.runAsync({
      "privacy-dbus-watch",
      "--set",
      tostring(item.category),
      tostring(item.key),
      "repick",
    })
    panel.close()
    return
  end
  pendingKeys[itemKey] = true
  render()

  local ok = noctalia.runAsync({
    "privacy-dbus-watch",
    "--set",
    tostring(item.category),
    tostring(item.key),
    action,
  }, function(_res)
    pendingKeys[itemKey] = nil
    render()
  end, 5000)

  if not ok then
    pendingKeys[itemKey] = nil
    render()
  end
end

function render()
  if not isOpen then
    return
  end

  local fill = cardFill()
  local items = (type(currentState) == "table" and type(currentState.items) == "table")
      and currentState.items
    or {}

  local byCat = {}
  local totalActive = 0
  local totalRevoked = 0

  for _, item in ipairs(items) do
    if type(item) == "table" and type(item.category) == "string" then
      byCat[item.category] = byCat[item.category] or {}
      table.insert(byCat[item.category], item)
      if item.status == "active" then
        totalActive = totalActive + 1
      else
        totalRevoked = totalRevoked + 1
      end
    end
  end

  local sections = {}

  for _, cat in ipairs(CATEGORIES) do
    local list = byCat[cat.key]
    if list and #list > 0 then
      local catActive = 0
      local catRevoked = 0
      local itemRows = {}

      for _, item in ipairs(list) do
        local isActive = (item.status == "active")
        if isActive then
          catActive = catActive + 1
        else
          catRevoked = catRevoked + 1
        end

        local itemKey = tostring(item.category) .. "|" .. tostring(item.key)
        local isPending = pendingKeys[itemKey] == true
        local appId = type(item.app_id) == "string" and item.app_id or ""
        local detail = type(item.detail) == "string" and item.detail or ""
        if detail == "" then
          detail = isActive and "Active" or (item.dummy and "Silent / Black (Dummy)" or "Disconnected")
        end
        local subParts = {}
        if appId ~= "" then
          table.insert(subParts, appId)
        end
        if detail ~= "" then
          table.insert(subParts, detail)
        end
        if not isActive then
          table.insert(subParts, "Revoked")
        end
        local subtitle = table.concat(subParts, " · ")

        local rowChildren = {
          ui.glyph({
            name = isActive and cat.activeGlyph or cat.revokedGlyph,
            size = 18,
            color = isActive and "primary" or "on_surface_variant",
          }),
          ui.column({ align = "stretch", flexGrow = 1, gap = 2 }, {
            ui.label({
              text = tostring(item.app_name or item.app_id or "Application"),
              fontSize = 14,
              fontWeight = "bold",
              color = isActive and "on_surface" or "on_surface_variant",
              maxLines = 1,
            }),
            ui.label({
              text = subtitle,
              fontSize = 12,
              color = "on_surface_variant",
              maxLines = 2,
            }),
          }),
        }

        if item.can_repick then
          table.insert(
            rowChildren,
            ui.button({
              text = "Re-pick",
              variant = "default",
              controlSize = "sm",
              enabled = not isPending,
              onClick = function()
                triggerAction(item, "repick")
              end,
            })
          )
        end

        if item.can_revoke then
          table.insert(
            rowChildren,
            ui.button({
              text = isPending and "..." or "Revoke",
              variant = "destructive",
              controlSize = "sm",
              enabled = not isPending,
              onClick = function()
                triggerAction(item, "revoke")
              end,
            })
          )
        elseif item.can_grant then
          table.insert(
            rowChildren,
            ui.button({
              text = isPending and "..." or "Grant",
              variant = "primary",
              controlSize = "sm",
              enabled = not isPending,
              onClick = function()
                triggerAction(item, "grant")
              end,
            })
          )
        end

        table.insert(
          itemRows,
          ui.row({
            key = itemKey,
            align = "center",
            gap = 10,
            paddingV = 8,
            paddingH = 10,
            fill = fill,
            radius = 10,
          }, rowChildren)
        )
      end

      local countLabel = tostring(catActive) .. " active"
      if catRevoked > 0 then
        countLabel = countLabel .. ", " .. tostring(catRevoked) .. " revoked"
      end

      table.insert(
        sections,
        ui.column({
          key = "sec:" .. cat.key,
          align = "stretch",
          gap = 8,
          padding = 12,
          fill = fill,
          radius = 12,
        }, {
          ui.row({ align = "center", justify = "space_between" }, {
            ui.row({ align = "center", gap = 6 }, {
              ui.glyph({
                name = catActive > 0 and cat.activeGlyph or cat.revokedGlyph,
                size = 16,
                color = catActive > 0 and "primary" or "on_surface_variant",
              }),
              ui.label({
                text = cat.label,
                fontSize = 14,
                fontWeight = "bold",
                color = catActive > 0 and "on_surface" or "on_surface_variant",
              }),
            }),
            ui.label({
              text = countLabel,
              fontSize = 12,
              color = catActive > 0 and "primary" or "on_surface_variant",
            }),
          }),
          ui.column({ align = "stretch", gap = 6 }, itemRows),
        })
      )
    end
  end

  if #sections == 0 then
    table.insert(
      sections,
      ui.column({
        align = "center",
        gap = 8,
        padding = 24,
        fill = fill,
        radius = 12,
      }, {
        ui.glyph({ name = "shield-lock", size = 28, color = "on_surface_variant" }),
        ui.label({
          text = "No active capture streams",
          fontSize = 14,
          fontWeight = "medium",
          color = "on_surface_variant",
        }),
      })
    )
  end

  local summaryText = tostring(totalActive) .. " active"
  if totalRevoked > 0 then
    summaryText = summaryText .. " · " .. tostring(totalRevoked) .. " revoked"
  end

  panel.render(ui.column({ align = "stretch", gap = 12, flexGrow = 1 }, {
    ui.row({ align = "center", justify = "space_between" }, {
      ui.row({ align = "center", gap = 8 }, {
        ui.glyph({
          name = totalActive > 0 and "shield-check" or "shield-lock",
          size = 18,
          color = totalActive > 0 and "primary" or "on_surface",
        }),
        ui.label({ text = "Privacy", fontSize = 16, fontWeight = "bold", color = "primary" }),
        ui.label({ text = summaryText, fontSize = 12, color = "on_surface_variant" }),
      }),
      ui.button({
        glyph = "x",
        glyphSize = 14,
        variant = "ghost",
        controlSize = "sm",
        onClick = function()
          panel.close()
        end,
      }),
    }),
    ui.scroll({ flexGrow = 1, gap = 10 }, sections),
  }))
end

noctalia.state.watch("privacy", function(state)
  currentState = state
  render()
end)

function onOpen()
  isOpen = true
  currentState = noctalia.state.get("privacy")
  render()
end

function onClose()
  isOpen = false
  pendingKeys = {}
end

function onConfigChanged()
  render()
end
