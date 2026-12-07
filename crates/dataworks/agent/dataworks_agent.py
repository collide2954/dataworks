# SPDX-License-Identifier: Apache-2.0
"""The DataWorks Python agent.

DataWorks starts this script with the Python of the project's environment
and talks to it over the DataWorks Engine Protocol (docs/protocol.md) on
its standard input and output. It runs code in one namespace that lasts as
long as the session, reports printed output, results and errors, lists the
variables, writes DataFrames to Arrow files the IDE opens, and sends
matplotlib figures as PNG images the console shows inline.

It needs nothing but the standard library: MessagePack is coded here.
"""

import ast
import builtins
import inspect
import io
import keyword
import os
import struct
import sys
import threading
import time
import traceback
import types
import _thread
import queue
import re
import signal

PROTOCOL_VERSION = 1
AGENT_VERSION = "0.1.0"
MAGIC = b"DW"
HEADER = struct.Struct("<2sBBI")
MAX_PAYLOAD = 256 * 1024 * 1024
# The longest value shown in the variables list.
SUMMARY_CHARS = 120
# The most completions sent for one request.
MAX_COMPLETIONS = 200
THIS_FILE = os.path.abspath(__file__)
# The matplotlib backend the agent stands in as: figures are drawn with
# Agg and sent to the IDE instead of opening windows.
INLINE_MODULE = "dataworks_inline"
INLINE_BACKEND = "module://" + INLINE_MODULE
# Figures are drawn at twice their dpi; the IDE shows them at half their
# pixel size, so they stay sharp on high-density screens.
PLOT_SCALE = 2


# ------------------------------------------------------------- MessagePack


def pack(value, out):
    """Appends the MessagePack encoding of `value` to bytearray `out`."""
    if value is None:
        out.append(0xC0)
    elif value is True:
        out.append(0xC3)
    elif value is False:
        out.append(0xC2)
    elif isinstance(value, int):
        if 0 <= value < 0x80:
            out.append(value)
        elif -32 <= value < 0:
            out.append(value & 0xFF)
        elif 0 <= value <= 0xFFFFFFFFFFFFFFFF:
            out += b"\xcf" + struct.pack(">Q", value)
        else:
            out += b"\xd3" + struct.pack(">q", value)
    elif isinstance(value, float):
        out += b"\xcb" + struct.pack(">d", value)
    elif isinstance(value, str):
        data = value.encode("utf-8", "replace")
        n = len(data)
        if n < 32:
            out.append(0xA0 | n)
        else:
            out += b"\xdb" + struct.pack(">I", n)
        out += data
    elif isinstance(value, (bytes, bytearray, memoryview)):
        data = bytes(value)
        out += b"\xc6" + struct.pack(">I", len(data)) + data
    elif isinstance(value, (list, tuple)):
        out += b"\xdd" + struct.pack(">I", len(value))
        for item in value:
            pack(item, out)
    elif isinstance(value, dict):
        out += b"\xdf" + struct.pack(">I", len(value))
        for key, item in value.items():
            pack(key, out)
            pack(item, out)
    else:
        raise TypeError("cannot encode %r" % type(value))


