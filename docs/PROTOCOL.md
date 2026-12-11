# Bosun protocol

Version 1. The daemon (`bosund`) is the server; the desktop app, the `bosun` CLI and tests are clients.

## Transport
- **Control:** JSON-RPC 2.0 over one WebSocket at `ws://<host>:<port>/rpc`. Default port 7717.
- **Terminals:** binary WebSocket frames per terminal at `/term/<terminal id>` (M4).
- **Bot tools:** MCP over HTTP at `/mcp`, used by agent harnesses, not by apps (M2).
- **Webhooks:** `POST /hooks/<routine id>` (M5).
- `GET /health` answers `ok`.

## Auth
The daemon writes a random bearer token to `$BOSUN_HOME/token` (mode 0600) and its port to
`$BOSUN_HOME/daemon.json`. A client authenticates in one of two ways:
- send `Authorization: Bearer <token>` on the WebSocket upgrade (CLI, native clients), or
- send `auth {token}` as its first request (browsers can't set headers on a WebSocket).

A wrong token, or any other call before auth, gets error `-32001` and the socket is closed.
Remote clients get the token through a pairing link (M9).

## Requests
```
→ {"jsonrpc":"2.0","id":1,"method":"bot.create","params":{"name":"Deck","colour":"#44e3ff","kind":"project"}}
← {"jsonrpc":"2.0","id":1,"result":{"id":"bot_…","chat_id":"chat_…",…}}
```
Errors use `{code, message}`. Codes: `-32700` parse, `-32601` unknown method, `-32602` bad params,
`-32603` internal, `-32001` unauthorized, `-32004` not found, `-32010` refused (a rule said no).

The full method list is `METHODS` in `crates/bosund/src/rpc.rs`; `cargo test` writes it to
`packages/client/src/generated/methods.ts` and the TypeScript client must type every one.
Entity shapes are in `crates/bosun-proto`, exported to `packages/client/src/generated/proto.ts`.

## Push model
The daemon never sends data in a change notice. After a commit it sends a small signal and clients
re-read what they show:
```
← {"jsonrpc":"2.0","method":"changed","params":{"topic":"bots"}}
```
Topics: `bots`, `projects`, `accounts`, `host`, `items`, `chat:<chat id>`, `memory:<bot id>`,
`routines`, `runs`, `workers`, `vault`, `sandboxes`, `chats`. Topic `*` means "you missed signals,
re-read everything". Reconnect is the catch-up: after connecting, read once.

Live chat turns stream as events to clients that called `chat.subscribe {chat_id}`:
```
← {"jsonrpc":"2.0","method":"chat.event","params":{"chat_id":"chat_…","event":{"type":"text","message_id":"msg_…","text":"Hel"}}}
```
Event types: `turn_started {message}`, `text {message_id, text}` (append), `tool_step`,
`block {message_id, index, block}` (set the block at `index`), `done {message, usage}`,
`error {message_id, error}`. A client that joins mid-turn calls `chat.messages`, which returns the
live message as it stands.

## Messages and blocks
A message is a list of typed blocks (`Block` in the proto): `text`, `tools`, `pr`, `worker`, `diff`,
`table`, `chart`, `image`, `decision`, `approval`, `vault`, `item`, `bot_message`, `routine_event`,
`attachment`, `error`. Cards (`decision`, `approval`, `vault`) carry a `card_id`; answer with
`card.answer {card_id, answer}`. Cards never block the chat.

## Terminals (M4)
`/term/<id>?token=<token>`. On attach the daemon sends one binary frame with a snapshot of the
screen, then frames of `8-byte big-endian sequence number + raw PTY bytes`. Client text frames are
JSON: `{"type":"input","data":"…"}` or `{"type":"resize","cols":120,"rows":32}`.
