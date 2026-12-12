-- === THEME & NATIVE HIGHLIGHTS ===
vim.g.onedark_config = { style = _G.OPTS.editor.onedark_style }
vim.cmd("colorscheme " .. _G.OPTS.editor.colorscheme)

-- Pure Lua highlights replacing legacy vimscript highlight commands
vim.api.nvim_set_hl(0, "Visual", { bg = "#4e5a6b", fg = "#ffffff" })
vim.api.nvim_set_hl(0, "Normal", { fg = "#bbddff", bg = "none", ctermbg = "none" })
vim.api.nvim_set_hl(0, "TabLineSel", { fg = "#ffffff", bold = true, ctermfg = 15, cterm = { bold = true } })
vim.api.nvim_set_hl(0, "EndOfBuffer", { bg = "none", ctermbg = "none" })
vim.api.nvim_set_hl(0, "SignColumn", { bg = "none", ctermbg = "none" })
vim.api.nvim_set_hl(0, "NonText", { bg = "none", ctermbg = "none" })
vim.api.nvim_set_hl(0, "StatusLine", { bg = "none" })
vim.api.nvim_set_hl(0, "StatusLineNC", { bg = "none" })

require("ibl").setup({
	indent = { char = _G.OPTS.editor.indent_char },
	scope = { enabled = true, show_start = true, show_end = true },
})

require("cord").setup({
	text = {
		terminal = false,
	},
	advanced = {
		server = {
			timeout = 2000,
		},
	},
	hooks = {
		post_activity = function(opts, activity)
			if vim.bo.buftype == "terminal" or opts.type == "terminal" then
				opts.manager:clear_activity()
				opts.manager:skip_update()
			end
		end,
	},
})

vim.api.nvim_create_autocmd("VimLeavePre", {
	callback = function()
		pcall(function()
			local server = require("cord.server")
			if server and server.cleanup then
				server:cleanup()
			end
		end)
	end,
})

local fidget_client_names = {}
local fidget_non_lsp_tabs = {}

require("fidget").setup({
	progress = {
		ignore = {
			function(msg)
				local client = msg.lsp_client
				if not client or client:is_stopped() or next(client.attached_buffers or {}) == nil then
					return true
				end
				return false
			end,
		},
		notification_group = function(msg)
			local client = msg.lsp_client
			local name = client.name == "rust_analyzer" and "rust-analyzer" or client.name
			fidget_client_names[client.id] = name
			return client.id
		end,
		clear_on_detach = function(client_id)
			return client_id
		end,
		display = {
			format_group_name = function(group)
				return fidget_client_names[group] or tostring(group)
			end,
		},
	},
	notification = {
		window = {
			winblend = 100,
		},
	},
})

do
	local fidget_notif = require("fidget.notification")
	local fidget_view = require("fidget.notification.view")

	local orig_notify = fidget_notif.notify
	fidget_notif.notify = function(msg, level, opts)
		if not opts or type(opts.group) ~= "number" then
			local gkey = (opts and opts.group) or "default"
			fidget_non_lsp_tabs[gkey] = vim.api.nvim_get_current_tabpage()
		end
		return orig_notify(msg, level, opts)
	end

	local orig_render = fidget_view.render
	fidget_view.render = function(now, groups)
		local cur_tab = vim.api.nvim_get_current_tabpage()
		local visible_bufs = {}
		for _, win in ipairs(vim.api.nvim_tabpage_list_wins(cur_tab)) do
			if vim.api.nvim_win_is_valid(win) then
				visible_bufs[vim.api.nvim_win_get_buf(win)] = true
			end
		end

		local filtered_groups = {}
		local stale_keys = {}
		for _, group in ipairs(groups) do
			if type(group.key) == "number" then
				local client = vim.lsp.get_client_by_id(group.key)
				if not client or client:is_stopped() or next(client.attached_buffers or {}) == nil then
					table.insert(stale_keys, group.key)
				else
					local in_cur_tab = false
					for bufnr in pairs(client.attached_buffers) do
						if visible_bufs[bufnr] then
							in_cur_tab = true
							break
						end
					end
					if in_cur_tab then
						table.insert(filtered_groups, group)
					end
				end
			else
				local owner_tab = fidget_non_lsp_tabs[group.key]
				if owner_tab ~= nil and not vim.api.nvim_tabpage_is_valid(owner_tab) then
					fidget_non_lsp_tabs[group.key] = nil
					table.insert(stale_keys, group.key)
				elseif owner_tab == nil or owner_tab == cur_tab then
					table.insert(filtered_groups, group)
				end
			end
		end

		if #stale_keys > 0 then
			vim.schedule(function()
				for _, key in ipairs(stale_keys) do
					fidget_notif.clear(key)
				end
			end)
		end

		return orig_render(now, filtered_groups)
	end

	local fidget_tab_group = vim.api.nvim_create_augroup("FidgetTabScoping", { clear = true })
	vim.api.nvim_create_autocmd("TabLeave", {
		group = fidget_tab_group,
		callback = function()
			pcall(fidget_notif.close)
		end,
	})
	vim.api.nvim_create_autocmd({ "TabEnter", "TabClosed", "BufEnter" }, {
		group = fidget_tab_group,
		callback = function()
			if #fidget_notif.group_keys() > 0 then
				pcall(function()
					fidget_notif.poller:start_polling(fidget_notif.options.poll_rate)
				end)
			end
		end,
	})