class Unpacker:
    """Reads one MessagePack value at a time from a bytes object."""

    def __init__(self, data):
        self.data = data
        self.at = 0

    def take(self, n):
        chunk = self.data[self.at : self.at + n]
        if len(chunk) < n:
            raise ValueError("truncated MessagePack value")
        self.at += n
        return chunk

    def unpack(self):
        b = self.take(1)[0]
        if b < 0x80:
            return b
        if b >= 0xE0:
            return b - 0x100
        if 0x80 <= b <= 0x8F:
            return self.map(b & 0x0F)
        if 0x90 <= b <= 0x9F:
            return [self.unpack() for _ in range(b & 0x0F)]
        if 0xA0 <= b <= 0xBF:
            return self.take(b & 0x1F).decode("utf-8", "replace")
        fixed = {
            0xC0: lambda: None,
            0xC2: lambda: False,
            0xC3: lambda: True,
            0xC4: lambda: self.take(self.uint(1)),
            0xC5: lambda: self.take(self.uint(2)),
            0xC6: lambda: self.take(self.uint(4)),
            0xCA: lambda: struct.unpack(">f", self.take(4))[0],
            0xCB: lambda: struct.unpack(">d", self.take(8))[0],
            0xCC: lambda: self.uint(1),
            0xCD: lambda: self.uint(2),
            0xCE: lambda: self.uint(4),
            0xCF: lambda: self.uint(8),
            0xD0: lambda: struct.unpack(">b", self.take(1))[0],
            0xD1: lambda: struct.unpack(">h", self.take(2))[0],
            0xD2: lambda: struct.unpack(">i", self.take(4))[0],
            0xD3: lambda: struct.unpack(">q", self.take(8))[0],
            0xD9: lambda: self.take(self.uint(1)).decode("utf-8", "replace"),
            0xDA: lambda: self.take(self.uint(2)).decode("utf-8", "replace"),
            0xDB: lambda: self.take(self.uint(4)).decode("utf-8", "replace"),
            0xDC: lambda: [self.unpack() for _ in range(self.uint(2))],
            0xDD: lambda: [self.unpack() for _ in range(self.uint(4))],
            0xDE: lambda: self.map(self.uint(2)),
            0xDF: lambda: self.map(self.uint(4)),
        }
        if b not in fixed:
            raise ValueError("unsupported MessagePack type 0x%02x" % b)
        return fixed[b]()

    def uint(self, n):
        return int.from_bytes(self.take(n), "big")

    def map(self, n):
        out = {}
        for _ in range(n):
            key = self.unpack()
            out[key] = self.unpack()
        return out


def unpack(data):
    """The value MessagePack bytes `data` encode."""
    return Unpacker(data).unpack()


# ---------------------------------------------------------------- framing


class Channel:
    """Protocol frames over a pair of binary files."""

    def __init__(self, reader, writer):
        self.reader = reader
        self.writer = writer
        self.lock = threading.Lock()

    def send(self, message):
        payload = bytearray()
        pack(message, payload)
        frame = HEADER.pack(MAGIC, PROTOCOL_VERSION, 0, len(payload)) + bytes(payload)
        with self.lock:
            self.writer.write(frame)
            self.writer.flush()

    def read_exact(self, n):
        chunks = []
        while n > 0:
            chunk = self.reader.read(n)
            if not chunk:
                return None
            chunks.append(chunk)
            n -= len(chunk)
        return b"".join(chunks)

    def receive(self):
        """The next control message, or None when the IDE has gone."""
        while True:
            head = self.read_exact(HEADER.size)
            if head is None:
                return None
            magic, version, kind, length = HEADER.unpack(head)
            if magic != MAGIC or version != PROTOCOL_VERSION or length > MAX_PAYLOAD:
                return None
            payload = self.read_exact(length)
            if payload is None:
                return None
            if kind == 0:
                return unpack(payload)


# ------------------------------------------------------------ output


class Output:
    """A text stream that sends what is written as `stream` messages."""

    encoding = "utf-8"
    errors = "replace"

    def __init__(self, agent, name):
        self.agent = agent
        self.name = name

    def write(self, text):
        if not isinstance(text, str):
            text = str(text)
        if text:
            self.agent.send(
                {"type": "stream", "id": self.agent.current, "name": self.name, "text": text}
            )
        return len(text)

    def writelines(self, lines):
        for line in lines:
            self.write(line)

    def flush(self):
        pass

    def isatty(self):
        return False

    def readable(self):
        return False

    def writable(self):
        return True

    def fileno(self):
        raise OSError("DataWorks output has no file descriptor")


# ------------------------------------------------------------ frames


def type_name(value):
    t = type(value)
    module = t.__module__
    if module == "builtins":
        return t.__qualname__
    root = module.split(".")[0]
    if root in ("polars", "pandas", "numpy", "pyarrow"):
        module = root
    return "%s.%s" % (module, t.__qualname__)


def frame_kind(value):
    """'polars' or 'pandas' for values the IDE can open as a table."""
    name = type_name(value)
    if name in ("polars.DataFrame", "polars.Series"):
        return "polars"
    if name in ("pandas.DataFrame", "pandas.Series"):
        return "pandas"
    return None


def shape_of(value):
    shape = getattr(value, "shape", None)
    if isinstance(shape, tuple) and all(isinstance(n, int) for n in shape):
        return [int(n) for n in shape]
    return []


