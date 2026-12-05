-- === UNMAP NEOVIM DEFAULT EDITING MAPPINGS IN TERMINALS ===
-- Ensures <C-L>, Y, and & are not intercepted by Neovim and pass to terminal
pcall(vim.keymap.del, "n", "<C-L>")
pcall(vim.keymap.del, "n", "&")
pcall(vim.keymap.del, "n", "Y")

-- === CURSOR VISIBILITY FOR TERMINALS, MANPAGES & PAGERS ===
vim.api.nvim_set_hl(0, "HiddenCursor", { blend = 100, nocombine = true })

local function set_terminal_cursor_hidden(hide)
	pcall(function()
		local current = vim.o.guicursor
		local cleaned = current
			:gsub(",?n%-v:HiddenCursor", "")
			:gsub(",?n:HiddenCursor", "")
			:gsub(",?v:ver25%-HiddenCursor", "")
			:gsub(",?v:HiddenCursor", "")
		cleaned = cleaned:gsub("^,", ""):gsub(",$", ""):gsub(",,", ",")
		if hide then
			vim.o.guicursor = cleaned .. ",n:HiddenCursor,v:ver25-HiddenCursor"
		else
			vim.o.guicursor = cleaned
		end
	end)
end

-- Auto hide cursor on entering manpages, pagers, or normal-mode terminals
vim.api.nvim_create_autocmd({ "BufEnter", "WinEnter", "FileType" }, {
	group = vim.api.nvim_create_augroup("HideCursorInPagers", { clear = true }),
	pattern = "*",
	callback = function(ev)
		local buf = ev.buf
		if not (buf and vim.api.nvim_buf_is_valid(buf)) then
			return
		end
		if vim.bo[buf].filetype == "man" or vim.b[buf].is_pager then
			set_terminal_cursor_hidden(true)
		elseif vim.bo[buf].buftype == "terminal" then
			local mode = vim.api.nvim_get_mode().mode
			if mode == "t" then
				set_terminal_cursor_hidden(false)
			else
				set_terminal_cursor_hidden(true)
			end
		else
			set_terminal_cursor_hidden(false)
		end
	end,
})

vim.api.nvim_create_autocmd("ModeChanged", {
	pattern = "*",
	callback = function()
		if vim.bo.filetype == "man" or vim.b.is_pager then
			local mode = vim.api.nvim_get_mode().mode
			if mode:match("^c") then
				set_terminal_cursor_hidden(false)
			else
				set_terminal_cursor_hidden(true)
			end
		elseif vim.bo.buftype == "terminal" then
			local mode = vim.api.nvim_get_mode().mode
			if mode == "nt" or mode == "v" or mode == "V" or mode == "\22" then
				set_terminal_cursor_hidden(true)
			else
				set_terminal_cursor_hidden(false)
			end
		end
	end,
})

vim.api.nvim_create_autocmd({ "BufLeave", "WinLeave" }, {
	pattern = "*",
	callback = function()
		set_terminal_cursor_hidden(false)
	end,
})

-- === SYNCHRONOUS TERMINAL SCROLLING & STRICT BOUNDARY CLAMPING ===
local function get_fast_scroll_step(win)
	local win_id = win or vim.api.nvim_get_current_win()
	local height = vim.api.nvim_win_get_height(win_id)
	return math.max(1, height - 2)
end

local function term_scroll_down(buf, step_override)
	local bufnr = buf or vim.api.nvim_get_current_buf()
	if vim.b[bufnr].terminal_altscreen then
		return "<ScrollWheelDown>"
	end

	local max_bottom = vim.fn.line("$")
	local current_bottom = vim.fn.line("w$")
	local can_scroll = max_bottom - current_bottom
	local step = step_override or _G.OPTS.scroll.step

	if can_scroll > 0 then
		local to_scroll = math.min(step, can_scroll)
		if to_scroll == can_scroll then
			return to_scroll .. "\x05i"
		else
			return to_scroll .. "\x05"
		end
	else
		return "i"
	end
end

