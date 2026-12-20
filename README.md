<div align="center">
  <img src="assets/icon/256.png" width="112" alt="CmdNemo icon">
  <h1>CmdNemo</h1>
  <p><strong>The terminal that remembers your commands for you.</strong></p>
  <p>English · <a href="README.tr.md">Türkçe</a></p>
</div>

![CmdNemo: sessions on the left, tiled terminals in the middle, commands on the right](docs/screenshots/main-en.png)

You looked up that `docker` command last month, and now you are looking it up again.
CmdNemo is a Linux desktop terminal that keeps it next to your console: described, tagged,
searchable, one click away from running.

## What it does

- **Remembers commands.** Save a command with a title, description and tags, then find it
  with fuzzy search. The ones you use most rise to the top.
- **Fills in the blanks.** Write the changing parts as `{{name}}`, for example
  `scp {{source}} {{target}}`. CmdNemo pastes the command without running it and jumps
  between the fields.
- **Collects history.** Commands from every zsh and bash terminal land in one searchable
  list, for all sessions or just the current one. Your shell config files are not touched.
- **Keeps sessions.** One per project, with a name you choose. Tabs, layout, folders and history are still there after you close a
  session or the app. Running programs are not kept.
- **Tiles terminals.** Pick rows × columns with the mouse, from 1×1 to 3×3, and drag tabs
  between tiles.
- **Changes folders with the mouse.** Choose a folder in your desktop's own dialog and the
  terminal goes there; no long `cd` paths to type.
- **Names things.** Double-click a session or terminal to rename it.
- **Speaks your language.** English and Turkish, switchable in Settings without a restart.
- **Stays local.** Everything is in one database file on your computer.

## A closer look

### Sessions: one for each project

![Session list with the right-click menu](docs/screenshots/sessions-en.png)

- A session groups the terminals of one job. Create as many as you need with **+**.
- *Close session* ends its terminals but keeps the session in the list. Open it again and
  its tabs, layout and folders are back, with fresh shells.
- Sessions with a running command turn green, so you can see where work is going on.
- Each session also has its own command history, next to the shared one.

### Layout: rows × columns

![Choosing the terminal layout by moving over a grid](docs/screenshots/layout-en.png)

- Click the grid button at the top right of the terminals and move over the squares:
  1×3 side by side, 2×2, up to 3×3.
- Drag a tab or a tile header to another tile to move it.
- Split terminals share one tab with a split icon. Another tab shows its terminal on its
  own; go back to the split tab and the layout is as you left it.
- The detach icon on a tile header returns that terminal to the tabs; the icon on the split
  tab returns all of them.
- Drag a tab or a tile header onto a session on the left to move the terminal there, with
  whatever is running in it.
- Terminals that don't fit keep running in their tabs. An empty tile offers to open a new
  terminal or take one of those.

### Folders: pick with the mouse

- Click the folder icon on a tab, choose a folder in the dialog, and the terminal changes
  to it. Names with spaces or quotes are handled for you.
- It won't interrupt you: while a command is running, the folder is not changed.
- A new terminal opens in the folder of the active one, and every terminal's folder is
  remembered for next time.

### Names: know which terminal is which

- Double-click a session or a tab, or choose *Rename…* from the right-click menu.
- A terminal you haven't named is labelled for you: with the running program or command,
  otherwise with its folder. Clear the name to go back to that.

## More screenshots

| Adding a command with fields | Settings |
| --- | --- |
| ![New command form](docs/screenshots/form-en.png) | ![Settings](docs/screenshots/settings-en.png) |

## Install

CmdNemo runs on **Linux** (Wayland and X11) and needs a working Vulkan driver.

### Ready-made package

Download `CmdNemo-…-linux-x86_64.tar.gz` from [Releases](https://github.com/drnocam/CmdNemo/releases), then:

```sh
tar -xzf CmdNemo-*-linux-x86_64.tar.gz
cd CmdNemo-*-linux-x86_64
./install.sh
```

This installs to `~/.local/bin` and adds CmdNemo to your application menu. No root needed.

### Updating

When a new version is out, an **Update** button appears in the title bar. *Download and
install* fetches the package from GitHub, verifies its SHA-256 checksum and replaces the
program; your terminals keep running until you choose to restart.

The check runs shortly after startup, at most once a day, and sends GitHub nothing but the
app version. Turn it off in Settings, or check by hand any time from the About window.
Version 0.1.0 does not have this feature, so install the one after it by hand once.

### From source

Requires Rust 1.100 or newer and the development files for `libxcb`, `libxkbcommon` and
`libxkbcommon-x11`.

```sh
git clone https://github.com/drnocam/CmdNemo.git
cd CmdNemo
./install.sh          # build, install and add to the menu
cargo run --release   # or just try it
```

## Using it

**Commands.** Hover over a command to see its card; click to pin the card. The paste icon
writes the command into the active terminal, the play icon also runs it. In history, the
bookmark icon saves a command to your library. Commands that start with a space are not
recorded.

The starter commands that come with the app are currently in Turkish only. Changing the
language never modifies your saved commands.

### Shortcuts

| Shortcut | Action |
| --- | --- |
| Ctrl+Shift+F | Search commands |
| ↑ ↓, Enter, Ctrl+Enter, Esc | In search: move, paste, run, back to the console |
| Ctrl+Shift+N | New command |
| Ctrl+Shift+Space | Next field to fill in |
| Ctrl+Shift+O | New session |
| Ctrl+Shift+PageUp / PageDown | Switch between open sessions |
| Ctrl+Shift+T / W | Open / close terminal |
| Ctrl+Tab, Ctrl+Shift+Tab, Alt+1…9 | Switch terminal |
| Ctrl+Shift+B / E | Toggle left / right panel |
| Ctrl+Shift+C / V | Copy / paste |
| Ctrl+click | Open link |
| Ctrl+, | Settings |
| Ctrl + / − / 0 | Font size |

In programs that use the mouse, such as vim, open the context menu with Shift+right click.

## Your data

Everything is stored in `~/.local/share/CmdNemo/commands.db`. Set `CMDNEMO_DB` to use
another file. History can contain sensitive text, so the folder is readable only by you.

## Development

```sh
cargo test
CMDNEMO_DB=/tmp/cmdnemo.db cargo run   # try changes without touching your own data
```

**Adding a language:** copy `locales/en.yml` to `locales/<code>.yml`, translate it and add
the language to `LANGUAGES` in `src/i18n.rs`. `cargo test` reports missing texts.

**Making a release:** raise the version in `Cargo.toml` (and `Cargo.lock`) and push to
`main`. GitHub Actions tests, builds, tags and publishes the package.

## License

CmdNemo is released under the [MIT License](LICENSE).

## Credits

Built with Rust, [GPUI Kit](https://gpui-kit.com),
[alacritty_terminal](https://github.com/alacritty/alacritty) and
[Turso](https://github.com/tursodatabase/turso). The themes in `themes/` come from the GPUI
Kit repository ([Apache-2.0](themes/LICENSE-APACHE)).
