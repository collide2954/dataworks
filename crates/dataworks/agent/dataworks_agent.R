# SPDX-License-Identifier: Apache-2.0
#
# The DataWorks R agent.
#
# DataWorks starts this script with the Rscript of the project's environment
# and talks to it over the DataWorks Engine Protocol (docs/protocol.md) on the
# local TCP connection DATAWORKS_DWP_ADDRESS names, or else on its standard
# input and output. It runs code in the global environment, which
# lasts as long as the session, reports printed output, values, messages,
# warnings and errors, lists the variables, writes data frames to files the
# IDE opens as tables, and sends plots as PNG images the console shows inline.
#
# It needs nothing but base R: MessagePack is coded here. R reads no requests
# while code runs, so the IDE interrupts a run with SIGINT, or on Windows
# Ctrl+C at the agent's console (the agent says `interrupt_signal` in its
# welcome).
#
# Everything lives in a local environment, so the global environment holds
# only what the user's code makes.

local({
  PROTOCOL_VERSION <- 1L
  AGENT_VERSION <- "0.1.0"
  MAX_PAYLOAD <- 256 * 1024 * 1024
  # The longest value shown in the variables list.
  SUMMARY_CHARS <- 120L
  # Plots are drawn at twice their resolution; the IDE shows them at half
  # their pixel size, so they stay sharp on high-density screens. The size
  # and type match the Python agent's matplotlib figures.
  PLOT_SCALE <- 2
  PLOT_DPI <- 100 * PLOT_SCALE
  PLOT_WIDTH_IN <- 6.4
  PLOT_HEIGHT_IN <- 4.8
  PLOT_POINTSIZE <- 10

  # ------------------------------------------------------------ MessagePack

  # `x`, a whole number in [0, 2^(8n)), as n big-endian bytes.
  be_bytes <- function(x, n) {
    out <- raw(n)
    for (i in n:1) {
      out[i] <- as.raw(x %% 256)
      x <- x %/% 256
    }
    out
  }

  pack_str <- function(s) {
    if (is.na(s)) return(as.raw(0xc0))
    b <- charToRaw(enc2utf8(s))
    n <- length(b)
    if (n < 32L) c(as.raw(0xa0 + n), b) else c(as.raw(0xdb), be_bytes(n, 4L), b)
  }

  pack_int <- function(v) {
    if (v >= 0) {
      if (v < 128) return(as.raw(v))
      return(c(as.raw(0xcf), be_bytes(v, 8L)))
    }
    if (v >= -32) return(as.raw(256 + v))
    hi <- floor(v / 2^32)
    c(as.raw(0xd3), be_bytes(hi + 2^32, 4L), be_bytes(v - hi * 2^32, 4L))
  }

  # The MessagePack encoding of `v`: a named list is a map, any other list or
  # a vector longer or shorter than one is an array, and a vector of length
  # one is a scalar. Whole numbers are integers, as the protocol's ids,
  # counts and durations are.
  pack <- function(v) {
    if (is.null(v)) return(as.raw(0xc0))
    if (is.list(v)) {
      n <- length(v)
      keys <- names(v)
      if (!is.null(keys)) {
        body <- lapply(seq_len(n), function(i) c(pack_str(keys[[i]]), pack(v[[i]])))
        return(c(as.raw(0xdf), be_bytes(n, 4L), unlist(body, use.names = FALSE)))
      }
      body <- lapply(v, pack)
      return(c(as.raw(0xdd), be_bytes(n, 4L), unlist(body, use.names = FALSE)))
    }
    if (is.raw(v)) return(c(as.raw(0xc6), be_bytes(length(v), 4L), v))
    if (length(v) != 1L) return(pack(unname(as.list(v))))
    if (is.factor(v)) return(pack_str(as.character(v)))
    if (is.na(v)) return(as.raw(0xc0))
    if (is.logical(v)) return(as.raw(if (v) 0xc3 else 0xc2))
    if (is.character(v)) return(pack_str(v))
    if (is.numeric(v)) {
      if (is.finite(v) && v == trunc(v) && abs(v) < 2^53) return(pack_int(v))
      return(c(as.raw(0xcb), writeBin(as.double(v), raw(), size = 8L, endian = "big")))
    }
    pack_str(paste(format(v), collapse = " "))
  }

  # The value MessagePack bytes `bytes` encode: maps are named lists, arrays
  # lists, strings UTF-8 and binary raw vectors.
  unpack <- function(bytes) {
    at <- 0
    take <- function(n) {
      if (n == 0) return(raw(0))
      if (at + n > length(bytes)) stop("truncated MessagePack value")
      chunk <- bytes[(at + 1):(at + n)]
      at <<- at + n
      chunk
    }
    uint <- function(n) {
      v <- 0
      for (x in as.integer(take(n))) v <- v * 256 + x
      v
    }
    str <- function(n) {
      s <- rawToChar(take(n))
      Encoding(s) <- "UTF-8"
      s
    }
    arr <- function(n) {
      out <- vector("list", n)
      for (i in seq_len(n)) {
        v <- value()
        if (!is.null(v)) out[[i]] <- v
      }
      out
    }
    map <- function(n) {
      out <- list()
      for (i in seq_len(n)) {
        key <- as.character(value())
        out[key] <- list(value())
      }
      out
    }
    value <- function() {
      b <- as.integer(take(1))
      if (b < 0x80) return(b)
      if (b >= 0xe0) return(b - 256L)
      if (b <= 0x8f) return(map(b - 0x80))
      if (b <= 0x9f) return(arr(b - 0x90))
      if (b <= 0xbf) return(str(b - 0xa0))
      if (b == 0xc0) return(NULL)
      if (b == 0xc2) return(FALSE)
      if (b == 0xc3) return(TRUE)
      if (b >= 0xc4 && b <= 0xc6) return(take(uint(2^(b - 0xc4))))
      if (b == 0xca) return(readBin(take(4), "double", size = 4L, endian = "big"))
      if (b == 0xcb) return(readBin(take(8), "double", size = 8L, endian = "big"))
      if (b >= 0xcc && b <= 0xcf) return(uint(2^(b - 0xcc)))
      if (b >= 0xd0 && b <= 0xd3) {
        n <- 2^(b - 0xd0)
        v <- uint(n)
        return(if (v >= 2^(8 * n - 1)) v - 2^(8 * n) else v)
      }
      if (b >= 0xd9 && b <= 0xdb) return(str(uint(2^(b - 0xd9))))
      if (b == 0xdc) return(arr(uint(2)))
      if (b == 0xdd) return(arr(uint(4)))
      if (b == 0xde) return(map(uint(2)))
      if (b == 0xdf) return(map(uint(4)))
      stop(sprintf("unsupported MessagePack type 0x%02x", b))
    }
    value()
  }

  # ---------------------------------------------------------------- framing

  address <- Sys.getenv("DATAWORKS_DWP_ADDRESS")
  if (nzchar(address)) {
    # The IDE listens on the loopback interface; the connection carries the
    # frames, and what child processes print to the standard output is
    # plain text the IDE shows as output.
    at <- regmatches(address, regexec("^(.*):([0-9]+)$", address))[[1L]]
    link <- socketConnection(host = at[2L], port = as.integer(at[3L]),
                             blocking = TRUE, open = "r+b",
                             timeout = 365L * 24L * 3600L)
    writeBin(charToRaw(paste0(Sys.getenv("DATAWORKS_DWP_TOKEN"), "\n")), link)
    flush(link)
    input <- link
    output <- link
  } else if (.Platform$OS.type == "windows") {
    # Windows opens standard output in text mode, which would corrupt frames.
    cat("On Windows the DataWorks R agent needs DATAWORKS_DWP_ADDRESS.\n",
        file = stderr())
    quit(save = "no", status = 3L)
  } else {
    # file("stdin") is the process's standard input, not R's console.
    input <- file("stdin", open = "rb")
    output <- file("/dev/stdout", open = "wb")
  }

  send <- function(message) {
    payload <- pack(message)
    header <- c(charToRaw("DW"), as.raw(PROTOCOL_VERSION), as.raw(0L),
                rev(be_bytes(length(payload), 4L)))
    # A frame is written whole, even when an interrupt arrives.
    suspendInterrupts({
      writeBin(c(header, payload), output)
      flush(output)
    })
  }

  read_exact <- function(n) {
    chunks <- list()
    got <- 0
    while (got < n) {
      chunk <- readBin(input, "raw", n - got)
      if (length(chunk) == 0L) return(NULL)
      chunks[[length(chunks) + 1L]] <- chunk
      got <- got + length(chunk)
    }
    unlist(chunks)
  }

  # The next control message, or NULL when the IDE has gone.
  receive <- function() {
    repeat {
      head <- read_exact(8L)
      if (is.null(head)) return(NULL)
      if (!identical(head[1:2], charToRaw("DW")) || as.integer(head[3]) != PROTOCOL_VERSION) {
        return(NULL)
      }
      length <- sum(as.integer(head[5:8]) * 256^(0:3))
      if (length > MAX_PAYLOAD) return(NULL)
      payload <- if (length == 0) raw(0) else read_exact(length)
      if (is.null(payload)) return(NULL)
      if (as.integer(head[4]) == 0L) return(unpack(payload))
    }
  }

  # ---------------------------------------------------------------- output

  send_stream <- function(rid, name, text) {
    if (length(text) && nzchar(text)) {
      send(list(type = "stream", id = rid, name = name, text = enc2utf8(text)))
    }
  }

  # What R prints goes to a text connection while code runs; it is sent
  # after each top-level expression, and before each message, so the IDE
  # sees output in the order it was written.
  out <- new.env()
  out$con <- NULL

  capture_start <- function() {
    out$con <- textConnection(NULL, open = "w")
    sink(out$con)
    out$depth <- sink.number()
  }

  # Ends the capture and sends what was printed. Sinks the code left open
  # above the agent's are closed too.
  capture_stop <- function(rid) {
    if (is.null(out$con)) return(invisible())
    while (sink.number() >= out$depth) sink()
    complete <- textConnectionValue(out$con)
    # A newline completes a last line printed without one; a line that
    # comes out empty means there was none.
    cat("\n", file = out$con)
    lines <- textConnectionValue(out$con)
    close(out$con)
    out$con <- NULL
    last <- lines[length(lines)]
    # paste0() would make one "\n" of no lines at all.
    if (length(complete)) complete <- paste0(complete, "\n")
    text <- paste0(c(complete, if (nzchar(last)) last), collapse = "")
    send_stream(rid, "stdout", text)
  }

  # Sends what was printed so far, unless the code captures output itself.
  capture_flush <- function(rid) {
    if (!is.null(out$con) && sink.number() == out$depth) {
      capture_stop(rid)
      capture_start()
    }
  }

  # R's printing functions send what was printed when they return, so a
  # statement that prints and then works shows its output as it comes.
  # Packages' code prints through the same functions.
  printed <- function() {
    tryCatch({
      rid <- current$id
      con <- out$con
      if (!is.null(rid) && !is.null(con) &&
          (length(textConnectionValue(con)) || isIncomplete(con))) {
        capture_flush(rid)
      }
    }, error = function(e) NULL)
    invisible()
  }

  # ----------------------------------------------------------------- plots

  # Plots go to PNG files, one device per run, opened when something is
  # drawn: R calls the `device` option when a plot needs a device.
  plot_dir <- tempfile("dataworks-plots-")
  dir.create(plot_dir)
  plots <- new.env()
  plots$devices <- integer()
  plots$count <- 0L

  open_device <- function(...) {
    plots$count <- plots$count + 1L
    grDevices::png(
      file.path(plot_dir, sprintf("plot-%06d-%%03d.png", plots$count)),
      width = PLOT_WIDTH_IN * PLOT_DPI,
      height = PLOT_HEIGHT_IN * PLOT_DPI,
      res = PLOT_DPI,
      pointsize = PLOT_POINTSIZE
    )
    plots$devices <- c(plots$devices, grDevices::dev.cur())
  }

  # Closes the run's devices and sends each page drawn.
  send_plots <- function(rid) {
    open <- grDevices::dev.list()
    for (d in plots$devices) {
      if (d %in% open) grDevices::dev.off(d)
    }
    plots$devices <- integer()
    for (f in sort(list.files(plot_dir, pattern = "\\.png$", full.names = TRUE))) {
      size <- file.info(f)$size
      data <- if (is.na(size) || size == 0) raw(0) else readBin(f, "raw", size)
      unlink(f)
      if (length(data)) send(list(type = "display", id = rid, mime = "image/png", data = data))
    }
  }

  # -------------------------------------------------------------- variables

  is_frame <- function(value) is.data.frame(value) || is.matrix(value)

  count <- function(n) format(n, big.mark = ",", scientific = FALSE, trim = TRUE)

  shape_of <- function(value) {
    d <- dim(value)
    if (!is.null(d)) return(as.numeric(d))
    if (is.atomic(value) || is.list(value)) return(length(value))
    numeric()
  }

  # A short description: the size of tables, else the first line of str().
  summary_of <- function(value) {
    if (is.data.frame(value)) {
      return(sprintf("%s rows × %s columns", count(nrow(value)), count(ncol(value))))
    }
    if (is.matrix(value)) {
      return(sprintf("%s × %s", count(nrow(value)), count(ncol(value))))
    }
    text <- tryCatch(
      utils::capture.output(utils::str(value, give.attr = FALSE, max.level = 0L,
                                       vec.len = 4L))[1L],
      error = function(e) paste0("<", class(value)[1L], ">")
    )
    text <- trimws(gsub("[[:space:]]+", " ", text))
    if (nchar(text) > SUMMARY_CHARS) text <- paste0(substr(text, 1L, SUMMARY_CHARS - 1L), "…")
    text
  }

  # ------------------------------------------------------------------ errors

  # A call as one line of code.
  one_line <- function(call) {
    text <- deparse(call, width.cutoff = 100L, nlines = 2L)
    if (length(text) > 1L) paste0(text[1L], " …") else text
  }

  # " at FILE#LINE" for a source reference, as R's traceback() says it.
  location <- function(ref) {
    if (is.null(ref)) return("")
    file <- attr(ref, "srcfile")$filename
    if (is.null(file) || !nzchar(file) || startsWith(file, "<")) return("")
    sprintf(" at %s#%d", file, ref[1L])
  }

  # The user's frames among `calls`: those after the agent's eval, without
  # the error handlers at the end.
  user_calls <- function(calls) {
    is_call_to <- function(call, names) {
      f <- call[[1L]]
      is.symbol(f) && as.character(f) %in% names
    }
    marks <- which(vapply(calls, is_call_to, logical(1), "dw_user_eval"))
    if (!length(marks)) return(list())
    evals <- which(vapply(calls, is_call_to, logical(1), "eval"))
    evals <- evals[evals > max(marks)]
    if (!length(evals)) return(list())
    calls <- calls[-seq_len(evals[1L])]
    while (length(calls)) {
      last <- calls[[length(calls)]]
      if (!is.symbol(last[[1L]]) || is_call_to(last, c("h", ".handleSimpleError"))) {
        calls <- calls[-length(calls)]
      } else {
        break
      }
    }
    calls
  }

  # Sends `e` with the frames that led to it, outermost first, then R's
  # "Error in call : message" line. `ref` is the top-level expression's
  # source reference, for a first frame that has none.
  send_error <- function(rid, e, calls = list(), ref = NULL) {
    lines <- character()
    for (j in seq_along(calls)) {
      call <- calls[[j]]
      at <- location(attr(call, "srcref"))
      if (!nzchar(at) && j == 1L) at <- location(ref)
      lines <- c(lines, sprintf("%d: %s%s", j, one_line(call), at))
    }
    message <- conditionMessage(e)
    call <- conditionCall(e)
    head <- if (is.null(call)) "Error: " else paste0("Error in ", one_line(call), " : ")
    lines <- c(lines, strsplit(paste0(head, message), "\n", fixed = TRUE)[[1L]])
    send(list(
      type = "error",
      id = rid,
      name = class(e)[1L],
      value = enc2utf8(message),
      traceback = as.list(enc2utf8(lines))
    ))
  }

  send_warnings <- function(rid, warnings) {
    if (!length(warnings)) return(invisible())
    say <- function(w) {
      call <- conditionCall(w)
      if (is.null(call)) conditionMessage(w)
      else paste0("In ", one_line(call), " : ", conditionMessage(w))
    }
    text <- if (length(warnings) == 1L) {
      paste0("Warning message:\n", say(warnings[[1L]]), "\n")
    } else {
      paste0("Warning messages:\n",
             paste0(seq_along(warnings), ": ", vapply(warnings, say, ""), "\n", collapse = ""))
    }
    send_stream(rid, "stderr", text)
  }

  # ---------------------------------------------------------------- running

  # Marks where the user's code starts on the stack.
  dw_user_eval <- function(expr) withVisible(eval(expr, globalenv()))

  # Prints a value as R's console would, and sends it as the run's value.
  show_value <- function(rid, value) {
    capture_flush(rid)
    con <- textConnection(NULL, open = "w")
    sink(con)
    tryCatch(
      if (isS4(value)) methods::show(value) else print(value),
      finally = sink()
    )
    lines <- textConnectionValue(con)
    close(con)
    if (length(lines)) {
      text <- enc2utf8(paste(lines, collapse = "\n"))
      send(list(type = "display", id = rid, mime = "text/plain", data = charToRaw(text)))
    }
  }

  # Runs one top-level expression; "ok" or "error".
  run_one <- function(rid, expr, ref) {
    calls <- list()
    warnings <- list()
    capture_start()
    on.exit({
      capture_stop(rid)
      send_warnings(rid, warnings)
    })
    tryCatch(
      withCallingHandlers(
        {
          result <- dw_user_eval(expr)
          if (result$visible) show_value(rid, result$value)
          "ok"
        },
        error = function(e) calls <<- sys.calls(),
        warning = function(w) {
          warnings[[length(warnings) + 1L]] <<- w
          invokeRestart("muffleWarning")
        },
        message = function(m) {
          capture_flush(rid)
          send_stream(rid, "stderr", conditionMessage(m))
          invokeRestart("muffleMessage")
        }
      ),
      error = function(e) {
        capture_stop(rid)
        send_warnings(rid, warnings)
        warnings <<- list()
        send_error(rid, e, user_calls(calls), ref)
        "error"
      }
    )
  }

  # Runs `code` from `file`, which starts on its 0-based `line`.
  run <- function(rid, code, file, line) {
    lines <- c(rep("", line), strsplit(gsub("\r\n", "\n", code, fixed = TRUE), "\n",
                                       fixed = TRUE)[[1L]])
    name <- if (is.null(file)) "<cell>" else file
    exprs <- tryCatch(
      parse(text = lines, keep.source = TRUE, srcfile = srcfilecopy(name, lines)),
      error = function(e) e
    )
    if (inherits(exprs, "error")) {
      send_error(rid, simpleError(conditionMessage(exprs)))
      return("error")
    }
    refs <- attr(exprs, "srcref")
    for (i in seq_along(exprs)) {
      expr <- exprs[i]
      attr(expr, "srcref") <- refs[i]
      if (run_one(rid, expr, refs[[i]]) != "ok") return("error")
    }
    "ok"
  }

  # --------------------------------------------------------------- completion

  # The most completions sent for one request.
  MAX_COMPLETIONS <- 200L
  RESERVED <- c(
    "if", "else", "repeat", "while", "function", "for", "in", "next", "break",
    "TRUE", "FALSE", "NULL", "Inf", "NaN", "NA", "NA_integer_", "NA_real_",
    "NA_character_", "NA_complex_"
  )

  # What R's own completer (the one the R console uses) offers for the
  # line up to the cursor: the token it completes and its candidates.
  r_completions <- function(line) {
    utils <- asNamespace("utils")
    utils$.assignLinebuffer(line)
    utils$.assignEnd(nchar(line))
    token <- utils$.guessTokenFromLine()
    utils$.completeToken()
    list(token = token, comps = utils$.retrieveCompletions())
  }

  # One candidate: its kind and a short type, found without running code.
  completion_item <- function(full, label) {
    env <- globalenv()
    kind <- "variable"
    detail <- NULL
    if (grepl("=\\s*$", full)) {
      kind <- "parameter"
      label <- sub("\\s*=\\s*$", "", label)
    } else if (grepl("::$", full)) {
      kind <- "module"
    } else if (label %in% RESERVED) {
      kind <- "keyword"
    } else if (grepl("[$@]", full)) {
      owner <- sub("[$@][^$@]*$", "", full)
      value <- if (make.names(owner) == owner) get0(owner, envir = env) else NULL
      if (is.data.frame(value) || is.list(value)) {
        kind <- if (is.data.frame(value)) "column" else "variable"
        column <- tryCatch(value[[label]], error = function(e) NULL)
        if (!is.null(column)) detail <- class(column)[1L]
      }
    } else {
      value <- tryCatch(get0(full, envir = env), error = function(e) NULL)
      if (is.function(value)) {
        kind <- "function"
        where <- environmentName(environment(value))
        if (nzchar(where) && !identical(where, "R_GlobalEnv")) detail <- where
      } else if (!is.null(value)) {
        detail <- class(value)[1L]
      }
    }
    list(label = enc2utf8(label), kind = kind, detail = detail, insert_text = enc2utf8(full))
  }

  complete <- function(code, cursor) {
    bytes <- charToRaw(code)
    cursor <- max(0L, min(as.integer(cursor), length(bytes)))
    before <- rawToChar(bytes[seq_len(cursor)])
    Encoding(before) <- "UTF-8"
    line <- sub(".*\n", "", before)
    found <- r_completions(line)
    token <- found$token
    comps <- utils::head(found$comps, MAX_COMPLETIONS)
    # The list shows the part after `$`, `@` or `::`, which is what the
    # range replaced starts at; what is inserted is the whole token.
    owner <- sub("[^$@:]*$", "", token)
    items <- lapply(comps, function(full) {
      shown <- if (startsWith(full, owner)) substring(full, nchar(owner) + 1L) else full
      completion_item(full, shown)
    })
    typed <- nchar(token, type = "bytes") - nchar(owner, type = "bytes")
    for (i in seq_along(items)) {
      items[[i]]$insert_text <- substring(comps[[i]], nchar(owner) + 1L)
    }
    list(start = cursor - typed, end = cursor, items = items)
  }

  # ------------------------------------------------------------ diagnostics

  # The syntax error in `code` as R's parser reports it (the code is parsed,
  # not run), with the byte range of the character it points at.
  diagnose <- function(code) {
    e <- tryCatch({
      parse(text = code, keep.source = FALSE)
      NULL
    }, error = function(e) e)
    if (is.null(e)) return(list())
    text <- conditionMessage(e)
    found <- regmatches(text, regexec("^<text>:([0-9]+):([0-9]+): ([^\n]*)", text))[[1]]
    if (length(found) == 0L) {
      return(list(finding(0L, 0L, enc2utf8(sub("\n.*", "", text)))))
    }
    line <- as.integer(found[2L])
    column <- as.integer(found[3L])
    chars <- strsplit(code, "", fixed = TRUE)[[1L]]
    n <- length(chars)
    starts <- c(1L, which(chars == "\n") + 1L)
    at <- if (line > length(starts)) n + 1L else starts[line] + max(column, 1L) - 1L
    # An error at a line break or the end (`unexpected end of input`) is
    # shown on the last character before it.
    if (at > n || chars[at] %in% c("\n", "\r")) {
      k <- min(at, n + 1L) - 1L
      while (k >= 1L && chars[k] %in% c("\n", "\r", " ", "\t")) k <- k - 1L
      if (k >= 1L) at <- k
    }
    width <- function(x) sum(nchar(x, type = "bytes"))
    start <- width(chars[seq_len(min(at, n + 1L) - 1L)])
    end <- if (at <= n) start + width(chars[at]) else start
    list(finding(start, end, enc2utf8(found[4L])))
  }

  finding <- function(start, end, message) {
    list(
      range = list(start = start, end = end),
      severity = "error",
      message = message,
      code = NULL
    )
  }

  # ---------------------------------------------------------------- frames

  # Writes data frame `value` to `path` as Arrow, or as CSV next to it
  # without the arrow package (the IDE opens both); returns the file
  # written and the frame's size.
  write_frame <- function(value, path) {
    # Row names that say something become a column, as the Python agent
    # does with an index.
    if (.row_names_info(value) > 0L) {
      value <- cbind(data.frame(row = rownames(value)), value)
    }
    dir.create(dirname(path), recursive = TRUE, showWarnings = FALSE)
    if (requireNamespace("arrow", quietly = TRUE)) {
      arrow::write_feather(value, path)
      written <- path
    } else {
      written <- sub("\\.arrow$", ".csv", path)
      if (identical(written, path)) written <- paste0(path, ".csv")
      utils::write.csv(value, written, row.names = FALSE, fileEncoding = "UTF-8")
    }
    list(path = written, rows = nrow(value), columns = ncol(value))
  }

  # The run in progress, which View() reports to.
  current <- new.env()
  view_dir <- tempfile("dataworks-view-")

  # R's View(), as the IDE does it: the frame opens as a table tab, titled
  # with the expression or the title given; the same title reuses its tab.
  view <- function(x, title) {
    if (missing(title)) {
      title <- paste(deparse(substitute(x), width.cutoff = 500L), collapse = " ")
    }
    title <- enc2utf8(as.character(title)[1L])
    value <- x
    if (!is.data.frame(value) && (is.matrix(value) || is.atomic(value) || is.list(value))) {
      value <- tryCatch(as.data.frame(value), error = function(e) NULL)
    }
    if (!is.data.frame(value)) {
      stop("View() shows data frames and what turns into one", call. = FALSE)
    }
    rid <- current$id
    if (is.null(rid)) return(invisible(x))
    capture_flush(rid)
    file <- substr(gsub("[^A-Za-z0-9_.-]+", "_", title), 1L, 60L)
    if (!nzchar(file)) file <- "view"
    written <- write_frame(value, file.path(view_dir, paste0(file, ".arrow")))
    send(list(
      type = "show_frame",
      id = rid,
      name = title,
      path = written$path,
      rows = written$rows,
      columns = written$columns
    ))
    invisible(x)
  }

  # ------------------------------------------------------------ documentation

  # The name around byte `cursor` of `code` (`x`, `pkg::f`, `df$col`) and
  # its byte range.
  name_at <- function(code, cursor) {
    bytes <- charToRaw(enc2utf8(code))
    cursor <- max(0, min(cursor, length(bytes)))
    left <- if (cursor > 0) rawToChar(bytes[seq_len(cursor)]) else ""
    right <- if (cursor < length(bytes)) rawToChar(bytes[(cursor + 1):length(bytes)]) else ""
    head <- regmatches(left, regexpr("[A-Za-z0-9._:$@]*$", left))
    head <- sub("^[:$@]+", "", head)
    tail <- regmatches(right, regexpr("^[A-Za-z0-9._]*", right))
    name <- sub("[:$@]+$", "", paste0(head, tail))
    if (!nzchar(name) || grepl("^[0-9_]", name)) return(NULL)
    start <- cursor - nchar(head, type = "bytes")
    list(name = name, start = start, end = start + nchar(name, type = "bytes"))
  }

  # `f(x, y = 1)`, as R's help shows calls.
  signature_of <- function(what, fn) {
    # Language constructs such as `if` have no argument list.
    a <- tryCatch(args(fn), error = function(e) NULL)
    if (is.null(a)) return(what)
    f <- formals(a)
    shown <- vapply(names(f), function(n) {
      default <- paste(deparse(f[[n]], width.cutoff = 500L), collapse = " ")
      if (nzchar(default)) paste(n, "=", default) else n
    }, "")
    paste0(what, "(", paste(shown, collapse = ", "), ")")
  }

  # Paragraphs of rendered help: wrapped lines joined, blank lines kept as
  # paragraph breaks.
  paragraphs <- function(lines) {
    text <- paste(trimws(lines), collapse = "\n")
    parts <- trimws(gsub("\n", " ", strsplit(text, "\n{2,}")[[1L]], fixed = TRUE))
    paste(parts[nzchar(parts)], collapse = "\n\n")
  }

  # The entries of an Arguments section: `name: text`, with names aligned
  # and more paragraphs indented below.
  entries <- function(lines) {
    items <- list()
    for (line in lines) {
      m <- regmatches(line, regexec("^ *([A-Za-z0-9._]+(, *[A-Za-z0-9._]+)*):( (.*))?$", line))[[1L]]
      if (length(m)) {
        items[[length(items) + 1L]] <- list(name = m[2L], text = trimws(m[5L]))
      } else if (length(items) && nzchar(trimws(line))) {
        last <- items[[length(items)]]
        sep <- if (nzchar(last$text)) "\n\n" else ""
        items[[length(items)]]$text <- paste0(last$text, sep, trimws(line))
      }
    }
    items
  }

  # Help sections shown, in order; the description has no heading.
  HELP_SECTIONS <- c(Description = "", Arguments = "Arguments", Details = "Details",
                     Value = "Value")

  # The help page of `topic` in `package` as a title and sections.
  help_page <- function(topic, package) {
    paths <- tryCatch(
      as.character(utils::help(topic, package = (package), help_type = "text")),
      error = function(e) character()
    )
    if (!length(paths)) return(NULL)
    rd <- utils:::.getHelpFile(paths[[1L]])
    lines <- utils::capture.output(tools::Rd2txt(
      rd, out = "", outputEncoding = "UTF-8",
      options = list(width = 10000L, underline_titles = FALSE)
    ))
    lines <- sub("\\s+$", "", lines)
    heads <- grep("^[A-Z][A-Za-z ]*:$", lines)
    top <- lines[seq_len(if (length(heads)) heads[1L] - 1L else length(lines))]
    # The header that R's help viewer shows above the title.
    top <- top[!grepl("R Documentation$", top)]
    sections <- list()
    for (k in seq_along(heads)) {
      title <- sub(":$", "", lines[heads[k]])
      if (!title %in% names(HELP_SECTIONS)) next
      from <- heads[k] + 1L
      to <- if (k < length(heads)) heads[k + 1L] - 1L else length(lines)
      body <- if (from <= to) lines[from:to] else character()
      shown <- HELP_SECTIONS[[title]]
      section <- if (identical(title, "Arguments")) {
        list(title = shown, text = "", items = entries(body))
      } else {
        list(title = shown, text = paragraphs(body), items = list())
      }
      if (nzchar(section$text) || length(section$items)) {
        sections[[length(sections) + 1L]] <- section
      }
    }
    list(title = paragraphs(top[nzchar(top)]), sections = sections)
  }

  # What a value is: its class and size, and a frame's columns.
  document_value <- function(name, value) {
    sections <- list()
    if (is.data.frame(value)) {
      items <- lapply(names(value), function(col) {
        list(name = col, text = class(value[[col]])[1L])
      })
      sections <- list(list(title = "Columns", text = "", items = items))
    }
    list(
      definition = paste0(name, ": ", class(value)[1L]),
      source = NULL,
      summary = enc2utf8(summary_of(value)),
      sections = sections
    )
  }

  # A function's signature and, for a package's, its help page.
  document_function <- function(what, fn) {
    home <- if (is.primitive(fn)) "base" else environmentName(environment(fn))
    source <- if (home %in% c("", "R_GlobalEnv")) NULL else home
    doc <- list(definition = signature_of(what, fn), source = source, summary = "",
                sections = list())
    page <- if (is.null(source)) NULL else help_page(what, source)
    if (!is.null(page)) {
      doc$summary <- page$title
      doc$sections <- page$sections
    }
    doc
  }

  # Quick Documentation for the name at `cursor`; nothing is evaluated but
  # lookups.
  document <- function(code, cursor) {
    found <- name_at(code, cursor)
    if (is.null(found)) return(NULL)
    name <- found$name
    doc <- NULL
    if (grepl("$", name, fixed = TRUE)) {
      parts <- strsplit(name, "$", fixed = TRUE)[[1L]]
      value <- get0(parts[1L], envir = globalenv())
      for (part in parts[-1L]) {
        value <- if (is.list(value)) value[[part]] else NULL
      }
      if (!is.null(value)) doc <- document_value(name, value)
    } else {
      bits <- strsplit(name, ":::?")[[1L]]
      what <- bits[length(bits)]
      value <- if (length(bits) == 2L) {
        tryCatch(get(what, envir = asNamespace(bits[1L])), error = function(e) NULL)
      } else {
        get0(name, envir = globalenv())
      }
      if (is.function(value)) {
        doc <- document_function(what, value)
      } else if (!is.null(value)) {
        doc <- document_value(name, value)
      }
    }
    if (is.null(doc)) return(NULL)
    c(list(name = name, range = list(start = found$start, end = found$end)), doc)
  }

  # --------------------------------------------------------------- requests

  handlers <- list(
    hello = function(m) {
      send(list(
        type = "welcome",
        protocol_version = PROTOCOL_VERSION,
        agent = list(
          language = "r",
          language_version = paste(R.version$major, R.version$minor, sep = "."),
          agent_version = AGENT_VERSION,
          pid = Sys.getpid()
        ),
        capabilities = list(
          "execute", "variables", "rich_display", "interrupt_signal", "complete",
          "diagnostics", "view_frames", "inspect"
        )
      ))
    },

    execute = function(m) {
      rid <- m$id
      current$id <- rid
      on.exit(current$id <- NULL)
      started <- proc.time()[["elapsed"]]
      line <- if (is.numeric(m$line)) m$line else 0
      status <- tryCatch(run(rid, m$code, m$file, line), interrupt = function(e) "interrupted")
      # The end of the run is sent whole: an interrupt arriving now waits.
      suspendInterrupts({
        send_plots(rid)
        send(list(
          type = "execute_done",
          id = rid,
          status = status,
          duration_us = round((proc.time()[["elapsed"]] - started) * 1e6)
        ))
      })
    },

    complete = function(m) {
      found <- tryCatch(
        complete(m$code, if (is.numeric(m$cursor)) m$cursor else 0),
        error = function(e) NULL
      )
      cursor <- if (is.numeric(m$cursor)) m$cursor else 0
      if (is.null(found)) found <- list(start = cursor, end = cursor, items = list())
      send(list(
        type = "completions",
        id = m$id,
        replace = list(start = found$start, end = found$end),
        items = found$items
      ))
    },

    # The console's width: R prints vectors and tables to fit it.
    set_width = function(m) {
      if (is.numeric(m$columns) && length(m$columns) == 1L) {
        options(width = max(10L, min(10000L, as.integer(m$columns))))
      }
    },

    inspect = function(m) {
      doc <- tryCatch(
        document(if (is.character(m$code)) m$code else "",
                 if (is.numeric(m$cursor)) m$cursor else 0),
        error = function(e) NULL
      )
      send(list(type = "inspection", id = m$id, doc = doc))
    },

    diagnose = function(m) {
      items <- tryCatch(
        diagnose(if (is.character(m$code)) m$code else ""),
        error = function(e) list()
      )
      send(list(type = "diagnostics", id = m$id, items = items))
    },

    list_variables = function(m) {
      env <- globalenv()
      items <- list()
      for (name in sort(ls(env), method = "radix")) {
        value <- tryCatch(get(name, envir = env), error = function(e) NULL)
        if (is.null(value) || is.function(value)) next
        items[[length(items) + 1L]] <- list(
          name = name,
          type_name = class(value)[1L],
          summary = enc2utf8(summary_of(value)),
          shape = as.list(shape_of(value)),
          is_frame = is_frame(value)
        )
      }
      send(list(type = "variables", id = m$id, items = items))
    },

    export_frame = function(m) {
      rid <- m$id
      tryCatch({
        name <- m$name
        path <- m$path
        env <- globalenv()
        if (!exists(name, envir = env, inherits = FALSE)) {
          stop(sprintf("object '%s' not found", name), call. = FALSE)
        }
        value <- get(name, envir = env)
        if (is.matrix(value)) value <- as.data.frame(value)
        if (!is.data.frame(value)) stop(sprintf("%s is not a data frame", name), call. = FALSE)
        written <- write_frame(value, path)
        send(list(
          type = "frame_exported",
          id = rid,
          path = written$path,
          rows = written$rows,
          columns = written$columns
        ))
      }, error = function(e) send_error(rid, e))
    }
  )

  serve <- function() {
    repeat {
      message <- NULL
      # An interrupt that comes late, once a run is over, is dropped; the
      # request read is kept.
      tryCatch(suspendInterrupts(message <- receive()), interrupt = function(e) NULL)
      if (is.null(message)) return(invisible())
      kind <- message$type
      if (!is.character(kind) || length(kind) != 1L) next
      if (identical(kind, "shutdown")) return(invisible())
      handler <- handlers[[kind]]
      if (!is.null(handler)) tryCatch(handler(message), interrupt = function(e) NULL)
    }
  }

  # Output written below R (by C code) goes to standard error, where the
  # IDE shows it; R's own printing is captured while code runs.
  if (!isTRUE(l10n_info()[["UTF-8"]])) {
    suppressWarnings(Sys.setlocale("LC_CTYPE", "C.UTF-8"))
  }
  options(device = open_device, keep.source = TRUE, warn = 0L)
  # View() is found before utils' own, which needs a window system.
  tools <- new.env()
  assign("View", view, envir = tools)
  attach(tools, name = "tools:dataworks", warn.conflicts = FALSE)
  for (name in c("cat", "writeLines", "print.default")) {
    suppressMessages(trace(name, exit = as.call(list(printed)), print = FALSE,
                           where = baseenv()))
  }
  serve()
  unlink(c(plot_dir, view_dir), recursive = TRUE)
})