local function term_scroll_up(buf, step_override)
	local bufnr = buf or vim.api.nvim_get_current_buf()
	if vim.b[bufnr].terminal_altscreen then
		return "<ScrollWheelUp>"
	end

	local current_top = vim.fn.line("w0")
	local can_scroll = current_top - 1
	local step = step_override or _G.OPTS.scroll.step

	if can_scroll > 0 then
		local to_scroll = math.min(step, can_scroll)
		return to_scroll .. "\x19"
	else
		return ""
	end
end

local function term_visual_scroll_down(buf, step_override)
	local bufnr = buf or vim.api.nvim_get_current_buf()
	if vim.b[bufnr].terminal_altscreen then
		return "<ScrollWheelDown>"
	end

	local max_bottom = vim.fn.line("$")
	local current_bottom = vim.fn.line("w$")
	local can_scroll = max_bottom - current_bottom
	local step = step_override or _G.OPTS.scroll.step

	if can_scroll > 0 then
		local to_scroll = math.min(step, can_scroll)
		return to_scroll .. "\x05"
	else
		return ""
	end
end

vim.keymap.set("n", "<ScrollWheelDown>", function()
	if vim.bo.buftype == "terminal" then
		return term_scroll_down()
	end
	return "<ScrollWheelDown>"
end, { expr = true, silent = true, desc = "Scroll down in terminal, enter insert at bottom" })

vim.keymap.set("n", "<ScrollWheelUp>", function()
	if vim.bo.buftype == "terminal" then
		if vim.b.terminal_altscreen then
			return "<ScrollWheelUp>"
		end
		return term_scroll_up()
	end
	return "<ScrollWheelUp>"
end, { expr = true, silent = true, desc = "Scroll up in terminal" })

vim.keymap.set("x", "<ScrollWheelDown>", function()
	if vim.bo.buftype == "terminal" then
		return term_visual_scroll_down()
	end
	return "<ScrollWheelDown>"
end, { expr = true, silent = true })

vim.keymap.set("x", "<ScrollWheelUp>", function()
	if vim.bo.buftype == "terminal" then
		return term_scroll_up()
	end
	return "<ScrollWheelUp>"
end, { expr = true, silent = true })

-- Fast Ctrl-Scroll mappings (whole-page scrolling clamped at prompt)
vim.keymap.set("n", "<C-ScrollWheelDown>", function()
	if vim.bo.buftype == "terminal" then
		return term_scroll_down(nil, get_fast_scroll_step())
	end
	return "<C-ScrollWheelDown>"
end, { expr = true, silent = true, desc = "Fast scroll down in terminal, clamp at bottom" })

vim.keymap.set("n", "<C-ScrollWheelUp>", function()
	if vim.bo.buftype == "terminal" then
		if vim.b.terminal_altscreen then
			return "<C-ScrollWheelUp>"
		end
		return term_scroll_up(nil, get_fast_scroll_step())
	end
	return "<C-ScrollWheelUp>"
end, { expr = true, silent = true, desc = "Fast scroll up in terminal" })

vim.keymap.set("x", "<C-ScrollWheelDown>", function()
	if vim.bo.buftype == "terminal" then
		return term_visual_scroll_down(nil, get_fast_scroll_step())
	end
	return "<C-ScrollWheelDown>"
end, { expr = true, silent = true })

vim.keymap.set("x", "<C-ScrollWheelUp>", function()
	if vim.bo.buftype == "terminal" then
		return term_scroll_up(nil, get_fast_scroll_step())
	end
	return "<C-ScrollWheelUp>"
end, { expr = true, silent = true })

-- === MOUSE DRAG AUTO-SCROLL SELECTION ===
local drag_timer = nil

local function stop_drag_scroll()
	if drag_timer then
		pcall(function()
			drag_timer:stop()
			if not drag_timer:is_closing() then
				drag_timer:close()
			end
		end)
		drag_timer = nil
	end
end

