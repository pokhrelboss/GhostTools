# Connect an AI assistant

Add this entry to an MCP client that supports stdio. Replace USER with your Windows account or use the full path to your portable copy.

```json
{
  "mcpServers": {
    "ghosttools": {
      "command": "C:/Users/USER/AppData/Local/Programs/GhostTools/tools/node.exe",
      "args": ["C:/Users/USER/AppData/Local/Programs/GhostTools/tools/mcp.cjs"]
    }
  }
}
```

Restart the client and ask it to find a tool for translating game chat or suggest a text color for #60E5A0. The server exposes **ghosttools_search** and **ghosttools_color**. GhostTools itself can stay closed.

To enable **ghosttools_files** and **ghosttools_inspect**, append the absolute path of a dedicated folder as the second argument. Only regular files directly inside it are supported. The client can read file names, sizes, modification times and SHA-256 hashes. Keep private files out of this folder. No screen capture, clipboard, shell or write tool is exposed.