def summary(value):
    """A short description: the size of collections, else the repr."""
    shape = shape_of(value)
    if frame_kind(value) and shape:
        if len(shape) == 1:
            return "{:,} rows".format(shape[0])
        return "{:,} rows × {:,} columns".format(shape[0], shape[1])
    if shape:
        return " × ".join("{:,}".format(n) for n in shape)
    if isinstance(value, (list, tuple, set, frozenset, dict)):
        return "{:,} items".format(len(value))
    try:
        text = repr(value)
    except Exception as e:  # noqa: BLE001 - a broken __repr__ is the user's
        text = "<repr failed: %s>" % type(e).__name__
    text = " ".join(text.split())
    if len(text) > SUMMARY_CHARS:
        text = text[: SUMMARY_CHARS - 1] + "…"
    return text


def export_frame(value, path):
    """Writes `value` to an Arrow IPC file at `path`; returns (rows, columns)."""
    kind = frame_kind(value)
    if kind == "polars":
        import polars as pl

        frame = value.to_frame() if isinstance(value, pl.Series) else value
        frame.write_ipc(path)
        return frame.height, frame.width
    if kind == "pandas":
        import pandas as pd

        frame = value.to_frame() if isinstance(value, pd.Series) else value
        if not isinstance(frame.index, pd.RangeIndex):
            frame = frame.reset_index()
        frame.columns = [str(c) for c in frame.columns]
        try:
            import polars as pl

            pl.from_pandas(frame).write_ipc(path)
        except ImportError:
            frame.reset_index(drop=True).to_feather(path)
        return len(frame), len(frame.columns)
    raise TypeError("%s is not a DataFrame" % type_name(value))


# ------------------------------------------------------------ plots


def is_figure(value):
    """Whether `value` is a matplotlib Figure."""
    return any(
        c.__module__ == "matplotlib.figure" and c.__name__ == "Figure"
        for c in type(value).__mro__
    )


def figure_png(figure):
    """The PNG bytes of a matplotlib figure."""
    out = io.BytesIO()
    figure.savefig(out, format="png", dpi=figure.dpi * PLOT_SCALE, bbox_inches="tight")
    return out.getvalue()


def inline_backend(agent):
    """The `dataworks_inline` module matplotlib loads as its backend.

    It draws with Agg, and its `show` sends every open figure to the IDE.
    """
    module = types.ModuleType(INLINE_MODULE)
    module.__doc__ = "Shows matplotlib figures in the DataWorks Python Console."

    def show(*args, **kwargs):
        agent.send_figures()

    def lookup(name):
        # Agg is imported once matplotlib asks, so the agent starts fast.
        if name == "FigureCanvas":
            from matplotlib.backends.backend_agg import FigureCanvasAgg

            module.FigureCanvas = FigureCanvasAgg
            agent.inline = True
            return FigureCanvasAgg
        raise AttributeError(name)

    module.show = show
    module.__getattr__ = lookup
    return module


# ---------------------------------------------------------------- agent


def hidden(name, value):
    """Whether the variables list leaves `name` out."""
    if name.startswith("_"):
        return True
    return isinstance(
        value,
        (types.ModuleType, types.FunctionType, types.BuiltinFunctionType, type, types.MethodType),
    )


def interrupt_main():
    """Raises KeyboardInterrupt in the main thread, waking it from a sleep
    or a blocking call: a real signal does, `interrupt_main` alone does not."""
    if hasattr(signal, "pthread_kill"):
        signal.pthread_kill(threading.main_thread().ident, signal.SIGINT)
    elif hasattr(signal, "raise_signal"):
        # Windows: Python's handler runs in the main thread and sets the
        # event its sleeps and waits watch.
        signal.raise_signal(signal.SIGINT)
    else:
        _thread.interrupt_main()


# -------------------------------------------------------------- completion

# The text before the cursor: a dotted name, then a dot and the word typed.
ATTRIBUTE = re.compile(r"([A-Za-z_][\w]*(?:\.[A-Za-z_]\w*)*)\.(\w*)$")
# A subscript with a string being typed: frame["col or frame['col.
SUBSCRIPT = re.compile(r"([A-Za-z_][\w]*(?:\.[A-Za-z_]\w*)*)\[\s*(['\"])([^'\"\\]*)$")
NAME = re.compile(r"(\w*)$")


