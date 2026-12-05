# DataWorks Engine Protocol (DWP), version 1

DWP connects the IDE (client) to a language agent running inside a pixi environment.
Transport: a Unix domain socket (macOS/Linux) or a named pipe (Windows), created by
the IDE and passed to the agent on launch.

## Framing

```
0      2         3        4                8
+------+---------+--------+----------------+------------------+
| "DW" | version | kind   | payload length | payload          |
|  2B  |   u8=1  |  u8    |   u32 LE       | `length` bytes   |
+------+---------+--------+----------------+------------------+
```

- `kind = 0`: a **control message**, a MessagePack map with a `type` tag.
- `kind = 1`: an **Arrow frame**: an 8-byte little-endian request id, then an Arrow IPC stream.
- Payloads larger than 256 MiB are a protocol error. Any framing error closes the connection.

## Messages

| Direction | `type` | Purpose |
|---|---|---|
| C→A | `hello` | Protocol version, client info, capabilities |
| A→C | `welcome` | Language, versions, capabilities |
| C→A | `execute` | Run code (`id`, `code`, `silent`) |
| A→C | `stream` | stdout/stderr chunk for `id` |
| A→C | `display` | Rich output (`mime`, binary `data`), e.g. a PNG plot |
| A→C | `error` | Exception name, value, traceback |
| A→C | `execute_done` | Final status and duration |
| C→A | `interrupt` | Interrupt the running request |
| C→A | `complete` / A→C `completions` | Runtime completion candidates (columns, attributes) |
| C→A | `diagnose` / A→C `diagnostics` | Runtime diagnostics |
| C→A | `list_variables` / A→C `variables` | Variable explorer |
| C→A | `fetch_frame` / A→C `frame_chunk` + Arrow frame | Stream rows of a dataframe |
| C→A | `shutdown` | Exit cleanly |

The Rust definitions in `crates/dataworks-protocol` are normative; agents in
other languages are validated against conformance fixtures generated from them.
