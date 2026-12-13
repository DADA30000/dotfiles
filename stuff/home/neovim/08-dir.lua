-- ============================================================================
-- BUILT-IN DIRECTORY BROWSER (Neovim 0.13 nvim.dir) WITH NETRW-STYLE UX
-- ============================================================================
local api = vim.api
local fs = vim.fs
local uv = vim.uv

local ns = api.nvim_create_namespace("user_nvim_dir_ui")
local augroup = api.nvim_create_augroup("UserNvimDir", { clear = true })

local state = {
	show_banner = true,
	sort_by = "name", -- "name" | "time" | "size"
	sort_reverse = false,
	hide_mode = 0, -- 0: show all, 1: hide dotfiles, 2: show only dotfiles
	list_style = "thin", -- "thin" | "long"
	quickhelp_idx = 1,
	marked = {}, -- { [abs_path] = true }
	target_dir = nil, -- string?
	bookmarks = {}, -- string[]
	history = {}, -- string[]
	history_idx = 0,
	navigating_history = false,
	help_win = nil,
}

local QUICK_HELP = {
	"?:help  -:up  D:delete  R:rename  s:sort-by  r:reverse  x:open",
	"(create)  %:file  d:directory  <C-l>:refresh  I:banner  i:style",
	"(splits)  o:horiz  v:vert  t:tab  p:preview  P:prev-win",
	"(filter/info)  gh:dotfiles  a:hide-mode  qf:file info  cd:set cwd",
	"(marks)  mf:mark  mF:unmark-dir  mu:unmark-all  mt:target  mc:copy  mm:move",
	"(bookmarks/hist)  mb:make  mB:delete  qb:list  gb:go to  u:back  U:fwd",
}

-- ----------------------------------------------------------------------------
-- Helpers
-- ----------------------------------------------------------------------------
local function dir_mod()
	return require("nvim.dir")
end

local function dir_fs()
	return require("nvim.dir.fs")
end

local function normalize_path(path)
	return dir_fs().normalize(path)
end

local function cur_dir(buf)
	buf = buf or api.nvim_get_current_buf()
	return normalize_path(api.nvim_buf_get_name(buf))
end

local function format_size(size)
	if not size then
		return "?"
	end
	local units = { "B", "K", "M", "G", "T" }
	local val = size
	local idx = 1
	while val >= 1024 and idx < #units do
		val = val / 1024
		idx = idx + 1
	end
	if idx == 1 then
		return string.format("%d%s", val, units[idx])
	end
	return string.format("%.1f%s", val, units[idx])
end