def resolve(namespace, dotted):
    """The value a dotted name refers to, without calling anything but
    attribute lookups; None when it does not resolve."""
    parts = dotted.split(".")
    if parts[0] in namespace:
        value = namespace[parts[0]]
    elif hasattr(builtins, parts[0]):
        value = getattr(builtins, parts[0])
    else:
        return None
    for part in parts[1:]:
        try:
            value = getattr(value, part)
        except Exception:  # noqa: BLE001 - any failing lookup means no completions
            return None
    return value


def kind_of(value, attribute=False):
    if isinstance(value, types.ModuleType):
        return "module"
    if isinstance(value, type):
        return "class"
    if callable(value):
        return "method" if attribute else "function"
    return "variable"


def column_names(value):
    """The column names of a frame, with their types."""
    if frame_kind(value) is None:
        return []
    try:
        names = [str(n) for n in value.columns]
        dtypes = getattr(value, "dtypes", None)
        if hasattr(dtypes, "items"):
            kinds = {str(k): str(v) for k, v in dtypes.items()}
        elif isinstance(dtypes, list):
            kinds = {n: str(v) for n, v in zip(names, dtypes)}
        else:
            kinds = {}
        return [(n, kinds.get(n)) for n in names]
    except Exception:  # noqa: BLE001
        return []


def keys_of(value):
    """Items for what may go in `value[...]`: a frame's columns, else the
    string keys of a mapping."""
    if isinstance(value, dict):
        return [item(k, "variable", type_name(v)) for k, v in value.items() if isinstance(k, str)]
    return [item(n, "column", d) for n, d in column_names(value)]


def ranked(candidates, typed):
    """Candidates whose label starts with what was typed: case-sensitive
    matches first, then the rest, each in order; private names only when
    the typed word starts with an underscore."""
    low = typed.lower()
    exact, loose = [], []
    seen = set()
    for item in candidates:
        name = item["label"]
        if name in seen or (name.startswith("_") and not typed.startswith("_")):
            continue
        if name.startswith(typed):
            exact.append(item)
        elif name.lower().startswith(low):
            loose.append(item)
        else:
            continue
        seen.add(name)
    key = lambda item: (item["label"].lower(), item["label"])  # noqa: E731
    return (sorted(exact, key=key) + sorted(loose, key=key))[:MAX_COMPLETIONS]


def item(label, kind, detail=None):
    return {"label": label, "kind": kind, "detail": detail, "insert_text": None}


def complete(namespace, before):
    """What may follow `before`, the text up to the cursor: the length in
    characters of the word replaced, and the candidates."""
    line = before.rsplit("\n", 1)[-1]
    found = SUBSCRIPT.search(line)
    if found:
        value = resolve(namespace, found.group(1))
        typed = found.group(3)
        return len(typed), ranked(keys_of(value), typed)
    found = ATTRIBUTE.search(line)
    if found:
        value = resolve(namespace, found.group(1))
        typed = found.group(2)
        if value is None:
            return len(typed), []
        items = []
        for name, kind in column_names(value):
            if name.isidentifier():
                items.append(item(name, "column", kind))
        try:
            names = dir(value)
        except Exception:  # noqa: BLE001
            names = []
        for name in names:
            try:
                attr = getattr(value, name)
            except Exception:  # noqa: BLE001
                items.append(item(name, "other"))
                continue
            items.append(item(name, kind_of(attr, attribute=True), type_name(attr)))
        return len(typed), ranked(items, typed)
    typed = NAME.search(line).group(1)
    if typed[:1].isdigit():
        return len(typed), []
    items = []
    for name, value in namespace.items():
        if name not in ("__builtins__", "__name__"):
            items.append(item(name, kind_of(value), type_name(value)))
    items += [item(k, "keyword") for k in keyword.kwlist]
    for name in dir(builtins):
        items.append(item(name, kind_of(getattr(builtins, name)), None))
    return len(typed), ranked(items, typed)


# ------------------------------------------------------------- diagnostics


def byte_offset(lines, line, column):
    """The byte offset of 1-based `line` and 0-based character `column`
    in the text split into `lines` (line breaks kept)."""
    if line < 1:
        return 0
    if line > len(lines):
        return sum(len(l.encode("utf-8")) for l in lines)
    before = sum(len(l.encode("utf-8")) for l in lines[: line - 1])
    text = lines[line - 1]
    column = min(max(column, 0), len(text.rstrip("\r\n")))
    return before + len(text[:column].encode("utf-8"))


