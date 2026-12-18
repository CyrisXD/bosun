// Written by Bosun for one Pi turn. What it needs is in the file BOSUN_PI_CONFIG names.
import { readFileSync, unlinkSync } from "node:fs";

// Read once per process and kept, so a reload (which runs this again) still finds it.
const KEPT = Symbol.for("bosun.pi.config");

export default function (pi) {
  if (!globalThis[KEPT]) {
    const file = process.env.BOSUN_PI_CONFIG;
    globalThis[KEPT] = JSON.parse(readFileSync(file, "utf8"));
    // Gone once read: the commands Pi runs can neither find it nor read the token in it.
    try {
      unlinkSync(file);
    } catch {}
  }
  delete process.env.BOSUN_PI_CONFIG;
  const config = globalThis[KEPT];

  // Bosun's own tools. Its permission tool is for this extension, not the model. Without them
  // the turn cannot work, so a refusal here stops Pi.
  pi.registerMcpServer("bosun", {
    url: config.mcp_url,
    exposure: "direct",
    toolExposure: { approval_prompt: "hidden" },
    timeout: 86400,
  });
  // A server Pi refuses is left out rather than stopping the turn: an extension that throws stops Pi.
  for (const s of config.servers) {
    try {
      pi.registerMcpServer(s.name, { ...s.config, exposure: "direct" });
    } catch (e) {
      console.error(`Bosun could not add the MCP server ${s.name}: ${e.message}`);
    }
  }

  if (config.provider) {
    const p = config.provider;
    pi.registerProvider("bosun", {
      name: "Bosun",
      baseUrl: p.base_url,
      // The turn's own token, given as it is, so it is in no environment the commands see.
      apiKey: p.token,
      api: p.api,
      models: [
        {
          id: p.model,
          name: p.model,
          reasoning: p.reasoning !== false,
          input: p.images ? ["text", "image"] : ["text"],
          cost: { input: 0, output: 0, cacheRead: 0, cacheWrite: 0 },
          contextWindow: p.context || 128000,
          maxTokens: 32000,
        },
      ],
    });
  }

  // Pi asks no one before a tool call, so every tool goes to Bosun first (the bot's rules, its
  // approval mode and, when it must, a card), except the ones that only read and Bosun's own.
  // An allowlist: a tool from another extension or package is asked about too.
  const FREE = new Set(["read", "grep", "find", "ls", "codemode", "tool_search"]);
  const RESOURCES = new Set(["list_mcp_resources", "list_mcp_resource_templates", "read_mcp_resource"]);
  // Bosun's names for Pi's built-ins, so rules and cards read as they do for Claude Code.
  const BUILTIN = { bash: "Bash", edit: "Edit", write: "Write", read: "Read", grep: "Grep", find: "Glob", ls: "LS" };
  // Pi names a server's tools mcp__<server>__<tool> with anything but [A-Za-z0-9_] made "_".
  const norm = (name) => name.replace(/[^A-Za-z0-9_]/g, "_");
  const servers = new Map(["bosun", ...config.servers.map((s) => s.name)].map((n) => [norm(n), n]));
  const mcpServer = (name) => {
    const m = /^mcp__(.+?)__(.+)$/.exec(name);
    return m ? { server: m[1], tool: m[2] } : null;
  };
  // The name Bosun's rules use: Claude Code's for built-ins, the real server name for MCP tools.
  const ruleName = (name) => {
    if (BUILTIN[name]) return BUILTIN[name];
    const m = mcpServer(name);
    if (m && servers.has(m.server)) return `mcp__${servers.get(m.server)}__${m.tool}`;
    return name;
  };

  pi.on("tool_call", async (event) => {
    const name = event.toolName;
    const m = mcpServer(name);
    // An isolated bot reaches Bosun and its own servers only, not the owner's ~/.pi/agent/mcp.json.
    if (config.isolated) {
      if (m && !servers.has(m.server)) return { block: true, reason: "This agent only uses its own MCP servers." };
      if (RESOURCES.has(name)) {
        const srv = event.input && event.input.server;
        if (!srv || !servers.has(norm(String(srv)))) {
          return { block: true, reason: "This agent only uses its own MCP servers; name one of them." };
        }
      }
    }
    if (FREE.has(name) || RESOURCES.has(name)) return;
    if (m && m.server === "bosun") return;
    const before = JSON.stringify(event.input);
    let answer;
    try {
      answer = await ask(config.mcp_url, ruleName(name), event.input);
    } catch (e) {
      return { block: true, reason: `Bosun could not ask about this tool call: ${e.message}` };
    }
    if (answer.behavior !== "allow") return { block: true, reason: answer.message || "The owner said no." };
    if (JSON.stringify(event.input) !== before) return { block: true, reason: "The call changed while it was asked about." };
  });
}

async function ask(url, tool, input) {
  const res = await fetch(url, {
    method: "POST",
    headers: { "content-type": "application/json", accept: "application/json, text/event-stream" },
    body: JSON.stringify({
      jsonrpc: "2.0",
      id: 1,
      method: "tools/call",
      params: { name: "approval_prompt", arguments: { tool_name: tool, input } },
    }),
  });
  if (!res.ok) throw new Error(`HTTP ${res.status}`);
  const body = await res.text();
  let msg = null;
  if ((res.headers.get("content-type") || "").includes("text/event-stream")) {
    for (const line of body.split("\n")) {
      if (!line.startsWith("data:")) continue;
      try {
        const v = JSON.parse(line.slice(5));
        if (v.id === 1) msg = v;
      } catch {}
    }
  } else {
    msg = JSON.parse(body);
  }
  if (!msg) throw new Error("no answer");
  if (msg.error) throw new Error(msg.error.message || "refused");
  const text = msg.result?.content?.[0]?.text;
  if (!text) throw new Error("an empty answer");
  return JSON.parse(text);
}
