# DataWorks Engine Protocol (DWP), version 1

DWP connects the IDE (client) to a language agent running inside a pixi environment.
Two agents speak it: Python (`crates/dataworks/agent/dataworks_agent.py`) and
R (`crates/dataworks/agent/dataworks_agent.R`). Both need nothing beyond the
language's standard library.

## Transport

Frames travel over one of two channels:

- **Standard input and output** (the Python agent). The agent keeps them for
  the protocol: the code it runs does not read them, its printed output is
  sent as `stream` messages, and output written below the language (from C
  code) goes to the agent's standard error, which the IDE shows as such.
- **A local TCP connection** (the R agent). The IDE listens on `127.0.0.1`
  and starts the agent with `DATAWORKS_DWP_ADDRESS=127.0.0.1:PORT` and
  `DATAWORKS_DWP_TOKEN` set. The agent connects, sends the token and a line
  feed (`\n`), then speaks DWP over the connection; the IDE drops any
  connection that does not start with the token. The agent's standard input
  is empty, and its standard output carries plain text only, which the IDE
  shows as standard output. R needs this: it cannot point its own standard
  output elsewhere, and on Windows it writes it in text mode, which would
  turn `\n` bytes in frames into `\r\n`.

Any agent that finds `DATAWORKS_DWP_ADDRESS` set should use TCP.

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