def visible(data, start, end):
    """A range that covers at least one character: an error at the end of
    a line (or of the text) covers the character before it."""
    start = min(start, len(data))
    if end > start and data[start:end] not in (b"\n", b"\r\n"):
        return start, end
    at_break = start == len(data) or data[start : start + 1] in (b"\n", b"\r")
    if at_break and start > 0 and data[start - 1 : start] not in (b"\n", b"\r"):
        start -= 1
        while start > 0 and (data[start] & 0xC0) == 0x80:
            start -= 1
    end = start
    while end < len(data):
        end += 1
        if end == len(data) or (data[end] & 0xC0) != 0x80:
            break
    return start, end


def diagnose(code):
    """The syntax error in `code`, as Python's parser reports it; the code
    is parsed, not run."""
    try:
        compile(code, "<file>", "exec", ast.PyCF_ONLY_AST, dont_inherit=True)
    except SyntaxError as e:
        lines = code.splitlines(keepends=True)
        line = e.lineno or 1
        column = (e.offset or 1) - 1
        start = byte_offset(lines, line, column)
        end_line = getattr(e, "end_lineno", None) or line
        end_column = (getattr(e, "end_offset", None) or 0) - 1
        end = byte_offset(lines, end_line, end_column)
        start, end = visible(code.encode("utf-8"), start, end)
        return [
            {
                "range": {"start": start, "end": end},
                "severity": "error",
                "message": e.msg,
                "code": None,
            }
        ]
    except (ValueError, OverflowError) as e:  # null bytes, huge literals
        return [
            {"range": {"start": 0, "end": 0}, "severity": "error", "message": str(e), "code": None}
        ]
    return []


# ------------------------------------------------------------ documentation

# The dotted name the cursor is in, split at the cursor.
NAME_BEFORE = re.compile(r"[\w.]*$")
NAME_AFTER = re.compile(r"^\w*")
# numpydoc sections whose entries are listed one by one.
LISTED = ("Parameters", "Other Parameters", "Returns", "Yields", "Raises", "Attributes")
# numpydoc sections left out: code that prose rendering would garble.
SKIPPED = ("Examples",)


def name_at(code, cursor):
    """The dotted name around byte `cursor` of `code`, and its byte range."""
    data = code.encode("utf-8")
    cursor = min(max(cursor, 0), len(data))
    left = data[:cursor].decode("utf-8", "replace")
    right = data[cursor:].decode("utf-8", "replace")
    head = NAME_BEFORE.search(left).group().lstrip(".")
    tail = NAME_AFTER.match(right).group()
    name = (head + tail).rstrip(".")
    if not name or name[0].isdigit() or ".." in name:
        return None
    start = cursor - len(head.encode("utf-8"))
    return name, start, start + len(name.encode("utf-8"))


def paragraphs(lines):
    """Prose lines as paragraphs: wrapped lines joined, blank lines kept as
    paragraph breaks."""
    out, current = [], []
    for line in lines:
        if line.strip():
            current.append(line.strip())
        elif current:
            out.append(" ".join(current))
            current = []
    if current:
        out.append(" ".join(current))
    return "\n\n".join(out)


def listed(lines):
    """numpydoc entries: an unindented `name : type` line, then its
    indented description."""
    items = []
    for line in lines:
        if not line.strip():
            if items:
                items[-1][1].append("")
        elif line[:1].isspace() and items:
            items[-1][1].append(line)
        else:
            name, _, kind = line.partition(" : ")
            name = name.strip() + (": " + kind.strip() if kind.strip() else "")
            items.append((name, []))
    return [{"name": n, "text": paragraphs(t)} for n, t in items]


def doc_parts(text):
    """A docstring as its first paragraph and the sections after it."""
    lines = text.expandtabs().splitlines()
    first = 0
    while first < len(lines) and lines[first].strip():
        first += 1
    summary = paragraphs(lines[:first])
    sections, title, body = [], "", []

    def close():
        if title in SKIPPED:
            return
        if title in LISTED:
            items = listed(body)
            if items:
                sections.append({"title": title, "text": "", "items": items})
            return
        text = paragraphs(body)
        if text:
            sections.append({"title": title, "text": text, "items": []})

    rest = lines[first:]
    i = 0
    while i < len(rest):
        underline = rest[i + 1].strip() if i + 1 < len(rest) else ""
        if rest[i].strip() and len(underline) >= 3 and set(underline) == {"-"}:
            close()
            title, body = rest[i].strip(), []
            i += 2
            continue
        body.append(rest[i])
        i += 1
    close()
    return summary, sections