local function start_drag_scroll()
	if drag_timer then
		return
	end

	drag_timer = vim.uv.new_timer()
	drag_timer:start(
		0,
		_G.OPTS.scroll.drag_scroll_interval_ms,
		vim.schedule_wrap(function()
			local mode = vim.api.nvim_get_mode().mode
			if not (mode:match("[vV\22sS\19]") or mode == "n") then
				stop_drag_scroll()
				return
			end

			local mouse = vim.fn.getmousepos()
			local winid = vim.api.nvim_get_current_win()
			local win_height = vim.api.nvim_win_get_height(winid)
			local winrow = mouse.winrow

			if winrow <= 1 or (mouse.winid ~= winid and mouse.winid ~= 0) then
				if winrow <= 1 then
					vim.cmd("normal! gk")
				else
					vim.cmd("normal! gj")
				end
			elseif winrow >= win_height then
				vim.cmd("normal! gj")
			else
				stop_drag_scroll()
			end
		end)
	)
end

vim.keymap.set({ "n", "v", "x", "s" }, "<LeftDrag>", function()
	start_drag_scroll()
	return "<LeftDrag>"
end, { expr = true, silent = true, desc = "Auto-scroll on mouse drag" })

vim.keymap.set({ "n", "v", "x", "s" }, "<LeftRelease>", function()
	stop_drag_scroll()
	return "<LeftRelease>"
end, { expr = true, silent = true, desc = "Stop auto-scroll on release" })

-- === KITTY-STYLE TERMINAL PASTE (STRIP TRAILING NEWLINES AFTER TEXT, BRACKETED PASTE) ===
local function strip_trailing_newlines(text)
	text = text:gsub("\r\n", "\n"):gsub("\r", "\n")
	return (text:gsub("([^\n])\n+$", "%1"))
end

vim.paste = (function(overridden)
	return function(lines, phase)
		if vim.bo.buftype == "terminal" and not vim.b.is_pager and (phase == -1 or phase == 3) then
			local last_nonempty = 0
			for i = #lines, 1, -1 do
				if lines[i] ~= "" then
					last_nonempty = i
					break
				end
			end
			if last_nonempty > 0 then
				while #lines > last_nonempty do
					table.remove(lines)
				end
			end
		end
		return overridden(lines, phase)
	end
end)(vim.paste)

