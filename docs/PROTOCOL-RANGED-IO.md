# Protocol spec: ranged & partial file I/O (server/agent hand-off)

Status: reading ranges works in the agent, the server and the client. Changing parts of files
(`file_patch`) is built in the agent and the server, not yet in the client; `editor-test`, the
trial for a native one, saves this way to files on the same computer. This is the contract
the control plane (`compute-agent-server`) and agent (`compute-agent`) must
implement so the Re:Base client can open files of **any size** and edit the
**achievable subset** of huge files. The client already reads ranges this way
(`src/services/fileService.ts` `readRange`, wire types in
`src/transport/types.ts`, capability gate in `src/stores/agents.ts` `supports()`).
The two Go repos are **independent parallel workstreams**; either capability can
ship on its own.

All messages follow the existing conventions ([PROTOCOL.md](PROTOCOL.md)): one
`{event, data}` JSON frame, **1 MB frame limit**, **≤256 KiB base64 chunks**,
client-generated `requestId` correlation, **no acks**, and a `*_dispatched` relay
ack so a timeout can tell "control plane didn't route" from "agent doesn't
implement it" (as `file_get_dispatched` does today).

## Capability advertisement (do this first)

Advertise support through the **existing capability registry** the agent already
reports in its `stats` frame (`stats.capabilities`, keyed by capability name with
`{ state, features }`) — the same generic discovery signal Docker/battery/
telephony use. Add a `file` capability whose `features` list the byte-level
primitives implemented:

```json
{ "capabilities": { "file": { "state": "enabled", "features": ["range", "patch"] } } }
```

The client gates every affordance on this (`supports(clientId, "file")` +
`capabilityFeatures(clientId, "file")`) and, when a feature is absent, shows an
explicit "redeploy the agent" error **instead of attempting the operation** —
there is no silent fallback. Absent ⇒ the base whole-file protocol only.

`errorCode` (machine-readable, on any `*_result` with `ok:false`):
`not_found | is_dir | permission | force_required | too_large | stale |
unsupported | invalid | io`, and from the server `offline`.

---

## Phase B — ranged READ (`file` capability, `range` feature) → view any size

Extend the existing `file_get` flow with a client-requested window.

**Request** (new optional `offset`/`length`; `maxSize` unchanged):
```
file_get_request { clientId, requestId, path, maxSize?, offset?, length? }
```
- `offset` — start byte (default 0). `length` — max bytes from `offset` (absent ⇒ to EOF).

**Chunks** (unchanged shape; `offset` is now the **absolute file offset**):
```
file_get_chunk { clientId, requestId, offset, data }   // ≤256 KiB base64
```

**Result** (new range/EOF metadata):
```
file_get_result { clientId, requestId, ok, path?, size?, version?, error?, errorCode?,
                  offset?, returned?, eof?, truncated? }
```
- `version` = names this state of the file. It is another one once the file was changed or
  replaced. Clients only compare it, and send it back with a patch.
- `size` = **total** file size (stat), or `-1` for unknown/streaming (e.g. `/proc`, a growing file).
- `offset` = served window start; `returned` = bytes streamed; `eof` = window reached end of file; `truncated` = window cut short by `maxSize`.

**Agent behavior (`compute-agent`):**
- `stat` first for `size`; serve `[offset, min(offset+length, size))`, further clamped by `maxSize` (`truncated:true` when cut).
- `offset >= size` ⇒ `ok:true`, zero chunks, `returned:0`, `eof:true` (NOT an error — paging UIs probe the tail).
- `length == 0` ⇒ cheap size probe: `ok:true`, zero chunks, `returned:0`.
- Special/growing files (logs, `/proc`, pipes, devices): use non-blocking reads, **never hang**; report `size:-1` when unknown; `eof` reflects only a real EOF.
- An agent that predates this **must not** silently ignore `offset`/`length` and stream the whole file — the client detects that (no range fields on an `offset>0` request) and rejects loudly, but a clean `ok:false, errorCode:"range_unsupported"` is preferred.

**Control plane (`compute-agent-server`):** pass `offset`/`length` through to the agent, relay the new result fields verbatim, keep emitting `file_get_dispatched`.

---

## Phase C — partial WRITE (`file_patch`, `patch` feature)

```
file_patch_start      { clientId, requestId, path, version, force?,
                        edits: [ { offset, removeLen, insertLen } ] }
file_patch_dispatched { clientId, requestId, path }        // from the control plane
file_patch_ready      { clientId, requestId, path }        // now the text can be sent
file_patch_chunk      { clientId, requestId, offset, data } // ≤256 KiB base64
file_patch_finish     { clientId, requestId }
file_patch_result     { clientId, requestId, ok, path?, size?, version?, error?, errorCode? }
```
- `edits[i]`: at `offset`, remove `removeLen` bytes and insert `insertLen` new ones. Offsets count
  in the file as it was. In order, not overlapping. Expresses append (`offset` = size), insert,
  remove and replace.
- `version` (required) = the one from `file_get_result`. If the file is another one by now:
  `errorCode: "stale"`, and nothing is changed.
- The chunks carry the inserted bytes of all edits, one after another and in order; their `offset`
  counts in those bytes. A patch inserts up to 32 MB.
- A `file_patch_result` with `ok: false` can come at any time, and ends the patch. The one with
  `ok: true` has the new `version` and `size`, so that the client can go on without reading.

The agent writes a new file beside the old one and swaps them. That costs a copy on the machine
(0.2 s for 97 MB), but only what is new goes over the network, and nobody ever sees a
half-written file. It keeps the owner, permissions, extended attributes and symbolic links. Files
with hard links are refused (`unsupported`).

Left out from the first draft of this spec:
- `file_append`: a patch with an edit at the end of the file does the same.
- Overwriting in place (`atomic: false`): a crash in between would leave a file that is half old
  and half new.
- `expectSize`, `expectMtime`, `expectHash`: `version` covers the first two, and reading a file of
  any size to hash it takes longer than copying it.

---

## Explicitly NOT in this spec

- **Virtualized editing of a file larger than the client editor can hold in one
  string** — needs a new editor document backend (rope/piece-table over paged
  bytes), not a protocol change. The native Rebase can do it (`editor-test`); the
  web-based client scopes it out.
- **Generic middle-insert without a full rewrite** — fundamentally O(size) on the
  machine itself; `file_patch` rewrites the file there.
- **Server-side ranged search** across an unloaded file — a separate future
  primitive (the current `exec` channel can't do it: metacharacters rejected,
  stdout is a frame-bounded string).