def signature_of(name, value):
    try:
        return name + str(inspect.signature(value))
    except (TypeError, ValueError):
        return name + "(...)"


def document(namespace, code, cursor):
    """Quick Documentation for the name at `cursor`, from the session's
    namespace; nothing is called but attribute lookups."""
    found = name_at(code, cursor)
    if found is None:
        return None
    name, start, end = found
    value = resolve(namespace, name)
    if value is None and name.split(".")[0] not in namespace:
        return None
    short = name.rsplit(".", 1)[-1]
    source = None
    summary, sections = "", []
    if isinstance(value, types.ModuleType):
        definition = "module " + value.__name__
        source = value.__name__
        summary, sections = doc_parts(inspect.getdoc(value) or "")
    elif callable(value):
        definition = signature_of(short, value)
        if isinstance(value, type):
            definition = "class " + definition
        module = getattr(value, "__module__", None)
        if isinstance(module, str) and module != "__main__":
            root = module.split(".")[0]
            source = root if root in ("polars", "pandas", "numpy", "pyarrow") else module
        # Library objects inherit documentation; the user's own say what
        # they say, or nothing.
        own = getattr(value, "__doc__", None)
        doc = inspect.getdoc(value) if source else (inspect.cleandoc(own) if isinstance(own, str) else "")
        summary, sections = doc_parts(doc or "")
    else:
        definition = name + ": " + type_name(value)
        summary = summary_of_value(value)
        columns = column_names(value)
        if columns:
            items = [{"name": n, "text": d or ""} for n, d in columns]
            sections = [{"title": "Columns", "text": "", "items": items}]
        elif isinstance(value, dict):
            items = [{"name": k, "text": type_name(v)} for k, v in value.items() if isinstance(k, str)]
            if items:
                sections = [{"title": "Keys", "text": "", "items": items[:MAX_COMPLETIONS]}]
    return {
        "name": name,
        "range": {"start": start, "end": end},
        "definition": definition,
        "source": source,
        "summary": summary,
        "sections": sections,
    }


def fit_width(columns):
    """Makes what prints fit `columns` characters a line: `COLUMNS`, which
    `shutil.get_terminal_size` reads, and the print widths of the table
    libraries loaded."""
    if not columns:
        return
    os.environ["COLUMNS"] = str(columns)
    settings = (
        ("pandas", lambda m: m.set_option("display.width", columns)),
        ("numpy", lambda m: m.set_printoptions(linewidth=columns)),
        ("polars", lambda m: m.Config.set_tbl_width_chars(columns)),
    )
    for name, apply in settings:
        module = sys.modules.get(name)
        if module is not None:
            try:
                apply(module)
            except Exception:  # noqa: BLE001 - an old version without the setting
                pass


def summary_of_value(value):
    try:
        return summary(value)
    except Exception:  # noqa: BLE001 - a value that cannot say what it is
        return ""


