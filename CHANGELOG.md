# Changelog

All notable changes to DataWorks are documented here.

## 0.1.0-alpha.3 - 2026-12-07

### Features

- **r:** Stream output while a statement runs
- Quick Documentation from the console over DWP inspect
- Tell agents the console's width over DWP set_width
- DWP over a local TCP connection for R
- R Console on Windows
- Hide, freeze and reorder grid columns

### Bug fixes

- Interrupt R on Windows with Ctrl+Break to its process group
- Start Rterm itself for the R agent on Windows
- **deps:** Update serde_json to 1.0.157 for RUSTSEC-2026-0649 and RUSTSEC-2026-0650

## 0.1.0-alpha.2 - 2026-12-07

### Features

- DataWorks foundation (milestone 1)
- **ui:** JetBrains Islands-inspired layout; kill surviving mutants
- **ui:** JetBrains New UI experience: tool windows, Search Everywhere, JB keymap
- **ui:** Subtle motion for popups, wheel scrolling and profile charts
- **sql:** DuckDB consoles with auto views, results and completion
- **ui:** Drag the gaps between islands to resize them
- **grid:** DataGrip-style WHERE / ORDER BY bar and header sorting
- **settings:** Settings dialog, themes and reduced motion
- **welcome:** Welcome screen with recent projects, Open and New Project
- **project:** Save consoles in .dataworks/ and restore open tabs
- **project:** Refresh tree, tabs and SQL views when files change on disk
- **sql:** Attach DuckDB database files in the project
- **welcome:** Native folder picker for Open and New Project
- **env:** Read pixi.lock and install environments with rattler
- **env:** Solve pixi.toml into pixi.lock in-process
- **editor:** Edit text files in tabs, saved JetBrains-style
- **run:** Run Python files with the project's pixi environment
- **sql:** Run SQL files like consoles, and wait for DuckDB
- **run:** Run pixi tasks from the Packages tool window
- **run:** Link traceback lines to the source, and cover new views
- **run:** Show the command line above a run's output
- **editor:** Go to line and column with Ctrl+G (⌘L on macOS)
- **editor:** Find in the open file
- **editor:** Show the cursor position in the status bar
- **results:** Show small grouped results as a bar chart
- **editor:** Replace in the active file
- **editor:** Comment and duplicate lines
- **editor:** Move lines up and down
- **results:** Export results to CSV or Parquet
- **editor:** Undo and redo
- **results:** Copy a result as tab-separated text
- **welcome:** Clone a Git repository
- **editor:** Show the selection's size in the status bar
- **sql:** Ctrl+Enter runs the statement under the cursor
- **editor:** Match Case in Find and Replace
- **editor:** A run of deletes is one undo step
- **editor:** Custom code editor for files and SQL consoles
- Logo, Help window and crash reports
- **clean:** Point-and-click cleaning that writes SQL
- **editor:** Highlight with our own line lexers, drop tree-sitter
- **sql:** Reformat Code and SQL checks in Problems
- **ui:** Hover previews for data files and tabs
- **grid:** Hover cards for column headers and cut-off cells
- **sql:** Hover cards for tables and columns in SQL editors
- **ui:** Project root row and status bar in JetBrains order
- **editor:** Indent guides, problem underlines and the inspection widget
- **python:** Run # %% cells in a Python Console that keeps its variables
- **ui:** Right-click menus on the tree, tabs, editor and grid
- **ui:** Overlays settle in, tool windows slide open, the caret fades
- **ui:** Hover highlights fade in and out
- **editor:** Wheel scrolls glide into place
- **ui:** Notification balloons slide in and out
- **navigation:** Recent Files, File Structure, Find in Files, Back and Forward
- **ui:** Editor zoom and tooltips on every toolbar button
- **tabs:** Drag to reorder, pinned and preview tabs, double-click to maximize
- **editor:** Split the editor right or down
- **python:** Inline plots in the Python Console
- **editor:** Pair brackets and quotes, extend selection, match brackets
- **app:** Keyboard focus in tool windows, tree keys and the Switcher
- **ui:** Desktop cursors; folders select on a click
- **ui:** Wheel notches glide in lists
- **app:** Background work in the status bar; Rerun and Stop
- **grid:** Show how long the rows took to get
- **tree:** Drag files and folders onto a folder to move them
- **editor:** Wait 300 ms before saying a tab is loading
- **tree:** Delete, Shift+F6 and Copy Path keys, shown in the menu
- **grid:** A current cell that the keyboard moves and Ctrl+C copies
- **search:** Mark the letters each Search Everywhere result matched
- **problems:** Group findings under their file, as in JetBrains IDEs
- **sql:** An Execute bar over SQL files, as over consoles
- **problems:** A click on a file folds its findings
- **tools:** The ⋮ Options button opens a menu under it
- **toolbar:** More Actions opens the run widget menu
- **status:** A click on the status bar error shows it in the Console
- **tabs:** Show Hidden Tabs, and menus close on any choice
- **database:** List attached DuckDB databases with their tables
- **database:** A right-click menu on tables
- **toolbar:** The project widget opens a menu of recent projects
- **toolbar:** The interpreter widget opens a menu
- **status:** The interpreter in the status bar opens its menu
- **actions:** Update Lock File and Install Environment are actions
- **database:** A double click opens a table
- **database:** A table's hover card, as in the Project tree
- **protocol:** R agent and a conformance suite for every agent
- **lang:** R highlighting; fix a stray newline from the R agent
- **app:** R Console on the session the Python Console uses
- Completion in Python and R files from the running console
- Syntax errors in Python and R files from the console's parser
- View() in the R Console opens the data frame as a table

