-- Neovim reads this file if vim.pack installs the repository
return {
  cmd = { 'confq', 'lsp' },
  filetypes = { 'yaml', 'yaml.docker-compose', 'yaml.gitlab', 'yaml.helm-values', 'helm' },
  -- your project is the folder with .git, and a schema in it can be read
  root_markers = { '.git' },
  -- Neovim can do this, but does not say so
  capabilities = { workspace = { workspaceEdit = { documentChanges = true } } },
}