end

-- === WINDOW TITLE ===
vim.opt.title = true

_G.GetWindowTitle = function()
	local bufnr = vim.api.nvim_get_current_buf()
	local bufname = vim.api.nvim_buf_get_name(bufnr)

	if vim.b[bufnr].overtaken_title then
		return vim.b[bufnr].overtaken_title:gsub("^%s*", "")
	elseif vim.b[bufnr].is_pager then
		return "Pager"
	elseif vim.bo[bufnr].buftype == "terminal" then
		local term_title = vim.b[bufnr].term_title
		if term_title and term_title ~= "" then
			local cmd = term_title:match("([^/]+)$") or term_title
			return cmd:match("^([^%s]+)") or cmd
		end
		return "term"
	elseif vim.bo[bufnr].filetype == "directory" then
		local clean = bufname:gsub("/+$", "")
		return clean == "" and "/" or (vim.fn.fnamemodify(clean, ":t") .. "/")
	elseif bufname == "" then
		return "[No Name]"
	else
		local filename = vim.fn.fnamemodify(bufname, ":t")
		if filename == "default.nix" then
			return vim.fn.fnamemodify(bufname, ":h:t") .. "/default.nix"
		end
		return filename
	end
end

vim.o.titlestring = "%{v:lua.GetWindowTitle()}"