Until the first frame arrives, anything else is a framing error: the peer
does not speak DWP, or speaks another version of it. After that, bytes that
cannot start a frame are text written to the channel outside the protocol,
which the client shows as standard output where it came, picking up at the
next frame header. They come from child processes, which inherit the
agent's standard output: an R agent on standard input and output cannot
point its own elsewhere, so what `system("ls")`, the help pager or a
compiler run by `install.packages` prints arrives this way. (The Python
agent sends its process's output to standard error instead.)

## Messages

| Direction | `type` | Purpose |
|---|---|---|
| C→A | `hello` | Protocol version, client info, capabilities |
| A→C | `welcome` | Language, versions, capabilities, and optionally the `pid` of the process running the code (on Windows `Rscript.exe` starts `Rterm.exe`, which runs it) |
| C→A | `execute` | Run code (`id`, `code`, `silent`, and optionally the `file` and 0-based `line` it is from, for tracebacks) |
| A→C | `stream` | stdout/stderr chunk for `id` |
| A→C | `display` | Rich output (`mime`, binary `data`): `text/plain` for a value, `image/png` for a plot |
| A→C | `error` | Exception name, value, traceback |
| A→C | `execute_done` | Final status and duration |
| C→A | `interrupt` | Interrupt the running request |
| C→A | `set_width` | The console shows `columns` characters a line; no reply |
| C→A | `complete` / A→C `completions` | Runtime completion candidates (columns, attributes) |
| C→A | `diagnose` / A→C `diagnostics` | Runtime diagnostics |
| C→A | `inspect` / A→C `inspection` | Documentation for the name at the caret (Quick Documentation) |
| C→A | `list_variables` / A→C `variables` | Variable explorer |
| C→A | `fetch_frame` / A→C `frame_chunk` + Arrow frame | Stream rows of a dataframe |
| C→A | `export_frame` / A→C `frame_exported` | Write a dataframe to an Arrow IPC file the IDE opens as a table |
| A→C | `show_frame` | Code asked to look at a data frame (R's `View`): its `name`, the file written, rows and columns, for the run `id` |
| C→A | `shutdown` | Exit cleanly |

A peer ignores message types it does not know, and a capability it does not
know decodes as `unknown`, so a newer agent still works with an older IDE.

## Capabilities

| Capability | Meaning |
|---|---|
| `execute` | Runs code, streams its output and reports its end |
| `variables` | Answers `list_variables` |
| `rich_display` | Sends values as `text/plain` and plots as `image/png` `display` messages |
| `arrow_frames` | Answers `fetch_frame` with Arrow frames |
| `complete`, `diagnostics` | Answers `complete` and `diagnose` |
| `view_frames` | The language's own way to look at a data frame sends `show_frame`: in R, `View(x, title)` |
| `inspect` | Answers `inspect` |
| `interrupt_signal` | Reads no requests while code runs: the client interrupts a run with `SIGINT` to the agent's process (on Windows, Ctrl+Break raised for the agent's process group on its console), and still sends `interrupt`, which the agent ignores when it reads it later |

## Execution

Code runs one top-level statement or expression at a time. Printed output
is sent as `stream` messages in the order it was written, while the code
still runs: a loop that prints and then waits shows each line as it comes.
The value of an expression statement that the language would echo at its
prompt is sent as a `text/plain` `display`. An error ends the run: the agent sends `error`, whose
`traceback` reads outermost frame first and ends with the language's own error
line, then `execute_done` with status `error`. Frames name their source the
language's way, and the IDE links both: Python's `File "a.py", line 3` and R's
`f() at a.R#3`. Every run ends with exactly one `execute_done`.

The IDE sends `set_width` once it knows how many characters a line of its
console holds, and again whenever that changes, so printed values fit it: the
R agent sets the `width` option; the Python agent sets `COLUMNS` (read by
`shutil.get_terminal_size`) and the print widths of pandas, NumPy and Polars
when they are loaded. An agent that has no such setting ignores it.

`export_frame` writes an Arrow IPC file at `path`. An agent that cannot
write Arrow (R without the `arrow` package) writes CSV next to it instead;
`frame_exported.path` names the file written, which the IDE opens.

The R agent puts its own `View()` ahead of `utils` on the search path. It
turns what it is given into a data frame where R can, writes it as
`export_frame` does, and sends `show_frame` in order with the run's output.
The IDE opens the file as a table titled with the expression or the title
given, and a title viewed again reuses its tab.

An agent with the `rich_display` capability sends plots as `image/png`
`display` messages, drawn at twice their size; the IDE shows them at half
their pixel size, so they stay sharp on high-density screens. The Python agent
stands in as matplotlib's backend (`MPLBACKEND=module://dataworks_inline`):
`plt.show()` sends the open figures at once, figures still open when a run
ends are sent then, and a `Figure` as a cell's last value is drawn instead of
printed.

The R agent draws plots with the `png` device R opens when something is
drawn (the `device` option), one per run, closed and sent when the run ends.

## Completion

`complete` carries the whole file and the caret as a byte offset into it.
The agent answers from the session's live values: `completions.replace` is
the byte range of the word the chosen item replaces, which ends at the caret,
and each item's `insert_text`, when set, is what goes there. The IDE asks when
Ctrl+Space is pressed, when `.` (Python) or `$` and `@` (R) is typed, and when
a quote opens a key after `[`; it asks again as the word grows, and drops a
reply to anything but its latest request. The Python agent completes names,
attributes, data frame columns and dictionary keys itself; the R agent asks
R's own completer (the one the R console uses), so `trips$` lists columns and
`mean(` its arguments. Neither runs code to complete it, beyond attribute
lookups (Python) and the evaluation of a name before `$` (R).

## Documentation

`inspect` carries the whole file and the caret, as `complete` does; the IDE
sends it on Ctrl+Q. `inspection.doc` is `null` when there is no name at the
caret or the session does not know it. Otherwise it gives the name and its
byte `range`, a `definition` line (a call signature such as `mean(x, ...)`,
or `name: type` for a value), the package or module it comes from (`source`,
`null` for the user's own), a one-line `summary`, and `sections`: a `title`
(empty for the description), paragraphs of `text` separated by blank lines,
and named `items` such as arguments or columns. The R agent reads the
package's help page with `tools::Rd2txt` and sends its title, description,
arguments, details and value; the Python agent sends the signature and the
docstring, whose numpydoc sections become titled sections and whose
parameters become items. For a data frame both list its columns. Neither
runs code beyond lookups.

## Diagnostics

`diagnose` carries a whole file; `diagnostics` lists what is wrong with it,
each with the byte range it is about. Both agents parse the file with the
language's own parser and run none of it: Python's `compile` with
`PyCF_ONLY_AST`, R's `parse`. A syntax error at the end of a line is put on
the character before the line break, so it can be underlined. The IDE asks
whenever a Python or R file's text changes while its console runs, keeps
only the reply for the text as it is, and shows the findings in the editor
and in Problems.

The Rust definitions in `crates/dataworks-protocol` are normative. Every
agent is driven through the same conversation by the conformance suite in
`crates/dataworks/tests/agents.rs`: handshake, output (also while a
statement still runs), the console's width, values, errors and their line
numbers, variables, long and non-ASCII text, unknown messages, interrupts,
plots, exports, completion, documentation, diagnostics and shutdown; every
reply must decode as those types. CI runs it against both agents.