local function format_mode(mode)
	if not mode then
		return "--------- "
	end
	local bits = { "r", "w", "x" }
	local out = {}
	for i = 8, 0, -1 do
		local bit_set = math.floor(mode / (2 ^ i)) % 2 == 1
		out[#out + 1] = bit_set and bits[3 - (i % 3)] or "-"
	end
	return table.concat(out)
end

local function entry_line_text(name, is_dir)
	return name:gsub("\n", "\0") .. (is_dir and "/" or "")
end

local function get_entry_at_line(buf, lnum)
	local banner_cnt = vim.b[buf].dir_banner_cnt or 0
	if lnum <= banner_cnt then
		return nil
	end
	local line = api.nvim_buf_get_lines(buf, lnum - 1, lnum, false)[1]
	if not line or line == "" then
		return nil
	end
	local dir = cur_dir(buf)
	if line == "../" then
		return {
			name = "..",
			dir = true,
			is_parent = true,
			path = fs.dirname(dir),
			raw = line,
		}
	end
	local is_dir = line:sub(-1) == "/"
	local raw_name = is_dir and line:sub(1, -2) or line
	if raw_name == "" then
		return nil
	end
	local name = raw_name:gsub("%z", "\n")
	return {
		name = name,
		dir = is_dir,
		is_parent = false,
		path = normalize_path(fs.joinpath(dir, name)),
		raw = line,
	}
end

local function get_current_entry(buf)
	buf = buf or api.nvim_get_current_buf()
	local lnum = api.nvim_win_get_cursor(0)[1]
	return get_entry_at_line(buf, lnum)
end

local function select_line_exact(buf, raw_line)
	if not raw_line or not api.nvim_buf_is_valid(buf) then
		return false
	end
	local banner_cnt = vim.b[buf].dir_banner_cnt or 0
	local lines = api.nvim_buf_get_lines(buf, banner_cnt, -1, false)
	for i, l in ipairs(lines) do
		if l == raw_line then
			api.nvim_win_set_cursor(0, { banner_cnt + i, 0 })
			return true
		end
	end
	return false
end

local function clamp_cursor_below_banner(buf)
	local banner_cnt = vim.b[buf].dir_banner_cnt or 0
	local total = api.nvim_buf_line_count(buf)
	if total <= banner_cnt then
		return
	end
	local row = api.nvim_win_get_cursor(0)[1]
	if row <= banner_cnt then
		api.nvim_win_set_cursor(0, { banner_cnt + 1, 0 })
	end
end

local function reload_preserving_entry(buf, preferred_raw)
	buf = buf or api.nvim_get_current_buf()
	local entry = not preferred_raw and get_current_entry(buf) or nil
	local target_raw = preferred_raw or (entry and entry.raw)
	dir_mod()._reload(buf)
	if api.nvim_get_current_buf() == buf then
		if not select_line_exact(buf, target_raw) then
			clamp_cursor_below_banner(buf)
		end
	end
end

local function record_history(dir)
	if state.navigating_history then
		return
	end
	if state.history[state.history_idx] == dir then
		return
	end
	-- Drop forward branch when navigating to a new directory
	for i = #state.history, state.history_idx + 1, -1 do
		state.history[i] = nil
	end
	state.history[#state.history + 1] = dir
	state.history_idx = #state.history
end

local function open_path_in_cmd(path, cmd, mods)
	api.nvim_cmd({
		cmd = cmd,
		args = { path },
		mods = mods or {},
		magic = { file = false, bar = false },
	}, {})
	local buf = api.nvim_get_current_buf()
	if vim.fn.isdirectory(path) == 1 then
		if vim.b[buf].nvim_dir ~= nil then
			dir_mod()._reload(buf)
		else
			dir_mod().try_open(buf, path)
		end
	end
end

local function copy_recursive(src, dst)
	local lstat, lerr = uv.fs_lstat(src)
	if not lstat then
		return false, lerr or ("cannot stat " .. src)
	end
	if lstat.type == "link" then
		local target, rerr = uv.fs_readlink(src)
		if not target then
			return false, rerr
		end
		local ok, serr = uv.fs_symlink(target, dst)
		if not ok then
			return false, serr
		end
		return true
	end
	if lstat.type == "directory" then
		if vim.fn.mkdir(dst, "p") == 0 and vim.fn.isdirectory(dst) == 0 then
			return false, "failed to create directory " .. dst
		end
		for name, _, derr in fs.dir(src, { err = true, plain = true }) do
			if derr then
				return false, derr
			end
			local ok, cerr = copy_recursive(fs.joinpath(src, name), fs.joinpath(dst, name))
			if not ok then
				return false, cerr
			end
		end
		return true
	end
	local ok, cerr = uv.fs_copyfile(src, dst)
	if not ok then
		return false, cerr
	end
	return true
end

local function move_path(src, dst)
	local ok, err = uv.fs_rename(src, dst)
	if ok then
		return true
	end
	-- Cross-device fallback (EXDEV)
	local cok, cerr = copy_recursive(src, dst)
	if not cok then
		return false, cerr or err
	end
	vim.fs.rm(src, { recursive = true, force = true })
	return true
end

local function get_marked_list()
	local list = {}
	for path, is_marked in pairs(state.marked) do
		if is_marked then
			if uv.fs_lstat(path) then
				list[#list + 1] = path
			else
				state.marked[path] = nil
			end
		end
	end
	table.sort(list)
	return list
end

-- ----------------------------------------------------------------------------
-- Highlights & Extmarks
-- ----------------------------------------------------------------------------
local function apply_decorations(buf, dir, banner_cnt, qh_lnum, entries)
	api.nvim_buf_clear_namespace(buf, ns, 0, -1)

	-- Banner highlights (matches netrw syntax: Comment base, subtle value/quick-help accents)
	local function hl_span(row, col, end_col, group)
		if end_col > col then
			api.nvim_buf_set_extmark(buf, ns, row, col, {
				end_col = end_col,
				hl_group = group,
				priority = 110,
			})
		end
	end

	if banner_cnt > 0 then
		for i = 0, banner_cnt - 1 do
			local line = api.nvim_buf_get_lines(buf, i, i + 1, false)[1] or ""
			if qh_lnum and (i + 1) == qh_lnum then
				local body_start = line:match('^"%s+Quick Help:%s+()')
				if body_start then
					hl_span(i, 0, body_start - 1, "Comment")
					local pos = body_start
					while pos <= #line do
						local next_nonspace = line:match("%s*()", pos)
						pos = next_nonspace or (#line + 1)
						if pos > #line then
							break
						end
						if line:sub(pos, pos) == "(" then
							local ts, te = line:find("^%b()", pos)
							if ts then
								hl_span(i, ts - 1, te, "Number")
								pos = te + 1
							else
								pos = pos + 1
							end
						else
							local ks, ke = line:find("^[^%s:]+", pos)
							if ks and line:sub(ke + 1, ke + 1) == ":" then
								hl_span(i, ks - 1, ke, "Function")
								hl_span(i, ke, ke + 1, "Delimiter")
								local next_sep = line:find("  ", ke + 2, true)
								pos = next_sep and (next_sep + 2) or (#line + 1)
							else
								local _, we = line:find("^%S+", pos)
								pos = we and (we + 1) or (#line + 1)
							end
						end
					end
				else
					hl_span(i, 0, #line, "Comment")
				end
			else
				local val_start = line:match('^"%s+Sorted by%s+()')
					or line:match('^"%s+Copy/Move Tgt:%s+()')
					or line:match('^"%s+Hiding:%s+()')
					or line:match('^"%s+Showing:%s+()')
				if val_start then
					hl_span(i, 0, val_start - 1, "Comment")
					hl_span(i, val_start - 1, #line, "Statement")
				else
					hl_span(i, 0, #line, "Comment")
				end
			end
		end
	end

	-- Compute padding width for long listing
	local max_len = 0
	if state.list_style == "long" then
		for _, item in ipairs(entries) do
			if #item.raw > max_len then
				max_len = #item.raw
			end
		end
		max_len = math.min(math.max(max_len, 24), 48)
	end

	local offset = banner_cnt + (vim.b[buf].dir_has_parent and 1 or 0)
	for idx, item in ipairs(entries) do
		local row = offset + idx - 1
		local virt = {}

		if state.list_style == "long" then
			local st = item.stat or uv.fs_lstat(item.path)
			local pad = string.rep(" ", math.max(2, max_len - #item.raw + 2))
			local mode_str = st and format_mode(st.mode) or "---------"
			local size_str = string.format("%7s", st and format_size(st.size) or "?")
			local mtime_str = st and st.mtime and os.date("%Y-%m-%d %H:%M", st.mtime.sec) or "----" 
			virt[#virt + 1] = { pad .. mode_str .. "  " .. size_str .. "  " .. mtime_str, "Comment" }
		end

		if state.marked[item.path] then
			api.nvim_buf_set_extmark(buf, ns, row, 0, {
				end_col = #item.raw,
				hl_group = "Search",
				priority = 120,
			})
			virt[#virt + 1] = { "  [marked]", "WarningMsg" }
		end

		if #virt > 0 then
			api.nvim_buf_set_extmark(buf, ns, row, 0, {
				virt_text = virt,
				virt_text_pos = "eol",
			})
		end
	end
end

-- ----------------------------------------------------------------------------
-- DirReadPost: Filter, Sort, Prepend Banner & ../
-- ----------------------------------------------------------------------------
api.nvim_create_autocmd("User", {
	group = augroup,
	pattern = "DirReadPost",
	callback = function(ev)
		local buf = ev.buf
		local dir = cur_dir(buf)
		record_history(dir)

		local raw_lines = api.nvim_buf_get_lines(buf, 0, -1, false)
		local need_stat = state.sort_by ~= "name" or state.list_style == "long"
		local entries = {}

		for _, line in ipairs(raw_lines) do
			if line ~= "" then
				local is_dir = line:sub(-1) == "/"
				local raw_name = is_dir and line:sub(1, -2) or line
				local name = raw_name:gsub("%z", "\n")
				local is_dot = name:sub(1, 1) == "."
				local keep = true
				if state.hide_mode == 1 and is_dot then
					keep = false
				elseif state.hide_mode == 2 and not is_dot then
					keep = false
				end
				if keep then
					local path = normalize_path(fs.joinpath(dir, name))
					local st = need_stat and (uv.fs_stat(path) or uv.fs_lstat(path)) or nil
					entries[#entries + 1] = {
						raw = line,
						name = name,
						dir = is_dir,
						path = path,
						stat = st,
					}
				end
			end
		end

		table.sort(entries, function(a, b)
			if a.dir ~= b.dir then
				return a.dir
			end
			local less
			if state.sort_by == "time" then
				local ta = (a.stat and a.stat.mtime and a.stat.mtime.sec) or 0
				local tb = (b.stat and b.stat.mtime and b.stat.mtime.sec) or 0
				if ta ~= tb then
					less = ta > tb -- newest first by default
				else
					less = a.name < b.name
				end
			elseif state.sort_by == "size" then
				local sa = (a.stat and a.stat.size) or 0
				local sb = (b.stat and b.stat.size) or 0
				if sa ~= sb then
					less = sa > sb -- largest first by default
				else
					less = a.name < b.name
				end
			else
				less = a.name < b.name
			end
			if state.sort_reverse then
				return not less
			end
			return less
		end)

		local out = {}
		local banner_cnt = 0
		local qh_lnum = nil

		if state.show_banner then
			local sort_label = state.sort_by .. (state.sort_reverse and " reversed" or "")
			out[#out + 1] = '" ============================================================================'
			out[#out + 1] = '"   ' .. dir
			out[#out + 1] = '"   Sorted by      ' .. sort_label
			if state.target_dir then
				out[#out + 1] = '"   Copy/Move Tgt: ' .. state.target_dir
			end
			if state.hide_mode == 1 then
				out[#out + 1] = '"   Hiding:        dotfiles'
			elseif state.hide_mode == 2 then
				out[#out + 1] = '"   Showing:       dotfiles only'
			end
			qh_lnum = #out + 1
			out[#out + 1] = '"   Quick Help:    ' .. QUICK_HELP[state.quickhelp_idx]
			out[#out + 1] = '" ============================================================================'
			banner_cnt = #out
		end

		local has_parent = dir ~= "/"
		if has_parent then
			out[#out + 1] = "../"
		end

		for _, item in ipairs(entries) do
			out[#out + 1] = item.raw
		end

		vim.b[buf].dir_banner_cnt = banner_cnt
		vim.b[buf].dir_quickhelp_lnum = qh_lnum
		vim.b[buf].dir_has_parent = has_parent
		vim.b[buf].dir_entries = entries

		api.nvim_buf_set_lines(buf, 0, -1, false, out)
		apply_decorations(buf, dir, banner_cnt, qh_lnum, entries)

		-- Place cursor on first real entry on initial open
		if api.nvim_get_current_buf() == buf and #out > banner_cnt then
			local row = api.nvim_win_get_cursor(0)[1]
			if row <= banner_cnt then
				api.nvim_win_set_cursor(0, { banner_cnt + 1, 0 })
			end
		end
	end,
})

-- ----------------------------------------------------------------------------
-- Quick Help Floating Reference (triggered by ?, NO <F1>)
-- ----------------------------------------------------------------------------
local function close_help_win()
	if state.help_win and api.nvim_win_is_valid(state.help_win) then
		api.nvim_win_close(state.help_win, true)
	end
	state.help_win = nil
end

local function toggle_quick_help()
	if state.help_win and api.nvim_win_is_valid(state.help_win) then
		close_help_win()
		return
	end

	local lines = {
		" Directory Browser Quick Help (press q, <Esc>, or ? to close)",
		" ==============================================================",
		" Navigation & Opening:",
		"   <CR>   Open file/dir (on Quick Help line: cycle hint)",
		"   -      Go up to parent directory (1- opens global cwd)",
		"   o      Open in horizontal split",
		"   v      Open in vertical split",
		"   t      Open in new tab",
		"   p      Preview file in preview window (toggle)",
		"   P      Open in previous window",
		"   x      Open with system application (xdg-open)",
		"   cd     Set working directory (:cd) to current directory",
		"   u / U  Go back / forward in directory history",
		"",
		" Files & Directories:",
		"   %      Create and edit new file",
		"   d      Create new directory",
		"   R      Rename file or directory under cursor",
		"   D/<Del> Delete marked files, visual selection, or entry",
		"   qf     Show file info (permissions, size, mtime, link)",
		"",
		" View, Sorting & Filtering:",
		"   <C-l>  Refresh directory listing",
		"   I      Toggle top banner",
		"   s      Cycle sort (name -> time -> size)",
		"   r      Reverse sort order",
		"   gh     Toggle hiding dotfiles",
		"   a      Cycle hide mode (all -> hide dots -> only dots)",
		"   i      Toggle thin / long listing style",
		"",
		" Marks & Batch Operations:",
		"   mf     Mark / unmark file (normal or visual)",
		"   mF     Unmark all files in current directory",
		"   mu     Unmark all files globally",
		"   mt     Set copy/move target (dir under cursor or cwd)",
		"   mc     Copy marked files (or entry) to target directory",
		"   mm     Move marked files (or entry) to target directory",
		"",
		" Bookmarks:",
		"   mb     Bookmark current directory",
		"   mB     Delete bookmark (current dir or [count])",
		"   qb     List bookmarks and directory history",
		"   gb     Go to bookmark ([count] or prompt)",
	}

	local hbuf = api.nvim_create_buf(false, true)
	api.nvim_buf_set_lines(hbuf, 0, -1, false, lines)
	vim.bo[hbuf].modifiable = false
	vim.bo[hbuf].bufhidden = "wipe"
	vim.bo[hbuf].filetype = "help"

	local width = 66
	local height = math.min(#lines, math.max(10, vim.o.lines - 6))
	local row = math.max(1, math.floor((vim.o.lines - height) / 2) - 1)
	local col = math.max(1, math.floor((vim.o.columns - width) / 2))

	state.help_win = api.nvim_open_win(hbuf, true, {
		relative = "editor",
		width = width,
		height = height,
		row = row,
		col = col,
		style = "minimal",
		border = "rounded",
		title = " Quick Help ",
		title_pos = "center",
	})

	for _, key in ipairs({ "q", "<Esc>", "?" }) do
		vim.keymap.set("n", key, close_help_win, { buffer = hbuf, silent = true, nowait = true })
	end
end

-- ----------------------------------------------------------------------------
-- Directory Buffer Actions
-- ----------------------------------------------------------------------------
local function smart_open(buf)
	local lnum = api.nvim_win_get_cursor(0)[1]
	local banner_cnt = vim.b[buf].dir_banner_cnt or 0
	if lnum <= banner_cnt then
		if lnum == vim.b[buf].dir_quickhelp_lnum then
			state.quickhelp_idx = (state.quickhelp_idx % #QUICK_HELP) + 1
			dir_mod()._reload(buf)
		end
		return
	end
	local entry = get_entry_at_line(buf, lnum)
	if not entry then
		return
	end
	if entry.is_parent then
		dir_mod()._open_parent()
		return
	end
	dir_mod()._open_entry()
end

local function open_in_split(buf, split_cmd)
	local entry = get_current_entry(buf)
	if not entry then
		return
	end
	open_path_in_cmd(entry.path, split_cmd)
end

local function preview_entry(buf)
	local entry = get_current_entry(buf)
	if not entry or entry.dir then
		if entry and entry.dir then
			vim.notify("dir: cannot preview a directory", vim.log.levels.INFO)
		end
		return
	end
	-- If preview window is already showing this file, close it (toggle)
	for _, win in ipairs(api.nvim_tabpage_list_wins(0)) do
		if vim.wo[win].previewwindow then
			local pbuf = api.nvim_win_get_buf(win)
			if normalize_path(api.nvim_buf_get_name(pbuf)) == entry.path then
				vim.cmd("pclose")
				return
			end
		end
	end
	api.nvim_cmd({
		cmd = "pedit",
		args = { entry.path },
		magic = { file = false, bar = false },
	}, {})
end

local function open_in_prev_win(buf)
	local entry = get_current_entry(buf)
	if not entry then
		return
	end
	local cur_win = api.nvim_get_current_win()
	vim.cmd("wincmd p")
	if api.nvim_get_current_win() == cur_win then
		open_path_in_cmd(entry.path, "vsplit")
	else
		open_path_in_cmd(entry.path, "edit")
	end
end

local function create_file(buf)
	local dir = cur_dir(buf)
	local name = vim.fn.input("New file: ")
	if not name or name == "" then
		return
	end
	local full = normalize_path(fs.joinpath(dir, name))
	local parent = fs.dirname(full)
	if parent and vim.fn.isdirectory(parent) == 0 then
		vim.fn.mkdir(parent, "p")
	end
	open_path_in_cmd(full, "edit")
end

local function create_dir(buf)
	local dir = cur_dir(buf)
	local name = vim.fn.input("New directory: ")
	if not name or name == "" then
		return
	end
	name = name:gsub("/+$", "")
	if name == "" then
		return
	end
	local full = normalize_path(fs.joinpath(dir, name))
	if vim.fn.mkdir(full, "p") == 0 and vim.fn.isdirectory(full) == 0 then
		vim.notify("dir: failed to create " .. full, vim.log.levels.ERROR)
		return
	end
	local top = name:match("^([^/]+)") or name
	reload_preserving_entry(buf, entry_line_text(top, true))
end

local function rename_entry(buf)
	local entry = get_current_entry(buf)
	if not entry or entry.is_parent then
		return
	end
	local dir = cur_dir(buf)
	local new_name = vim.fn.input("Rename to: ", entry.name)
	if not new_name or new_name == "" or new_name == entry.name then
		return
	end
	new_name = new_name:gsub("/+$", "")
	local dst = normalize_path(fs.joinpath(dir, new_name))
	local dst_parent = fs.dirname(dst)
	if dst_parent and vim.fn.isdirectory(dst_parent) == 0 then
		vim.fn.mkdir(dst_parent, "p")
	end
	local ok, err = uv.fs_rename(entry.path, dst)
	if not ok then
		vim.notify("dir: rename failed: " .. tostring(err), vim.log.levels.ERROR)
		return
	end
	if state.marked[entry.path] then
		state.marked[entry.path] = nil
		state.marked[dst] = true
	end
	reload_preserving_entry(buf, entry_line_text(fs.basename(dst), entry.dir))
end

local function delete_targets(buf, targets)
	if #targets == 0 then
		return
	end
	local prompt
	if #targets == 1 then
		prompt = string.format("Delete '%s'?", fs.basename(targets[1]))
	else
		prompt = string.format("Delete %d items?", #targets)
	end
	if vim.fn.confirm(prompt, "&Yes\n&No", 2) ~= 1 then
		return
	end
	local errors = {}
	for _, path in ipairs(targets) do
		local ok, err = pcall(vim.fs.rm, path, { recursive = true, force = true })
		if ok then
			state.marked[path] = nil
		else
			errors[#errors + 1] = tostring(err)
		end
	end
	if #errors > 0 then
		vim.notify("dir: delete error: " .. table.concat(errors, "; "), vim.log.levels.ERROR)
	end
	dir_mod()._reload(buf)
	clamp_cursor_below_banner(buf)
end

local function delete_normal(buf)
	local marked = get_marked_list()
	if #marked > 0 then
		delete_targets(buf, marked)
		return
	end
	local entry = get_current_entry(buf)
	if not entry or entry.is_parent then
		return
	end
	delete_targets(buf, { entry.path })
end

local function delete_visual(buf)
	local start_l = vim.fn.line("v")
	local end_l = vim.fn.line(".")
	if start_l > end_l then
		start_l, end_l = end_l, start_l
	end
	api.nvim_feedkeys(api.nvim_replace_termcodes("<Esc>", true, false, true), "nx", false)
	local targets = {}
	for l = start_l, end_l do
		local entry = get_entry_at_line(buf, l)
		if entry and not entry.is_parent then
			targets[#targets + 1] = entry.path
		end
	end
	delete_targets(buf, targets)
end

local function show_file_info(buf)
	local entry = get_current_entry(buf)
	if not entry then
		return
	end
	local st, err = uv.fs_lstat(entry.path)
	if not st then
		vim.notify("dir: " .. tostring(err), vim.log.levels.ERROR)
		return
	end
	local link_str = ""
	if st.type == "link" then
		local target = uv.fs_readlink(entry.path)
		if target then
			link_str = " -> " .. target
		end
	end
	local mtime = st.mtime and os.date("%Y-%m-%d %H:%M:%S", st.mtime.sec) or "?"
	vim.notify(
		string.format(
			"%s%s  [%s]  %s  %s (%d B)  %s",
			entry.name,
			link_str,
			st.type,
			format_mode(st.mode),
			format_size(st.size),
			st.size or 0,
			mtime
		),
		vim.log.levels.INFO
	)
end

local function refresh_decorations(buf)
	apply_decorations(
		buf,
		cur_dir(buf),
		vim.b[buf].dir_banner_cnt or 0,
		vim.b[buf].dir_quickhelp_lnum,
		vim.b[buf].dir_entries or {}
	)
end

local function mark_toggle_normal(buf)
	local entry = get_current_entry(buf)
	if not entry or entry.is_parent then
		return
	end
	if state.marked[entry.path] then
		state.marked[entry.path] = nil
	else
		state.marked[entry.path] = true
	end
	refresh_decorations(buf)
end

local function mark_toggle_visual(buf)
	local start_l = vim.fn.line("v")
	local end_l = vim.fn.line(".")
	if start_l > end_l then
		start_l, end_l = end_l, start_l
	end
	api.nvim_feedkeys(api.nvim_replace_termcodes("<Esc>", true, false, true), "nx", false)
	for l = start_l, end_l do
		local entry = get_entry_at_line(buf, l)
		if entry and not entry.is_parent then
			if state.marked[entry.path] then
				state.marked[entry.path] = nil
			else
				state.marked[entry.path] = true
			end
		end
	end
	refresh_decorations(buf)
end

local function set_mark_target(buf)
	local entry = get_current_entry(buf)
	if entry and entry.dir and not entry.is_parent then
		state.target_dir = entry.path
	else
		state.target_dir = cur_dir(buf)
	end
	reload_preserving_entry(buf)
	vim.notify("Copy/Move target: " .. state.target_dir, vim.log.levels.INFO)
end

local function copy_or_move_marked(buf, is_move)
	if not state.target_dir or vim.fn.isdirectory(state.target_dir) == 0 then
		vim.notify("dir: set target directory first with mt", vim.log.levels.WARN)
		return
	end
	local items = get_marked_list()
	if #items == 0 then
		local entry = get_current_entry(buf)
		if not entry or entry.is_parent then
			vim.notify("dir: no files marked", vim.log.levels.WARN)
			return
		end
		items = { entry.path }
	end

	local verb = is_move and "Moved" or "Copied"
	local done = 0
	for _, src in ipairs(items) do
		local dst = normalize_path(fs.joinpath(state.target_dir, fs.basename(src)))
		if src == dst then
			vim.notify("dir: skipped (same path): " .. src, vim.log.levels.WARN)
		else
			local proceed = true
			if uv.fs_lstat(dst) then
				proceed = vim.fn.confirm("Overwrite '" .. dst .. "'?", "&Yes\n&No", 2) == 1
				if proceed then
					vim.fs.rm(dst, { recursive = true, force = true })
				end
			end
			if proceed then
				local ok, err
				if is_move then
					ok, err = move_path(src, dst)
				else
					ok, err = copy_recursive(src, dst)
				end
				if ok then
					done = done + 1
					state.marked[src] = nil
				else
					vim.notify("dir: " .. tostring(err), vim.log.levels.ERROR)
				end
			end
		end
	end
	if done > 0 then
		vim.notify(string.format("%s %d item(s) to %s", verb, done, state.target_dir), vim.log.levels.INFO)
	end
	dir_mod()._reload(buf)
	clamp_cursor_below_banner(buf)
end

local function history_step(delta)
	local next_idx = state.history_idx + delta
	if next_idx < 1 or next_idx > #state.history then
		vim.notify(delta < 0 and "dir: at oldest history entry" or "dir: at newest history entry", vim.log.levels.INFO)
		return
	end
	local target = state.history[next_idx]
	if vim.fn.isdirectory(target) == 0 then
		vim.notify("dir: directory no longer exists: " .. target, vim.log.levels.WARN)
		return
	end
	state.history_idx = next_idx
	state.navigating_history = true
	local ok, err = pcall(open_path_in_cmd, target, "edit")
	state.navigating_history = false
	if not ok then
		vim.notify("dir: " .. tostring(err), vim.log.levels.ERROR)
	end
end

local function bookmark_add(buf)
	local dir = cur_dir(buf)
	for idx, bm in ipairs(state.bookmarks) do
		if bm == dir then
			vim.notify(string.format("Already bookmarked [%d]: %s", idx, dir), vim.log.levels.INFO)
			return
		end
	end
	state.bookmarks[#state.bookmarks + 1] = dir
	vim.notify(string.format("Bookmarked [%d]: %s", #state.bookmarks, dir), vim.log.levels.INFO)
end

local function bookmark_del(buf)
	local count = vim.v.count
	if count > 0 then
		if state.bookmarks[count] then
			local removed = table.remove(state.bookmarks, count)
			vim.notify("Removed bookmark: " .. removed, vim.log.levels.INFO)
		else
			vim.notify("dir: no bookmark #" .. count, vim.log.levels.WARN)
		end
		return
	end
	local dir = cur_dir(buf)
	for idx, bm in ipairs(state.bookmarks) do
		if bm == dir then
			table.remove(state.bookmarks, idx)
			vim.notify("Removed bookmark: " .. dir, vim.log.levels.INFO)
			return
		end
	end
	vim.notify("dir: current directory is not bookmarked", vim.log.levels.INFO)
end

local function bookmark_list()
	local lines = { "Bookmarks:" }
	if #state.bookmarks == 0 then
		lines[#lines + 1] = "  (none)"
	else
		for i, bm in ipairs(state.bookmarks) do
			lines[#lines + 1] = string.format("  [%d] %s", i, bm)
		end
	end
	lines[#lines + 1] = "History:"
	if #state.history == 0 then
		lines[#lines + 1] = "  (none)"
	else
		for i, h in ipairs(state.history) do
			local marker = (i == state.history_idx) and "*" or " "
			lines[#lines + 1] = string.format(" %s[%d] %s", marker, i, h)
		end
	end
	vim.notify(table.concat(lines, "\n"), vim.log.levels.INFO)
end

local function bookmark_goto()
	if #state.bookmarks == 0 then
		vim.notify("dir: no bookmarks set (use mb to add)", vim.log.levels.INFO)
		return
	end
	local count = vim.v.count
	if count > 0 then
		local bm = state.bookmarks[count]
		if bm and vim.fn.isdirectory(bm) == 1 then
			open_path_in_cmd(bm, "edit")
		else
			vim.notify("dir: invalid bookmark #" .. count, vim.log.levels.WARN)
		end
		return
	end
	if #state.bookmarks == 1 then
		open_path_in_cmd(state.bookmarks[1], "edit")
		return
	end
	vim.ui.select(state.bookmarks, { prompt = "Go to bookmark:" }, function(choice)
		if choice and vim.fn.isdirectory(choice) == 1 then
			open_path_in_cmd(choice, "edit")
		end
	end)
end

-- ----------------------------------------------------------------------------
-- Buffer-Local Keymaps on FileType directory (NO <F1>)
-- ----------------------------------------------------------------------------
api.nvim_create_autocmd("FileType", {
	group = augroup,
	pattern = "directory",
	callback = function(ev)
		local buf = ev.buf
		local function map(mode, lhs, rhs, desc, extra)
			local opts = vim.tbl_extend("force", {
				buffer = buf,
				silent = true,
				nowait = true,
				desc = desc,
			}, extra or {})
			vim.keymap.set(mode, lhs, rhs, opts)
		end

		-- Override <Plug>(nvim-dir-open) locally and keep <CR> -> <Plug>(nvim-dir-open)
		-- and <C-l> -> <Plug>(nvim-dir-reload) so nvim.dir never overwrites <CR> or R on re-open.
		map("n", "<Plug>(nvim-dir-open)", function()
			smart_open(buf)
		end, "Open directory entry or cycle Quick Help")
		map("n", "<CR>", "<Plug>(nvim-dir-open)", "Open entry", { remap = true })
		map("n", "<C-l>", "<Plug>(nvim-dir-reload)", "Refresh directory listing", { remap = true })

		-- Navigation & splits
		map("n", "o", function() open_in_split(buf, "split") end, "Open in horizontal split")
		map("n", "v", function() open_in_split(buf, "vsplit") end, "Open in vertical split")
		map("n", "t", function() open_in_split(buf, "tabedit") end, "Open in new tab")
		map("n", "p", function() preview_entry(buf) end, "Preview file")
		map("n", "P", function() open_in_prev_win(buf) end, "Open in previous window")
		map("n", "x", function()
			local entry = get_current_entry(buf)
			if entry then
				vim.ui.open(entry.path)
			end
		end, "Open with system application")
		map("n", "cd", function()
			local dir = cur_dir(buf)
			vim.cmd.cd(dir)
			vim.notify("cwd: " .. dir, vim.log.levels.INFO)
		end, "Change working directory to browsed dir")
		map("n", "u", function() history_step(-1) end, "Directory history back")
		map("n", "U", function() history_step(1) end, "Directory history forward")

		-- Create / Rename / Delete / Info
		map("n", "%", function() create_file(buf) end, "Create new file")
		map("n", "d", function() create_dir(buf) end, "Create new directory")
		map("n", "R", function() rename_entry(buf) end, "Rename entry")
		map("n", "D", function() delete_normal(buf) end, "Delete entry or marked files")
		map("n", "<Del>", function() delete_normal(buf) end, "Delete entry or marked files")
		map("x", "D", function() delete_visual(buf) end, "Delete selected entries")
		map("x", "<Del>", function() delete_visual(buf) end, "Delete selected entries")
		map("n", "qf", function() show_file_info(buf) end, "Show file info")

		-- View / Sort / Filter / Help
		map("n", "?", toggle_quick_help, "Toggle Quick Help reference")
		map("n", "I", function()
			state.show_banner = not state.show_banner
			reload_preserving_entry(buf)
		end, "Toggle directory banner")
		map("n", "s", function()
			local order = { name = "time", time = "size", size = "name" }
			state.sort_by = order[state.sort_by] or "name"
			reload_preserving_entry(buf)
		end, "Cycle sort mode (name/time/size)")
		map("n", "r", function()
			state.sort_reverse = not state.sort_reverse
			reload_preserving_entry(buf)
		end, "Reverse sort order")
		map("n", "gh", function()
			state.hide_mode = (state.hide_mode == 1) and 0 or 1
			reload_preserving_entry(buf)
		end, "Toggle dotfiles visibility")
		map("n", "a", function()
			state.hide_mode = (state.hide_mode + 1) % 3
			reload_preserving_entry(buf)
		end, "Cycle hide mode (all/hide dots/only dots)")
		map("n", "i", function()
			state.list_style = (state.list_style == "thin") and "long" or "thin"
			reload_preserving_entry(buf)
		end, "Toggle thin/long listing style")

		-- Marks & batch copy/move
		map("n", "mf", function() mark_toggle_normal(buf) end, "Toggle mark on entry")
		map("x", "mf", function() mark_toggle_visual(buf) end, "Toggle mark on selection")
		map("n", "mF", function()
			local dir = cur_dir(buf)
			for path in pairs(state.marked) do
				if fs.dirname(path) == dir then
					state.marked[path] = nil
				end
			end
			refresh_decorations(buf)
		end, "Unmark files in current directory")
		map("n", "mu", function()
			state.marked = {}
			refresh_decorations(buf)
		end, "Unmark all files")
		map("n", "mt", function() set_mark_target(buf) end, "Set copy/move target directory")
		map("n", "mc", function() copy_or_move_marked(buf, false) end, "Copy marked files to target")
		map("n", "mm", function() copy_or_move_marked(buf, true) end, "Move marked files to target")

		-- Bookmarks
		map("n", "mb", function() bookmark_add(buf) end, "Bookmark current directory")
		map("n", "mB", function() bookmark_del(buf) end, "Delete bookmark")
		map("n", "qb", bookmark_list, "List bookmarks and history")
		map("n", "gb", bookmark_goto, "Go to bookmark")
	end,
})

-- ----------------------------------------------------------------------------
-- Commands: :Ex, :Explore, :Sexplore, :Hexplore, :Vexplore, :Texplore & :ex
-- ----------------------------------------------------------------------------
local function get_clean_buffer_dir()
	local name = api.nvim_buf_get_name(0)
	if name == "" then
		return nil, nil
	end
	local clean_path = name:gsub("^suda://", "")
	if vim.fn.isdirectory(clean_path) == 1 then
		return clean_path, nil
	end
	local dir = fs.dirname(clean_path)
	if dir and vim.fn.isdirectory(dir) == 1 then
		return dir, fs.basename(clean_path)
	end
	return nil, nil
end

local dir_cmd_configs = {
	Ex = { cmd = "edit" },
	Explore = { cmd = "edit" },
	Sexplore = { cmd = "split", bang_mods = { split = "belowright" } },
	Hexplore = { cmd = "split", mods = { split = "belowright" }, bang_mods = { split = "aboveleft" } },
	Vexplore = { cmd = "vsplit", mods = { split = "aboveleft" }, bang_mods = { split = "belowright" } },
	Texplore = { cmd = "tabedit" },
}

for cmd_name, cfg in pairs(dir_cmd_configs) do
	api.nvim_create_user_command(cmd_name, function(opts)
		if _G.CloseAllFloatingPreviews then
			_G.CloseAllFloatingPreviews()
		end
		local target_dir = opts.args
		local select_name = nil
		if not target_dir or target_dir == "" then
			target_dir, select_name = get_clean_buffer_dir()
			if not target_dir then
				target_dir = vim.fn.getcwd()
			end
		else
			target_dir = vim.fn.expand(target_dir)
		end
		target_dir = normalize_path(target_dir)
		if vim.fn.isdirectory(target_dir) == 0 then
			vim.notify("dir: not a directory: " .. target_dir, vim.log.levels.ERROR)
			return
		end
		local mods = (opts.bang and cfg.bang_mods) or cfg.mods or {}
		open_path_in_cmd(target_dir, cfg.cmd, mods)
		if select_name then
			select_line_exact(api.nvim_get_current_buf(), entry_line_text(select_name, false))
		end
	end, { bang = true, nargs = "?", complete = "dir" })
end

-- Make :ex behave identically to :Ex (without affecting :echo ex or /ex)
vim.keymap.set("ca", "ex", function()
	if vim.fn.getcmdtype() == ":" and vim.fn.getcmdline() == "ex" then
		return "Ex"
	end
	return "ex"
end, { expr = true, desc = "Alias :ex to :Ex" })