-- === SLIDING TABLINE WITH OVERFLOW FOLLOWING ===
_G.MyTabLine = function()
	local total_tabs = vim.fn.tabpagenr("$")
	local current_tab = vim.fn.tabpagenr()
	local max_width = vim.o.columns

	local tabs = {}
	for i = 1, total_tabs do
		local buflist = vim.fn.tabpagebuflist(i)
		local winnr = vim.fn.tabpagewinnr(i)
		local bufnr = buflist and buflist[winnr]
		local bufname = bufnr and vim.api.nvim_buf_get_name(bufnr) or ""

		local tabname = ""
		if bufnr and vim.b[bufnr].overtaken_title then
			tabname = vim.b[bufnr].overtaken_title
		elseif bufnr and vim.b[bufnr].is_pager then
			tabname = "Pager"
		elseif bufnr and vim.bo[bufnr].buftype == "terminal" then
			local term_title = vim.b[bufnr].term_title
			if term_title and term_title ~= "" then
				local cmd = term_title:match("([^/]+)$") or term_title
				cmd = cmd:match("^([^%s]+)") or cmd
				tabname = " " .. cmd
			else
				tabname = " term"
			end
		elseif bufnr and vim.bo[bufnr].filetype == "directory" then
			local clean = bufname:gsub("/+$", "")
			tabname = clean == "" and "/" or (vim.fn.fnamemodify(clean, ":t") .. "/")
		elseif bufname == "" then
			tabname = "[No Name]"
		else
			local filename = vim.fn.fnamemodify(bufname, ":t")
			if filename == "default.nix" then
				tabname = vim.fn.fnamemodify(bufname, ":h:t")
			else
				tabname = filename
			end
		end

		local label = " " .. i .. ": " .. tabname .. " "
		table.insert(tabs, {
			index = i,
			label = label,
			width = vim.fn.strdisplaywidth(label),
		})
	end

	local start_tab = current_tab
	local end_tab = current_tab
	local used_width = tabs[current_tab].width

	while true do
		local expanded = false
		if start_tab > 1 then
			local left_w = tabs[start_tab - 1].width
			if used_width + left_w + 6 <= max_width then
				start_tab = start_tab - 1
				used_width = used_width + left_w
				expanded = true
			end
		end
		if end_tab < total_tabs then
			local right_w = tabs[end_tab + 1].width
			if used_width + right_w + 6 <= max_width then
				end_tab = end_tab + 1
				used_width = used_width + right_w
				expanded = true
			end
		end
		if not expanded then
			break
		end
	end

	local s = ""
	if start_tab > 1 then
		s = s .. "%#TabLine# < "
	end

	for i = start_tab, end_tab do
		if i == current_tab then
			s = s .. "%#TabLineSel#"
		else
			s = s .. "%#TabLine#"
		end
		s = s .. "%" .. i .. "T" .. tabs[i].label
	end

	s = s .. "%#TabLineFill#%T"
	if end_tab < total_tabs then
		s = s .. "%#TabLine# > "
	end

	return s
end

vim.o.tabline = "%!v:lua.MyTabLine()"

-- Auto-redraw tabline on terminal title or output changes (updates running command in tab header)
vim.api.nvim_create_autocmd({ "TextChangedT", "TermRequest" }, {
	pattern = "term://*",
	callback = function()
		vim.cmd("redrawtabline")
	end,
})

-- === TERMINAL, MAN PAGE & PAGER VS FILE LAYOUT AUTO-TOGGLE ===
vim.api.nvim_create_autocmd({ "BufEnter", "WinEnter", "TermOpen" }, {
	pattern = "*",
	callback = function()
		-- Ignore floating windows so popups/diagnostics never toggle global statusline
		local win = vim.api.nvim_get_current_win()
		local win_config = vim.api.nvim_win_get_config(win)
		if win_config and win_config.relative and win_config.relative ~= "" then
			return
		end

		if vim.bo.buftype == "terminal" or vim.bo.filetype == "man" or vim.b.is_pager then
			vim.opt_local.statusline = " "
			vim.o.laststatus = 0
			vim.o.cmdheight = 0

			local function exit_term_insert()
				if vim.fn.mode() == "t" then
					vim.api.nvim_feedkeys(vim.api.nvim_replace_termcodes("<C-\\><C-n>", true, false, true), "nx", false)
				end
			end

			if vim.b.is_pager or vim.bo.filetype == "man" then
				exit_term_insert()
			end

			local saved_view = vim.w[win].saved_term_view
			if saved_view then
				exit_term_insert()
				pcall(vim.fn.winrestview, saved_view)
			elseif vim.bo.buftype == "terminal" and not vim.b.is_pager then
				if vim.b.last_mode == nil or vim.b.last_mode == "t" then
					vim.cmd("startinsert")
				end
			end
		else
			vim.o.laststatus = 2
			vim.o.cmdheight = 1
		end
	end,
})

