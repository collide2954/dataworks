# DataWorks Engine Protocol (DWP), version 1

DWP connects the IDE (client) to a language agent running inside a pixi environment.
Transport: the agent's standard input and output. The agent keeps them for the
protocol: the code it runs gets an empty standard input, its `print` output is
sent as `stream` messages, and output written below the language (from C code)
goes to the agent's standard error, which the IDE shows as such.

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
| C→A | `execute` | Run code (`id`, `code`, `silent`, and optionally the `file` and 0-based `line` it is from, for tracebacks) |
| A→C | `stream` | stdout/stderr chunk for `id` |
| A→C | `display` | Rich output (`mime`, binary `data`): `text/plain` for a value, `image/png` for a plot |
| A→C | `error` | Exception name, value, traceback |
| A→C | `execute_done` | Final status and duration |
| C→A | `interrupt` | Interrupt the running request |
| C→A | `complete` / A→C `completions` | Runtime completion candidates (columns, attributes) |
| C→A | `diagnose` / A→C `diagnostics` | Runtime diagnostics |
| C→A | `list_variables` / A→C `variables` | Variable explorer |
| C→A | `fetch_frame` / A→C `frame_chunk` + Arrow frame | Stream rows of a dataframe |
| C→A | `export_frame` / A→C `frame_exported` | Write a dataframe to an Arrow IPC file the IDE opens as a table |
| C→A | `shutdown` | Exit cleanly |

An agent with the `rich_display` capability sends plots as `image/png`
`display` messages, drawn at twice their size; the IDE shows them at half
their pixel size, so they stay sharp on high-density screens. The Python agent
stands in as matplotlib's backend (`MPLBACKEND=module://dataworks_inline`):
`plt.show()` sends the open figures at once, figures still open when a run
ends are sent then, and a `Figure` as a cell's last value is drawn instead of
printed.

The Rust definitions in `crates/dataworks-protocol` are normative; agents in
other languages are validated against conformance fixtures generated from them.
