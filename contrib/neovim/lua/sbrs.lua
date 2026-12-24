-- Minimal Neovim helper for seleniumbase-rs (`sbrs` and `sbrs-mcp`).
-- Zero external Lua plugin dependencies; integrates with quickfix via vim.system.
local M = {}

local function run_sbrs(args, title)
  vim.system(vim.list_extend({ "sbrs" }, args), { text = true }, function(res)
    vim.schedule(function()
      local output = (res.stdout or "") .. "\n" .. (res.stderr or "")
      local lines = vim.split(output, "\n", { trimempty = true })
      vim.fn.setqflist({}, " ", { title = title, lines = lines })
      if res.code ~= 0 then
        vim.cmd("copen")
        vim.notify(title .. " exited with " .. tostring(res.code), vim.log.levels.ERROR)
      else
        vim.notify(title .. " finished", vim.log.levels.INFO)
      end
    end)
  end)
end

--- Register Ex commands (`:SbrsDevtools`, `:SbrsRecord`, `:SbrsReplay`, `:SbrsMcpInstall`).
function M.setup(opts)
  opts = opts or {}
  local server = opts.server or "cdp"
  local record_file = opts.record_file or "recorded_test.rs"

  vim.api.nvim_create_user_command("SbrsDevtools", function()
    run_sbrs({ "devtools" }, "sbrs devtools")
  end, {})

  vim.api.nvim_create_user_command("SbrsRecord", function(cmd)
    local args = { "record", record_file }
    local url = vim.trim(cmd.args or "")
    if url ~= "" then
      table.insert(args, "--url")
      table.insert(args, url)
    end
    run_sbrs(args, "sbrs record")
  end, { nargs = "?" })

  vim.api.nvim_create_user_command("SbrsReplay", function(cmd)
    run_sbrs({ "replay", cmd.args }, "sbrs replay")
  end, { nargs = 1, complete = "file" })

  vim.api.nvim_create_user_command("SbrsMcpInstall", function()
    local install_args = { "sbrs-mcp", "install", "mcphub-nvim" }
    if server == "dev" then
      table.insert(install_args, "--only")
      table.insert(install_args, "dev")
    else
      table.insert(install_args, "--server")
      table.insert(install_args, server)
    end
    vim.system(install_args, { text = true }, function(res)
      vim.schedule(function()
        vim.notify(
          res.code == 0 and "Installed sbrs-mcp for mcphub.nvim" or ("sbrs-mcp install failed: " .. (res.stderr or "")),
          res.code == 0 and vim.log.levels.INFO or vim.log.levels.ERROR
        )
      end)
    end)
  end, {})
end

return M