class Agent:
    def __init__(self, channel):
        self.channel = channel
        self.current = 0
        self.busy = False
        # Whether matplotlib draws with the inline backend.
        self.inline = False
        self.requests = queue.Queue()
        self.namespace = {"__name__": "__main__", "__builtins__": __builtins__}
        # Characters per line of the IDE's console, once it says.
        self.width = None

    def send(self, message):
        self.channel.send(message)

    # -- the reader thread: requests are queued, interrupts act at once

    def read(self):
        while True:
            message = self.channel.receive()
            if message is None:
                self.requests.put({"type": "shutdown"})
                return
            if message.get("type") == "interrupt":
                if self.busy:
                    interrupt_main()
                continue
            self.requests.put(message)

    def serve(self):
        threading.Thread(target=self.read, name="dataworks-reader", daemon=True).start()
        while True:
            try:
                message = self.requests.get()
            except KeyboardInterrupt:
                # An interrupt that lands once the run is over is dropped.
                continue
            kind = message.get("type")
            if kind == "shutdown":
                return
            handler = getattr(self, "on_" + str(kind), None)
            if handler is not None:
                try:
                    handler(message)
                except KeyboardInterrupt:
                    pass

    # -- requests

    def on_hello(self, message):
        self.send(
            {
                "type": "welcome",
                "protocol_version": PROTOCOL_VERSION,
                "agent": {
                    "language": "python",
                    "language_version": "%d.%d.%d" % sys.version_info[:3],
                    "agent_version": AGENT_VERSION,
                    "pid": os.getpid(),
                },
                "capabilities": [
                    "execute",
                    "variables",
                    "rich_display",
                    "complete",
                    "diagnostics",
                    "inspect",
                ],
            }
        )

    def on_execute(self, message):
        rid = message["id"]
        code = message.get("code", "")
        filename = message.get("file") or "<cell>"
        # Blank lines first, so line numbers match the file.
        source = "\n" * int(message.get("line") or 0) + code
        started = time.perf_counter()
        fit_width(self.width)
        self.current = rid
        self.busy = True
        status = "ok"
        try:
            self.run(source, filename)
        except KeyboardInterrupt:
            status = "interrupted"
            self.send_error(rid, sys.exc_info()[1])
        except BaseException as e:  # noqa: BLE001 - report everything the code raises
            if isinstance(e, SystemExit):
                status = "ok" if e.code in (None, 0) else "error"
            else:
                status = "error"
            if status == "error":
                self.send_error(rid, e)
        finally:
            self.busy = False
            # As in a notebook, what the code drew shows once it is done,
            # even when it failed part way.
            self.send_figures()
            sys.stdout.flush()
            sys.stderr.flush()
        self.send(
            {
                "type": "execute_done",
                "id": rid,
                "status": status,
                "duration_us": int((time.perf_counter() - started) * 1e6),
            }
        )

    def run(self, source, filename):
        tree = ast.parse(source, filename=filename, mode="exec")
        last = None
        if tree.body and isinstance(tree.body[-1], ast.Expr):
            value = tree.body[-1].value
            docstring = (
                len(tree.body) == 1
                and isinstance(value, ast.Constant)
                and isinstance(value.value, str)
            )
            if not docstring:
                last = ast.Expression(tree.body.pop().value)
        exec(compile(tree, filename, "exec"), self.namespace)
        if last is not None:
            value = eval(compile(last, filename, "eval"), self.namespace)
            if value is not None:
                self.namespace["_"] = value
                self.show(value)

    def show(self, value):
        if is_figure(value):
            self.send_figure(value)
            return
        try:
            text = repr(value)
        except Exception as e:  # noqa: BLE001 - a broken __repr__ is the user's
            text = "<repr failed: %s: %s>" % (type(e).__name__, e)
        self.send(
            {
                "type": "display",
                "id": self.current,
                "mime": "text/plain",
                "data": text.encode("utf-8", "replace"),
            }
        )

    def send_figures(self):
        """Sends every figure open in pyplot, then closes them."""
        pyplot = sys.modules.get("matplotlib.pyplot")
        if not self.inline or pyplot is None:
            return
        try:
            for number in pyplot.get_fignums():
                self.send_figure(pyplot.figure(number))
            pyplot.close("all")
        except Exception as e:  # noqa: BLE001 - reported, the session goes on
            sys.stderr.write("Could not show the figures: %s: %s\n" % (type(e).__name__, e))

    def send_figure(self, figure):
        """Sends `figure` as a PNG; closes it if pyplot has it open."""
        try:
            data = figure_png(figure)
        except Exception as e:  # noqa: BLE001 - a figure that cannot draw is the user's
            sys.stderr.write("Could not draw the figure: %s: %s\n" % (type(e).__name__, e))
            return
        pyplot = sys.modules.get("matplotlib.pyplot")
        number = getattr(figure, "number", None)
        if pyplot is not None and number is not None and number in pyplot.get_fignums():
            pyplot.close(figure)
        self.send({"type": "display", "id": self.current, "mime": "image/png", "data": data})

    def send_error(self, rid, error):
        tb = traceback.TracebackException.from_exception(error)
        # The agent's own frames say nothing about the user's code.
        tb.stack = traceback.StackSummary.from_list(
            [f for f in tb.stack if os.path.abspath(f.filename) != THIS_FILE]
        )
        self.send(
            {
                "type": "error",
                "id": rid,
                "name": type(error).__name__,
                "value": str(error),
                "traceback": "".join(tb.format()).splitlines(),
            }
        )

    def on_complete(self, message):
        code = message.get("code", "")
        data = code.encode("utf-8")
        cursor = min(max(int(message.get("cursor") or 0), 0), len(data))
        before = data[:cursor].decode("utf-8", "replace")
        try:
            typed, items = complete(self.namespace, before)
        except Exception:  # noqa: BLE001 - no completions rather than no answer
            typed, items = 0, []
        start = cursor - len(before[len(before) - typed :].encode("utf-8")) if typed else cursor
        self.send(
            {
                "type": "completions",
                "id": message["id"],
                "replace": {"start": start, "end": cursor},
                "items": items,
            }
        )

    def on_set_width(self, message):
        columns = message.get("columns")
        if isinstance(columns, int) and columns > 0:
            self.width = columns
            fit_width(columns)

    def on_inspect(self, message):
        try:
            doc = document(self.namespace, message.get("code", ""), int(message.get("cursor") or 0))
        except Exception:  # noqa: BLE001 - no documentation rather than no answer
            doc = None
        self.send({"type": "inspection", "id": message["id"], "doc": doc})

    def on_diagnose(self, message):
        try:
            items = diagnose(message.get("code", ""))
        except Exception:  # noqa: BLE001 - no findings rather than no answer
            items = []
        self.send({"type": "diagnostics", "id": message["id"], "items": items})

    def on_list_variables(self, message):
        items = []
        for name, value in sorted(self.namespace.items()):
            if hidden(name, value):
                continue
            items.append(
                {
                    "name": name,
                    "type_name": type_name(value),
                    "summary": summary(value),
                    "shape": shape_of(value),
                    "is_frame": frame_kind(value) is not None,
                }
            )
        self.send({"type": "variables", "id": message["id"], "items": items})

    def on_export_frame(self, message):
        rid = message["id"]
        name = message.get("name", "")
        path = message.get("path", "")
        try:
            if name not in self.namespace:
                raise NameError("name %r is not defined" % name)
            folder = os.path.dirname(path)
            if folder:
                os.makedirs(folder, exist_ok=True)
            rows, columns = export_frame(self.namespace[name], path)
        except Exception as e:  # noqa: BLE001 - reported to the IDE
            self.send_error(rid, e)
            return
        self.send(
            {"type": "frame_exported", "id": rid, "path": path, "rows": rows, "columns": columns}
        )