-- === TERM OPEN HANDLERS ===
vim.api.nvim_create_autocmd("TermOpen", {
	pattern = "term://*",
	callback = function(args)
		local bufnr = args.buf

		if not vim.b[bufnr].is_pager then
			vim.cmd("startinsert")
		end

		vim.keymap.set("t", "<ScrollWheelUp>", function()
			if vim.b[bufnr].terminal_altscreen then
				return "<ScrollWheelUp>"
			end
			return vim.api.nvim_replace_termcodes("<C-\\><C-n>" .. _G.OPTS.scroll.step .. "<C-y>", true, false, true)
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("t", "<ScrollWheelDown>", function()
			if vim.b[bufnr].terminal_altscreen then
				return "<ScrollWheelDown>"
			end
			return ""
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("n", "<ScrollWheelDown>", function()
			return term_scroll_down(bufnr)
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("n", "<ScrollWheelUp>", function()
			if vim.b[bufnr].terminal_altscreen then
				return "<ScrollWheelUp>"
			end
			return _G.OPTS.scroll.step .. "\x19"
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("x", "<ScrollWheelDown>", function()
			return term_visual_scroll_down(bufnr)
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("x", "<ScrollWheelUp>", function()
			return _G.OPTS.scroll.step .. "\x19"
		end, { buffer = bufnr, expr = true, silent = true })

		-- Fast Ctrl-Scroll handlers
		vim.keymap.set("t", "<C-ScrollWheelUp>", function()
			if vim.b[bufnr].terminal_altscreen then
				return "<C-ScrollWheelUp>"
			end
			local fast_step = get_fast_scroll_step()
			return vim.api.nvim_replace_termcodes("<C-\\><C-n>" .. fast_step .. "<C-y>", true, false, true)
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("t", "<C-ScrollWheelDown>", function()
			if vim.b[bufnr].terminal_altscreen then
				return "<C-ScrollWheelDown>"
			end
			return ""
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("n", "<C-ScrollWheelDown>", function()
			return term_scroll_down(bufnr, get_fast_scroll_step())
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("n", "<C-ScrollWheelUp>", function()
			if vim.b[bufnr].terminal_altscreen then
				return "<C-ScrollWheelUp>"
			end
			return term_scroll_up(bufnr, get_fast_scroll_step())
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("x", "<C-ScrollWheelDown>", function()
			return term_visual_scroll_down(bufnr, get_fast_scroll_step())
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("x", "<C-ScrollWheelUp>", function()
			return term_scroll_up(bufnr, get_fast_scroll_step())
		end, { buffer = bufnr, expr = true, silent = true })

		vim.keymap.set("x", "y", '"+y', { buffer = bufnr, silent = true, desc = "Copy selection to clipboard" })
		vim.keymap.set("x", "Y", '"+y', { buffer = bufnr, silent = true, desc = "Copy selection to clipboard" })
		vim.keymap.set("x", "<C-S-c>", '"+y', { buffer = bufnr, silent = true, desc = "Copy selection to clipboard" })
		vim.keymap.set("x", "<Esc>", "<Esc>", { buffer = bufnr, silent = true, desc = "Cancel selection" })

		local function term_paste()
			if vim.b[bufnr].is_pager or not vim.b[bufnr].terminal_job_id then
				return
			end
			local text = vim.fn.getreg("+")
			if text == "" then
				return
			end
			text = strip_trailing_newlines(text)
			local m = vim.api.nvim_get_mode().mode
			if m:match("^[vV\22sS\19]") then
				vim.api.nvim_feedkeys("\27", "nx", false)
			end
			vim.api.nvim_paste(text, false, -1)
			if vim.api.nvim_get_mode().mode ~= "t" then
				vim.cmd("startinsert")
			end
		end

		vim.keymap.set({ "t", "n", "v" }, "<C-S-v>", term_paste, { buffer = bufnr, silent = true })
		vim.keymap.set({ "t", "n", "v" }, "<S-Insert>", term_paste, { buffer = bufnr, silent = true })

		local mouse_events = {
			"<C-LeftMouse>",
			"<C-S-LeftMouse>",
			"<C-LeftDrag>",
			"<C-S-LeftDrag>",
			"<C-LeftRelease>",
			"<C-S-LeftRelease>",
		}
		local standard_events = {
			"<LeftMouse>",
			"<LeftMouse>",
			"<LeftDrag>",
			"<LeftDrag>",
			"<LeftRelease>",
			"<LeftRelease>",
		}
		for i, event in ipairs(mouse_events) do
			vim.keymap.set({ "n", "v", "t" }, event, standard_events[i], { buffer = bufnr, silent = true })
		end

		vim.keymap.set(
			"n",
			"!nos",
			":Hh<CR>",
			{ buffer = bufnr, desc = "Open nos terminal", noremap = true, silent = true }
		)
	end,
})

-- === OPEN NOS TERMINAL COMMAND ===
local function open_nos_terminal()
	vim.cmd("tab term tmux new-session -s my-tui 'tmux set-option status off; nos; tmux kill-session -t my-tui'")
	vim.b.auto_terminal_mode = true
	vim.cmd("startinsert")
end

vim.api.nvim_create_user_command("Hh", open_nos_terminal, { desc = "Open `nos` in a smart terminal" })
vim.keymap.set("n", "!nos", ":Hh<CR>", { desc = "Open nos terminal", noremap = true, silent = true })

-- === SAFE OVERRIDE FOR BUGGY UPSTREAM OSC 133 TERMREQUEST ===
local nvim_terminal_prompt_ns = vim.api.nvim_create_namespace("nvim.terminal.prompt")
local ok_au, augroup_term = pcall(vim.api.nvim_create_augroup, "nvim.terminal", { clear = false })
if ok_au then
	local autocmds = vim.api.nvim_get_autocmds({ group = augroup_term, event = "TermRequest" })
	for _, ac in ipairs(autocmds) do
		if ac.desc and ac.desc:match("OSC 133") then
			pcall(vim.api.nvim_del_autocmd, ac.id)
		end
	end

	vim.api.nvim_create_autocmd("TermRequest", {
		group = augroup_term,
		desc = "Mark shell prompts indicated by OSC 133 sequences for navigation (safe)",
		callback = function(ev)
			if ev.data and ev.data.sequence and string.match(ev.data.sequence, "^\027]133;A") then
				local lnum = ev.data.cursor and ev.data.cursor[1]
				if lnum and lnum >= 1 and vim.api.nvim_buf_is_valid(ev.buf) then
					local line_count = vim.api.nvim_buf_line_count(ev.buf)
					if lnum <= line_count then
						pcall(
							vim.api.nvim_buf_set_extmark,
							ev.buf,
							nvim_terminal_prompt_ns,
							lnum - 1,
							0,
							{ right_gravity = false }
						)
					end
				end
			end
		end,
	})
end

-- === TERMINAL AUTOMATIC SCROLLBACK PRUNING (VIEW-PRESERVING) ===
vim.api.nvim_create_autocmd({ "TextChangedT", "TextChanged" }, {
	pattern = "term://*",
	callback = function(args)
		local bufnr = args.buf
		if not vim.api.nvim_buf_is_valid(bufnr) then
			return
		end

		local line_count = vim.api.nvim_buf_line_count(bufnr)
		local opts_term = _G.OPTS and _G.OPTS.terminal
		if not (opts_term and opts_term.prune_threshold and line_count > opts_term.prune_threshold) then
			return
		end

		local prune_to = opts_term.pruned_history or 5000
		local max_scbk = opts_term.max_scrollback or 100000

		-- Snapshot view and bottom-following state of every window displaying this buffer
		local win_views = {}
		for _, win in ipairs(vim.api.nvim_list_wins()) do
			if vim.api.nvim_win_is_valid(win) and vim.api.nvim_win_get_buf(win) == bufnr then
				local view = vim.api.nvim_win_call(win, vim.fn.winsaveview)
				local win_h = vim.api.nvim_win_get_height(win)
				local mode_str = (win == vim.api.nvim_get_current_win()) and vim.api.nvim_get_mode().mode or ""
				local is_at_bottom = (
					mode_str == "t"
					or (view.topline > line_count - win_h and not mode_str:match("[vV\22]"))
				)
				win_views[win] = { view = view, is_at_bottom = is_at_bottom, win_h = win_h }
			end
		end

		-- Synchronous scrollback pruning
		vim.bo[bufnr].scrollback = prune_to
		vim.bo[bufnr].scrollback = max_scbk

		local new_line_count = vim.api.nvim_buf_line_count(bufnr)
		local actual_deleted = line_count - new_line_count

		if actual_deleted > 0 then
			for win, data in pairs(win_views) do
				if vim.api.nvim_win_is_valid(win) then
					vim.api.nvim_win_call(win, function()
						if data.is_at_bottom then
							local new_topline = math.max(1, new_line_count - data.win_h + 1)
							vim.fn.winrestview({ topline = new_topline, lnum = new_line_count, col = 0 })
						else
							local old_topline = data.view.topline
							local old_lnum = data.view.lnum
							if old_topline > actual_deleted then
								local new_topline = old_topline - actual_deleted
								local new_lnum = math.max(1, old_lnum - actual_deleted)
								vim.fn.winrestview({ topline = new_topline, lnum = new_lnum, col = data.view.col })
							else
								vim.fn.winrestview({ topline = 1, lnum = 1, col = 0 })
							end
						end
					end)

					if vim.w[win].saved_term_view then
						local sv = vim.w[win].saved_term_view
						if sv.topline > actual_deleted then
							sv.topline = sv.topline - actual_deleted
							sv.lnum = math.max(1, sv.lnum - actual_deleted)
						else
							sv.topline = 1
							sv.lnum = 1
						end
					end
				end
			end
		end
	end,
})
