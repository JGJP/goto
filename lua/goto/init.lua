local M = {}

local root = vim.fn.fnamemodify(debug.getinfo(1, "S").source:sub(2), ":h:h:h")
local is_windows = vim.uv.os_uname().sysname == "Windows_NT"
local local_bin = root .. "/bin/goto-lsp" .. (is_windows and ".exe" or "")

local function cmd()
  if vim.fn.executable(local_bin) == 1 then
    return { local_bin }
  end
  return { "goto-lsp" }
end

local function target()
  local uname = vim.uv.os_uname()
  local arch = (uname.machine == "arm64" or uname.machine == "aarch64") and "aarch64" or "x86_64"
  if uname.sysname == "Darwin" then
    return arch .. "-apple-darwin", "tar.gz"
  elseif is_windows then
    return "x86_64-pc-windows-msvc", "zip"
  end
  return arch .. "-unknown-linux-musl", "tar.gz"
end

function M.install()
  local triple, ext = target()
  local url = ("https://github.com/JGJP/goto/releases/latest/download/goto-lsp-%s.%s"):format(triple, ext)
  local dir = root .. "/bin"
  local archive = dir .. "/goto-lsp." .. ext
  vim.fn.mkdir(dir, "p")
  for _, args in ipairs({
    { "curl", "-fsSL", "-o", archive, url },
    -- bsdtar (macOS, Windows) also extracts zips
    { "tar", "-xf", archive, "-C", dir },
  }) do
    local res = vim.system(args):wait()
    if res.code ~= 0 then
      vim.notify("GOTO: " .. table.concat(args, " ") .. " failed\n" .. res.stderr, vim.log.levels.ERROR)
      return
    end
  end
  os.remove(archive)
  vim.notify("GOTO: installed " .. local_bin)
end

---@param step 1|-1
function M.cycle(step)
  local client = vim.lsp.get_clients({ bufnr = 0, name = "goto" })[1]
  if not client then
    vim.notify("GOTO: goto-lsp is not attached to this buffer", vim.log.levels.WARN)
    return
  end
  local method = step == 1 and "textDocument/definition" or "textDocument/declaration"
  local params = vim.lsp.util.make_position_params(0, client.offset_encoding)
  client:request(method, params, function(err, loc)
    if err or not loc then
      vim.notify("GOTO: no other GOTO in this ring", vim.log.levels.INFO)
      return
    end
    vim.lsp.util.show_document(loc, client.offset_encoding, { focus = true })
  end)
end

---@param opts? { cmd?: string[] }
function M.setup(opts)
  opts = opts or {}
  -- no filetypes: GOTO comments can be in any file
  vim.lsp.config("goto", {
    cmd = opts.cmd or cmd(),
    root_markers = { ".git" },
  })
  vim.lsp.enable("goto")
end

return M