class SocketWriter:
    """Writes to a socket as to a binary file."""

    def __init__(self, sock):
        self.sock = sock

    def write(self, data):
        self.sock.sendall(data)

    def flush(self):
        pass


def connect(address, token):
    """Opens the protocol's TCP connection to the IDE at "host:port"."""
    import socket

    host, _, port = address.rpartition(":")
    sock = socket.create_connection((host, int(port)))
    sock.setsockopt(socket.IPPROTO_TCP, socket.TCP_NODELAY, 1)
    sock.sendall(token.encode() + b"\n")
    return sock.makefile("rb", buffering=0), SocketWriter(sock)


def main():
    address = os.environ.get("DATAWORKS_DWP_ADDRESS")
    if address:
        # The protocol goes over TCP; what child processes print to the
        # standard output is plain text the IDE shows as output.
        reader, writer = connect(address, os.environ.get("DATAWORKS_DWP_TOKEN", ""))
    else:
        # The protocol keeps the process's own stdin and stdout; output
        # written below Python goes to stderr.
        reader = os.fdopen(os.dup(0), "rb", buffering=0)
        writer = os.fdopen(os.dup(1), "wb", buffering=0)
        os.dup2(2, 1)
    # The code run gets an empty stdin.
    null = os.open(os.devnull, os.O_RDONLY)
    os.dup2(null, 0)
    os.close(null)
    agent = Agent(Channel(reader, writer))
    # matplotlib draws into the console, not windows.
    os.environ["MPLBACKEND"] = INLINE_BACKEND
    sys.modules[INLINE_MODULE] = inline_backend(agent)
    sys.stdout = Output(agent, "stdout")
    sys.stderr = Output(agent, "stderr")
    sys.stdin = open(os.devnull, "r")
    sys.argv = [""]
    # As in an interactive console, modules next to the code are found:
    # the project folder, not this file's, comes first.
    sys.path[0] = os.getcwd()
    agent.serve()


if __name__ == "__main__":
    main()