### Bug fixes

- **ui:** Pixel-precise alignment across islands, stripes and popup
- **ui:** Center tree-row labels inside their highlight
- **ci:** Render with the bundled fonts on every machine
- **results:** Group thousands in chart values, as the grid does
- **editor:** Bound undo history by bytes as well as steps
- **results:** Write exports on the blocking pool
- **results:** Read the rows to copy off the UI thread
- **ui:** Tidy layout details and plain wording across the app
- **ui:** Center About details and align notification icons
- **ui:** Show a column's type next to its name in search results
- **ui:** Fit islands into small windows
- **ui:** Give Settings the same header as Help
- **data:** One histogram bar per value for evenly spaced values
- **ui:** Center the window title on macOS and Linux
- **ui:** Say "1 row", not "1 rows"
- **ui:** Clearer wording for failed links and filters
- **clean:** Line up the Convert form with the action names
- **ui:** Make buttons and choices look pressable
- **sql:** Keep `:` and `::` apart when formatting
- **editor:** Clip code text to the editor with the software renderer
- **app:** Switch on a quick Ctrl+Tab
- **ui:** Dialogs no longer darken in the software renderer
- **run:** Time runs from the clock; Run window buttons match the toolbar
- **ui:** Order dialog buttons as each platform does
- **copy:** Say why a file cannot be read, in words
- **grid:** Show a value whole in the column sized for it
- **welcome:** List each project once, remove button on hover
- **copy:** Say why a text file did not open, in words
- **find:** List each line once in Find in Files
- **find:** Light every match and keep focus in the find field
- **menu:** A button's menu lines up under it, without its tooltip
- **inspector:** Profile a table with saved steps once, after they apply
- **project:** Keep the project folder and files as absolute paths
- **database:** Sort the workspace's tables by name
- **results:** The copy button uses the copy icon
- **database:** Clicking the workspace source folds it
- **toolbar:** No chevron on the branch widget
- **copy:** The Packages lock buttons say what the menus say
- **icons:** No sparkles icon
- **copy:** Every Run menu item quotes the file
- **notifications:** The stripe dot marks unread notifications
- **app:** Background jobs name the R session too
- Text a child process prints no longer breaks the R session

### Performance

- **data:** Profile numeric columns in linear time
- **data:** Count distinct text values from the value counts

### Documentation

- **roadmap:** Note the editor actions available today
- Screenshots of the chart, Find and Replace, Run and Packages
- Retake screenshots for the new editor, Welcome and Help
- Correct what the README claims, and say the terminal is not built
- Retake the Results chart screenshot with the current editor
- Retake the Welcome screenshot with the centered title
- **roadmap:** Plan M3: cleaning, own lexers, hover previews and more
- **roadmap:** Plan the features chosen in the latest round
- **roadmap:** Close the motion items
- **roadmap:** Toolbar menus and the Database tool window

### Tests

- **ui:** Pin the Search Everywhere popup with a full-window golden
- **view:** Render the inspector's most frequent values
- Fix the editor key test on macOS and split the slow render test
- Accept Windows paths in the crash report test
- **app:** Ctrl going up reaches the Switcher
- Cover popups, menus, the Python Console and subscriptions
- **grid:** Press the platform's own modifier for the last row

### Maintenance

- Run only criterion bench targets in the bench smoke step
- Enforce performance budgets on the data paths
- Build release binaries nightly instead of on every push
- Installers for every OS, nightly and tagged releases
- Check packaging whenever it changes
- Ignore Python bytecode caches