-- === NEOVIDE SETTINGS & INSTANT TAB SWITCH ===
if vim.g.neovide then
	vim.keymap.set({ "n", "x" }, "<C-S-c>", '"+y', { desc = "Copy system clipboard" })
	vim.keymap.set({ "n", "x" }, "<C-S-v>", '"+p', { desc = "Paste system clipboard" })
	vim.keymap.set({ "i", "c" }, "<C-S-v>", "<C-r><C-o>+", { desc = "Paste system clipboard" })
	vim.keymap.set("c", "<C-v>", "<C-r><C-o>+", { desc = "Paste system clipboard" })
	vim.g.neovide_no_vsync = _G.OPTS.neovide.no_vsync
	vim.g.neovide_scroll_animation_length = _G.OPTS.neovide.scroll_animation_length
	vim.g.neovide_cursor_animation_length = _G.OPTS.neovide.cursor_animation_length
	vim.g.neovide_cursor_trail_size = _G.OPTS.neovide.cursor_trail_size
	vim.g.neovide_padding_top = _G.OPTS.neovide.padding.top
	vim.g.neovide_padding_left = _G.OPTS.neovide.padding.left
	vim.g.neovide_padding_right = _G.OPTS.neovide.padding.right
	vim.g.neovide_opacity = _G.OPTS.neovide.opacity
	vim.g.neovide_normal_opacity = _G.OPTS.neovide.normal_opacity
	vim.g.neovide_floating_shadow = _G.OPTS.neovide.floating_shadow
	vim.g.neovide_floating_blur_amount_x = _G.OPTS.neovide.floating_blur
	vim.g.neovide_floating_blur_amount_y = _G.OPTS.neovide.floating_blur
end

_G.InstantTabSwitch = function(cmd)
	-- Guard against single-tab operations: never touch animations or throw on single tab
	if (cmd == "tabclose" or cmd == "tabnext" or cmd == "tabprevious") and vim.fn.tabpagenr("$") <= 1 then
		return
	end

	vim.g.neovide_scroll_animation_length = 0
	vim.g.neovide_cursor_animation_length = 0
	vim.g.neovide_position_animation_length = 0

	if cmd == "tabclose" then
		local total_tabs = vim.fn.tabpagenr("$")
		if total_tabs <= 1 then
			return
		end

		local cur_idx = vim.fn.tabpagenr()
		local target_idx = (cur_idx < total_tabs) and (cur_idx + 1) or (cur_idx - 1)
		local target_tab = vim.api.nvim_list_tabpages()[target_idx]

		local current_tab = vim.api.nvim_get_current_tabpage()
		local wins = vim.api.nvim_tabpage_list_wins(current_tab)
		local bufs_to_kill = {}

		for _, win in ipairs(wins) do
			if vim.api.nvim_win_is_valid(win) then
				local buf = vim.api.nvim_win_get_buf(win)
				local in_other = false
				for _, tab in ipairs(vim.api.nvim_list_tabpages()) do
					if tab ~= current_tab then
						for _, w in ipairs(vim.api.nvim_tabpage_list_wins(tab)) do
							if vim.api.nvim_win_is_valid(w) and vim.api.nvim_win_get_buf(w) == buf then
								in_other = true
								break
							end
						end
					end
					if in_other then
						break
					end
				end

				if not in_other and vim.api.nvim_buf_is_valid(buf) then
					table.insert(bufs_to_kill, buf)
					local ot_buf = vim.b[buf].overtaken_term_buf
					if ot_buf and vim.api.nvim_buf_is_valid(ot_buf) then
						table.insert(bufs_to_kill, ot_buf)
					end
				end
			end
		end

		-- Explicitly navigate to the destination tab first (Kitty behavior: right, or left if closing rightmost)
		if target_tab and vim.api.nvim_tabpage_is_valid(target_tab) then
			vim.api.nvim_set_current_tabpage(target_tab)
		end

		-- Close the old tab by its index
		pcall(vim.cmd, "tabclose " .. cur_idx)

		for _, buf in ipairs(bufs_to_kill) do
			if vim.api.nvim_buf_is_valid(buf) then
				local job_id = vim.b[buf].terminal_job_id
				if job_id then
					pcall(vim.fn.jobstop, job_id)
				end
				pcall(vim.api.nvim_buf_delete, buf, { force = true })
			end
		end
	else
		pcall(vim.cmd, cmd)
	end

	vim.defer_fn(function()
		vim.g.neovide_scroll_animation_length = _G.OPTS.neovide.scroll_animation_length
		vim.g.neovide_cursor_animation_length = _G.OPTS.neovide.cursor_animation_length
		vim.g.neovide_position_animation_length = _G.OPTS.neovide.position_animation_length
	end, 50)
end
