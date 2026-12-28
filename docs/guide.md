# Rebase Against the Machine

A native Python IDE for Linux and a [headless MCP merge server](#headless-merge-agent).
Both use the same Rust conflict resolver.

## Run

Use a current stable Rust toolchain, `pkg-config`, GTK 4.10+ and GtkSourceView
5.6+ development files, `glib-compile-resources`, a C compiler, CMake, zlib development files, SVG
support for GdkPixbuf, and `python3` on `PATH`.
From the repository root:

```sh
cargo run --locked
```

This opens [`examples/stargazer`](../examples/stargazer) with `main.py` selected.
Press **Shift+F10** to run it, or **Ctrl+Shift+F10** to run the two example
tests. The sample is a real project: saving changes edits the files in this
directory.

To open your own project or a single file:

```sh
cargo run --locked -- /path/to/project
cargo run --locked -- /path/to/project/script.py
```

For a standalone executable, run `cargo build --release --locked` and launch
`./target/release/rebase-against-the-machine /path/to/project`.
With no argument, the IDE opens
the current directory, except in this source directory where it opens Stargazer.
Passing `.` explicitly always opens the current directory.

### Optional GNOME launcher

Run the installer from the project folder to add the editor to your app
grid and dock. It builds the release and installs it under `~/.local/bin`.

```sh
./install.sh
```

## Appearance and layout

Press **Ctrl+,** or click the sliders icon near the bottom of the left toolbar.
Changes preview immediately across the project's open editors and merge panes.
Choose **Apply** to save, **Cancel** or **Escape** to undo the preview, or
**Reset defaults** followed by **Apply** to restore the initial settings.

- **Follow GNOME** (default) listens for desktop light/dark and accent changes.
  It recognizes Ubuntu's Yaru variants, including older color variants where
  GNOME has no separate accent setting. Without the GNOME settings schema it
  uses GTK's theme preference. The app only reads desktop settings.
- **Ubuntu Light**, **Ubuntu Dark**, **Midnight** (the original dark palette),
  **Nord** and **Paper** keep a fixed palette. Choose **Theme default** for
  the preset or desktop accent, or override it with one of nine colors.
- **Workspace** controls compact spacing, left/right sidebar position,
  file breadcrumbs and the status bar.
- **Icons → Avatar style** switches just your avatar between Classic and Pixel
  Art. Imported images and favorites keep their original artwork. Click the
  avatar in the title bar or empty editor to cycle through five reactions.
- **Icons → Event animations** adds a little green check or shaking red ×
  and a matching avatar reaction to runs, tests, debugging, package installs,
  Ruff, explicit saves, renames, history restores and Git changes. Animated
  stars, hearts, notes and other accents frame every avatar. Imported icons
  bob and tilt, and the sloths change expression. Twig swings from a branch.
  Stopping a run is silent.
  Disabling desktop animations also turns these effects off.
- **Choose your avatar** offers Sprout, Bloom, Snooze, Twig, Pikachu and Eevee offline for the
  title bar and empty editor. **Import icon…** accepts a local image (PNG,
  JPEG, SVG or another supported format, up to 8 MiB). **Apply** saves a
  128×128 copy. Choose **Remove custom** to discard it. The GNOME launcher
  uses Twig, the default avatar for new profiles.
- **Editor** has a live code preview, a searchable list of installed monospace
  fonts, text size from 10–32 px, line wrapping, line numbers, current-line
  highlighting and an 88-column guide. **System monospace** follows GNOME's
  monospace family. Zoom shortcuts save the text size immediately.
- **Editor → Keyboard & indentation** sets the tab width (1–16 columns) and
  whether Tab inserts spaces or a literal tab. The default is four spaces.
  Changing the setting doesn't rewrite existing indentation.
- **Vim bindings** enables GtkSourceView's Vim emulation in file editors,
  including split editors and the editable merge result. Press `i` to insert,
  `Esc` for Normal mode, `v` to select, and `/` to search. Each editor shows
  its mode and pending command. Use `:w` to save, `:wa` to save all, `:q` to
  close a tab, `:wq` to save and close, or `:e path` to open a project file.

Preferences are stored in `$XDG_CONFIG_HOME/rebase-against-the-machine/appearance.json`
(normally `~/.config/rebase-against-the-machine/appearance.json`). They apply to
all projects for this user. The headless MCP server does not load them.

### Use a favorite Pokémon

Open **Ctrl+, → Icons → Pokémon GO…**. Choose either:

1. **Browse Pokédex** downloads the [PoGoAPI species list](https://pogoapi.net/api/v1/released_pokemon.json).
   Search by name or number, optionally check **Shiny artwork**, and select
   a result. The search runs locally. Only the selected artwork is fetched
   from [PokéAPI's sprite repository](https://github.com/PokeAPI/sprites).
2. **Open GO Snapshot…** uses a photo from your phone. In Pokémon GO, open
   your Pokémon's details, tap the camera and take a [GO Snapshot](https://niantic.helpshift.com/hc/en/6-pokemon-go/faq/1105-taking-ar-photos-with-go-snapshot/).
   Transfer the JPEG or PNG (up to 32 MiB) to your computer. Position and
   zoom the square crop, then choose **Use as icon**. This works offline
   and keeps costumes and other details of your own Pokémon.

Choose **Apply** to keep the result offline. Your Pokémon and your custom
icon have separate slots. Reopen **Pokémon GO…** to replace or remove the
favorite. This is a local choice; it does not sign in or sync your in-game
favorites. Photos stay on your computer.

## Workflow

Use the menu at the top left or press **Shift twice** for Search Everywhere
(**Ctrl+Shift+P**). Type a partial file name, `main.py:20` for a line,
`@orbit` for Python classes and functions, or `>debug` for actions. Use the
arrow keys and Enter, or click a result. **F1** starts with actions only.

- **Open** a folder with **Ctrl+O** or the project button. It replaces the
  project in the same window. Save or discard unsaved edits, or cancel to
  stay put. Switching stops the old project's runs, debugger and terminal.
  Opening a file inside the current project adds a tab. Use the `+` button
  to create a file, including missing directories such as `src/app.py`.
- **Edit** in tabs with syntax highlighting, automatic indentation, snippets,
  and document-word completion. Click a syntax error below the editor to
  jump to its line. Checks use system `python3` in isolated mode to compile
  the buffer without executing it.
- **Save** replaces the file atomically, retaining its permission bits. If the
  on-disk contents have changed since opening, the IDE refuses the save. Copy
  your edits before closing and reopening the file.
- **Run** saves modified tabs and executes the current `.py` file with the
  project root as working directory. The IDE uses `.venv/bin/python` when
  present, otherwise `python3`. Standard output and errors appear together;
  enter input in the box below the console.
- **Test** runs `python -m unittest discover -v -s tests`, using `.` when
  there is no `tests/` directory.
- **Split** (button at the right of the tabs) pins the current file on the
  right. Open another file on the left. Click either editor to direct commands
  to it. Drag the divider to resize or click Split again to rejoin.
- **File → Local History** previews prior saved versions. Restore puts a copy
  in the editor for review; undo it or save normally. The IDE stores up to
  20 earlier versions or 16 MiB per file under `history/` beside `appearance.json`.
  This includes the previous contents of files saved by Run or Save & stage.

### Python tools

1. Click the interpreter in the status bar or choose **Run → Python Environment**.
   The IDE remembers your **Environment manager** choice across projects:
   **pip** (default) uses Python's `venv` and `ensurepip`; **uv** uses
   `uv venv` and `uv pip` and requires `uv` on PATH.
2. Choose **Create .venv** if needed, then reopen the dialog. Use **Install Jedi
   Language Server, Ruff and pytest** for the optional tools. You can also list
   packages or install individual packages by name. Both managers target the
   same project `.venv`. Switching managers reuses it. To use pip in a uv
   environment without pip, the IDE uses the host pip's `--python` option.
3. Use **Code** or right-click the editor. Ctrl+click a project symbol to
   navigate to its definition. **Find Usages** shows project locations.
   **Complete Code** requests suggestions from `jedi-language-server` on PATH
   or in `.venv/bin`, falling back to words in the current document.
4. For **Rename Symbol**, save Python files first. Review the proposed
   reference changes, then apply. The changes open as unsaved edits; undo
   separately per file or press **Ctrl+Shift+S** to save all. Rename rejects
   stale or inconsistent edits.

Ruff checks and formats the current buffer, including unsaved edits. Formatting
is one undoable change. Run **pytest** for the whole project or **Run pytest
Here** to select a test by the cursor, falling back to the current file.
Click a reported source location in Ruff or pytest output to open it.

### Debugging and terminals

- Click the gutter of a Python file to toggle a breakpoint. Start **Debug File**
  to pause at the first executable line. Continue to a breakpoint, step into,
  over or out of a function, and inspect local variables and output. **Show
  line** returns to the paused location. Use normal Run for interactive stdin.
- **Tools → Terminal** opens the local shell in the project directory.
  Hide and reopen it without losing the session. Use Ctrl+Shift+C/V to
  copy/paste, and the mouse wheel or Shift+Page Up/Down for scrollback.
- **Run → Run or Debug in Docker** takes a local image containing `python3`.
  The Docker CLI uses a local Unix socket, an existing image, the current
  user's UID and GID, a read-only project mount and no container networking.
  Install dependencies in the image. The IDE does not pull missing images.
- **Tools → SSH Terminal & Remote Run** uses your OpenSSH config. Enter a
  host alias or `user@host` and an absolute project path. Open a shell or
  run the corresponding Python file there. Open an existing SSHFS mount
  as the project for direct edits; otherwise the remote copy must already
  be synchronized. Remote execution uses `.venv/bin/python` if executable,
  otherwise `python3`. Standard Run still uses the local machine.

### Browse SQLite

Choose **Tools → SQLite Explorer**, open a local database, then select a
table or view. Edit the SQL and press **Ctrl+Enter** to run a read-only query.
The explorer uses Python's SQLite module, with a five-second limit and a
preview of at most 200 rows, 48 columns and 2,000 cells.

### Git changes and history

Open the repository root and press **Ctrl+K**. Click a file to compare the
working tree or staged changes, then **Stage** or **Unstage**. Enter a
message and choose **Commit staged**. Click a recent commit for its patch.
Save unsaved tabs before making Git changes. Creating and switching branches
or pulling requires a clean working tree. Pull is fast-forward only. Push
and pull use the configured upstream and require Git CLI authentication
that works without a terminal prompt.

## Resolve Git conflicts

Open the root of a Git working tree that already has conflicts. Opening a
file with Git conflict markers brings up the resolver automatically. Press
**Alt+9** to see all unmerged files. The resolver shows three panes:
**Current** on the left, **Result** in the center and **Incoming** on the
right. The sides are read-only. Edit **Result** to prepare the file you
want to stage. Drag either vertical divider to adjust the widths.

Scroll **Result** vertically to move both sides with it. Matching lines
stay aligned as you edit, accept changes or undo. Extra space between lines
is for display only. Long lines scroll horizontally in each pane; your
usual wrapping preference resumes when you leave the resolver.

Click **Both** in the center pane’s margin or the toolbar to combine
independent edits in one block. The resolver compares each side with
Git’s common ancestor, keeps shared lines once and leaves incompatible
edits marked for review. If the ancestor cannot be matched reliably,
differing versions stay marked. **Merge non-conflicting** does this for
the whole file in one undoable edit.

For example, if both branches add a different setting under `slurm_user`
at the same location, **Both** keeps both settings under one `slurm_user`
heading. If they also disagree about `uid`, that value stays marked.

The editor and MCP use local Tree-sitter parsers to match complete entries:

- **YAML** (`.yml`, `.yaml`): simple keys in block mappings, including
  nested Ansible variables. A one-sided reorder can be kept alongside value
  changes. Task lists and handlers are never reordered by task name.
- **Python** (`.py`, `.pyi`): functions, classes, methods, simple literal
  assignments and comma-terminated dictionary entries with string keys and
  literal values.
- **Bash** (`.sh`, `.bash`, `.bashrc`, `.bash_profile`): functions and simple
  literal assignments, including `export`. Commands stay in line-based merging.

Python and Bash interpreter lines (`#!`) also work for extensionless scripts.
The parsers read the surrounding file without running it. Merging copies
the original text, including comments and quoting. Independent additions at
the same position go Current first, then Incoming. Partial declarations and
unsupported syntax use the three-way line merge. Review the result before
staging, especially when execution order matters.

Use **Current** or **Incoming** to take one side, or **Append both** to
insert Current followed by Incoming, including duplicates. The editor
jumps to the next unresolved block. Use **Prev** and **Next** to review
blocks. With event animations enabled, the green
check cycles from the click point to six pixels left, then six pixels right,
starting fresh in each resolver. Click **Undo** or press **Ctrl+Z** to
reverse a choice, or edit the result directly. Once the markers are gone,
**Save & stage** checks for remaining markers, duplicate simple YAML keys
within a mapping and Python syntax errors before staging that file.

For an ordinary merge, after all files are resolved and staged, open
**Ctrl+K**, review the changes, enter a message and choose **Commit merge**.
Use Git in the terminal to continue a rebase.

During a rebase, **current** is the tree rebased so far and **incoming** is
the commit being replayed.
After an external change, refresh the Conflicts list and reopen affected tabs.

## Headless merge agent

`ratm-mcp` is a local MCP server over standard input/output. An MCP client
starts it for one Git working tree. It needs no display, GTK, model credentials
or network service. To build just the server:

```sh
cargo build --locked --release --no-default-features --features mcp --bin ratm-mcp
```

### OpenCode V2

From the **target Git repository root**, register the executable with its
absolute path. This adds a project-local MCP server:

```sh
opencode mcp add ratm -- /absolute/path/to/target/release/ratm-mcp --repo .
opencode mcp list
opencode run "Use only the ratm tools to inspect Git conflicts and preview fixes. Explain the choices and flag ambiguous changes. Do not write files."
```

The server is read-only by default. To allow saving and staging, add
`"--write"` to the end of the command array in the target project's
`opencode.jsonc`. Here is a complete example for write mode:

```json
{
  "$schema": "https://opencode.ai/config.json",
  "mcp": {
    "servers": {
      "ratm": {
        "type": "local",
        "command": ["/absolute/path/to/target/release/ratm-mcp", "--repo", ".", "--write"]
      }
    }
  }
}
```

For another MCP client, use the same executable and arguments with an
absolute repository path instead of `.` if its working directory differs.
The server's read-only setting applies to its tools, not to the agent's
other editing or shell tools.

```sh
opencode run "Use only ratm to review the current conflicts. Preview, apply and stage unambiguous fixes one file at a time. Leave ambiguous cases alone. Report the remaining conflicts."
```

### Tool sequence

| Tool | Example arguments | Result |
| --- | --- | --- |
| `merge_status` | `{}` | Git operation, side labels, unmerged paths and write mode |
| `inspect_conflict` | `{"path":"app.py"}` | Base, both sides, working text, ordered blocks and a `version` |
| `preview_resolution` | `{"path":"app.py","version":"…","choices":["current","incoming"]}` | Checked result and `preview_id`; no disk changes |
| `apply_resolution` | `{"preview_id":"…","stage":true}` | Saves the exact preview and optionally stages it; only available with `--write` |

Supply one choice per block (`current`, `incoming`, `both`, `append_both`),
or replace `choices` with `content` containing the complete desired file.
`both` merges independent edits; a preview with unresolved markers is
rejected. `append_both` concatenates the two sides. The latest
successful preview replaces the previous one in that session. If the file
or conflict stages change, inspect and preview again. With `stage: false`
the working file is saved but Git still lists it as unmerged. To stage it
later, inspect again and preview the saved text as `content`.

The resolver handles existing regular UTF-8 files up to 512 KiB per version.
It supports standard and diff3 markers, and uses isolated system `python3`
to check `.py` and `.pyi` syntax without running the project. Binary files,
symlinks, submodules and resolutions requiring file deletion need separate
handling. The tools work on an existing merge or rebase; running project
tests, committing, continuing a rebase and pushing are separate steps.

## Shortcuts

| Action | Keys |
| --- | --- |
| Open project / new file | Ctrl+O / Ctrl+N |
| Appearance and layout | Ctrl+, |
| Zoom in / out / reset | Ctrl++ / Ctrl+- / Ctrl+0 |
| Save / close file / close window | Ctrl+S / Ctrl+W / Ctrl+Q |
| Save all modified files | Ctrl+Shift+S |
| Undo / redo | Ctrl+Z / Ctrl+Shift+Z |
| Search Everywhere | Double Shift or Ctrl+Shift+P |
| Complete code | Ctrl+Space |
| Go to Definition / Find Usages | Ctrl+B or F12 / Alt+F7 |
| Rename Symbol | Shift+F6 |
| Ruff format / check | Ctrl+Alt+L / Ctrl+Alt+I |
| Split or join editors / Local History | Ctrl+Alt+S / Ctrl+Alt+H |
| Find in file / next match / dismiss | Ctrl+F / Enter / Escape |
| Search project | Ctrl+Shift+F |
| Project / console / file structure | Alt+1 / Alt+4 / Alt+7 |
| Git changes / conflicts | Ctrl+K / Alt+9 |
| Terminal | Alt+F12 |
| Run file | Shift+F10 or F5 |
| Debug file / toggle breakpoint | Shift+F9 / Ctrl+F8 |
| Run unittest / pytest here | Ctrl+Shift+F10 / Alt+Shift+F10 |
| Stop Python | Ctrl+F2 |
| Keyboard help | F1 |

## Current limits

The editor opens UTF-8 text files up to 4 MiB. Project search reads saved
files and returns up to 100 matches. The tree and search skip symlinks,
virtual environments named `.venv`, and common build and cache directories.
The structure panel lists Python class and function declarations by line.
Search Everywhere indexes up to 30,000 file and symbol entries and reads up
to 32 MiB of Python source for declarations. Semantic results depend on Jedi's
static analysis; dynamic references may require manual edits.

## Verification

To test the resolver and MCP tools against disposable Git conflicts:

```sh
cargo test --locked --test merge --test mcp
```

For the full suite and lint checks:

```sh
cargo test
cargo test --no-default-features --features mcp --test mcp
cargo clippy --all-targets -- -D warnings
```

With a graphical session and Python 3.9+:

```sh
cargo test --locked --bin rebase-against-the-machine gui_test::edit_save_and_run -- --ignored --nocapture
```

To also exercise the live catalog search and shiny artwork download, prefix
that command with `RATM_LIVE_POKEDEX=1`. For the complete desktop tests with
`jedi-language-server`, `ruff` and `pytest` on PATH:

```sh
RATM_TEST_JEDI=1 cargo test --locked
RATM_TEST_JEDI=1 cargo test --locked --bin rebase-against-the-machine -- --ignored --test-threads=1
python3 -B -m unittest discover -s src/debugger -p 'test_*.py'
```

The GUI test uses a temporary copy of Stargazer, temporary preferences and
an in-memory GNOME settings backend. It drives the appearance controls,
editor, runner and resolver, and writes snapshots under `target/`.
The MCP tests launch the server with no display
and create disposable Git merge and rebase conflicts.
