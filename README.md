<div align="center">
  <img src="assets/icon/256.png" width="112" alt="CmdNemo icon">
  <h1>CmdNemo</h1>
  <p><strong>The terminal that remembers where you left off: commands, sessions, folders and notes.</strong></p>
  <p>English · <a href="README.tr.md">Türkçe</a></p>
</div>

![CmdNemo: sessions on the left, tiled terminals in the middle, commands, notes and AI on the right](docs/screenshots/main-en.png)

You looked up that `docker` command last month, and now you are looking it up again.
CmdNemo is a Linux desktop terminal that keeps it next to your console: described, tagged,
searchable, one click away from running. It also keeps the place you were working in: the
session, its terminals, their folders and what you last ran there.

**Working with several AI agents?** Run Claude Code, Codex or any other terminal agent side by
side. Each project gets its own session, up to nine terminals are in view at once, and you are
told when an agent is waiting for you. [More below.](#agents-run-them-side-by-side)

![47-second demo: running a saved command, building one, splitting the window, reopening a session, ticking an overdue to-do and editing a note](docs/demo.gif)

[Watch it as a sharper video (MP4, 47 seconds)](docs/demo.mp4)

## What it remembers

| | |
| --- | --- |
| **Commands** | Saved with a title, description and tags; each card keeps the last 10 commands you ran or copied from it. |
| **Sessions** | One per project: its name, tabs and terminal layout. |
| **Folders and last commands** | The folder each terminal was in and the last command used there. Hover over a tab to see both. The command is only shown, never run again by itself. |
| **History** | Every command from your zsh and bash terminals here, for all sessions or just the current one. |
| **Notes** | Text notes and to-do lists with due dates, for every session or tied to one. |

All of it is still there after you close a session or the app.

## What it does

- **Remembers commands.** Save a command with a title, description and tags, then find it
  with fuzzy search. The ones you use most rise to the top.
- **Builds the command for you.** Tick options in the command builder and watch the command
  take shape; no flags to memorise. [More below.](#command-builder-no-flags-to-memorise)
- **Reads man pages.** Turns a command's man page or `--help` output into a builder with its
  options ready to pick.
- **Comes with commands.** 235 described commands on 76 cards for `git`, `docker`,
  `journalctl`, `rsync`, `pacman` and more, in English and Turkish.
- **Fills in the blanks.** Write the changing parts as `{{name}}`, for example
  `scp {{source}} {{target}}`. CmdNemo pastes the command without running it and jumps
  between the fields.
- **Collects history.** Commands from every zsh and bash terminal land in one searchable
  list, for all sessions or just the current one. Sort it by most used or recently used; your
  choice is remembered. Your shell config files are not touched.
- **Keeps sessions.** One per project, with a name you choose. Tabs, layout, folders and history are still there after you close a
  session or the app. Running programs are not kept.
- **Takes notes.** Text and to-do lists next to your commands; overdue items are highlighted
  and counted on the bell in the title bar. Put notes in your own order, archive the finished ones. [More below.](#notes-text-and-to-do-lists)
- **Tiles terminals.** Pick rows × columns with the mouse, from 1×1 to 3×3, and drag tabs
  between tiles.
- **Searches the output.** The magnifier above the terminals finds text in the current one,
  including what has scrolled away. The one in the title bar searches every terminal in the
  open sessions; pick a line to go to it.
- **Opens files from the output.** Ctrl+click a file path and choose from the menu to open the
  file or its folder. Images open inside the application.
- **Tells you when it's done.** A dot marks the tab and session where a command finished while
  you were elsewhere. If the command took over 10 seconds, you also get a notification: at the
  bottom right when the window is in front, on the desktop when it is in the background. Click it
  to go to that terminal.
  The notification and its sound can be turned off in Settings.
- **Shows which agent is waiting.** When an agent rings the bell in a terminal you are not looking at,
  a yellow dot marks its tab and session and you get a notification. [More below.](#agents-run-them-side-by-side)
- **Keeps missed messages.** The inbox icon in the title bar lists the last 100 notifications with
  their time and session, until you close the app.
- **Changes folders with the mouse.** Choose a folder in your desktop's own dialog and the
  terminal goes there; no long `cd` paths to type.
- **Names things.** Double-click a session or terminal to rename it.
- **Wears your theme.** Light and dark themes from the Tokyo Night, Catppuccin, Gruvbox and
  Ayu families; the terminal can have a different theme from the interface.
- **Speaks your language.** English and Turkish, switchable in Settings without a restart.
- **Backs up and restores.** Save everything, or only the commands to share, to one file and
  load it on any computer.
- **Keeps your passwords.** Paste a password into the terminal with one click, from an encrypted
  vault that opens with your own password. [More below.](#passwords-a-locked-vault)
- **Asks an AI.** Write what you want to do and get commands as cards. Works with Claude, OpenAI,
  Ollama, OpenRouter or any compatible service. [More below.](#ai-describe-the-command)
- **Stays local.** Everything is in one database file on your computer. Only the questions you ask
  the AI go to the service you choose; if you choose none, nothing is sent.

## A closer look

### Command builder: no flags to memorise

Click a command card in the list and three tabs open:

- **Templates:** the card's ready-made commands and the ones you saved, with descriptions.
- **Builder:** put the command together by clicking options. Each one says what it does,
  options that don't go together are turned off with the reason, and risky choices show a
  warning. Run the result, copy it to the terminal or save it as a new template.
- **Recent:** the last 10 commands you ran or copied from that card.

There is more:

- **Chains:** connect commands node by node with `|`, `&&`, `||` and `;`. Read input from a
  file; write, append or discard output and errors. `sudo tee` is suggested when needed.
- **Add from man page:** type a command name and take the options you want. No man page?
  Paste the `--help` output. Existing definitions can be updated the same way, and what you
  edited by hand stays.
- **Your own definitions:** change options, groups, rules, warnings and templates in a visual
  editor or as JSON. A built-in definition goes back to its original with one click.

### Sessions: one for each project

![Session list with the right-click menu](docs/screenshots/sessions-en.png)

- A session groups the terminals of one job. Create as many as you need with **+**.
- Sessions whose command has been running for over 10 seconds come first, then the other open ones,
  then the closed ones. Within each group, drag them into your own order.
- The filter icon above the list narrows it by session name, terminal name or folder; *Open* leaves
  only the open sessions. Enter opens the first match, Esc closes the filter.
- *Close session* (the power icon on the card) ends its terminals but keeps the session in the list. Open it again and
  its tabs, layout and folders are back, with fresh shells.
- Sessions with a running command turn green, so you can see where work is going on.
- Each session also has its own command history, next to the shared one.

### Agents: run them side by side

- Give each agent a terminal and each project a session. A session shows up to 3×3 terminals side
  by side; the others keep running in their tabs.
- The tab shows the title the running agent sets. Sessions that have been busy for over 10 seconds
  move to the top of the list.
- When an agent rings the bell because it finished its answer or needs your approval, a yellow dot
  marks its tab and session. You also get a notification: at the bottom right when the
  window is in front, on the desktop when it is in the background. Click it to go to that
  terminal. Further bells from the same terminal do not notify again until you look at it, or
  switch to or away from CmdNemo.
- **Codex** rings the bell with its default settings. For **Claude Code**, add this to
  `~/.claude/settings.json`:

  ```json
  { "preferredNotifChannel": "terminal_bell" }
  ```

- Any program that rings the bell gets the same mark. The shell's own bell, such as a Tab with no
  match, does not count.
- CmdNemo does not hand out tasks to agents or keep their files apart. To run several in one
  repository, give each its own `git worktree`.

### Notes: text and to-do lists

![Notes tab: a to-do list with an overdue item and text notes, long ones shortened](docs/screenshots/notes-en.png)

- The *Notes* tab is next to *Commands* and *AI* in the right panel; the number on it is how many
  notes you have, leaving out the archived ones.
- A **text note** is free text. A **to-do list** has items to tick off, each with its own
  optional due date.
- Unfinished items past their due date turn red and their list moves to the top. An item due
  today is not overdue yet.
- The bell in the title bar counts the overdue items; click it to see only those.
- Tie a note to a session if you like, and use *This session* to see only its notes. Deleting
  the session keeps the note.
- Search covers titles, text and to-do items. A deleted note can be brought back with *Undo*.
- Cards show only the start of long notes; click one to open it in a large window, where you
  can read it all, edit the title and content, and press *Save*. Esc or the close button closes
  it without saving; ticks are saved right away.
- New notes go on top; the arrows on a note move it up or down. Lists with overdue items always stay
  above the rest.
- The box icon on a note moves it to the *Archive* tab. Archived notes have their own search, are
  listed ten to a page and are not counted as overdue. The same icon brings a note back.

![A note open in the large window, its title and text ready to edit](docs/screenshots/note-open-en.png)

### Passwords: a locked vault

- *Commands → Passwords* holds server and account passwords. Click one to paste it into the active
  terminal; you press Enter yourself, and the clipboard is not used.
- The run button pastes the password and presses Enter too. At an empty shell prompt it sends
  nothing, so the password does not run as a command or go into history.
- You choose the vault password the first time. It is not stored anywhere. If you forget it, reset
  the vault: the passwords in it are deleted, everything else stays.
- The vault locks after 10 minutes without use, time asleep included, and when the application closes.
  The **Lock** button locks it at once.
- Entries, names included, are encrypted with XChaCha20-Poly1305; the key comes from your password
  through Argon2id.
- A password pasted into a command line, not a password prompt, is visible and goes into history
  with that command.

### AI: describe the command

![AI tab: a question in plain words, the command it suggested, and its output in the terminal](docs/screenshots/ai-en.png)

- Open the *AI* tab and choose a service. Claude, OpenAI, Ollama and OpenRouter have their address
  filled in; *Other* takes any OpenAI compatible or Claude Messages address.
- Commands in the answer become cards to paste, run or save. Nothing runs by itself. Commands that
  look destructive are marked and can only be pasted; the check is a rough one, so read before
  you run.
- Your question, the names of your system and shell, and the current folder are sent, along
  with the earlier questions and answers in the same chat. Terminal output is not sent.
- Questions, answers and commands are kept with their dates. The tab lists your chats with their
  latest command; search them, click one to continue it, or start an empty one with *New*.
- The pencil icon renames a chat; on a question it edits the question, the answer and its commands.
  A deleted chat or question can be brought back with *Undo*. An unanswered question can be asked again.
- The API key is kept in the vault. Chats are stored unencrypted in the database, so keep passwords
  out of your questions.

### Layout: rows × columns

![Choosing the terminal layout by moving over a grid](docs/screenshots/layout-en.png)

- Click the grid button at the top right of the terminals and move over the squares:
  1×3 side by side, 2×2, up to 3×3. The current tab's terminal takes the first tile, the
  other tiles start empty, and the tabs keep their order.
- When the tabs no longer fit, the *+* button stays in place on the right and a down arrow
  appears next to it. The arrow lists every terminal in the session with its number, name and
  status; pick one to go to it.
- Drag a tab onto another tab to change the tab order.
- Drag a tab or a tile header to another tile to move it.
- Split terminals share one tab with a split icon. Another tab shows its terminal on its
  own; go back to the split tab and the layout is as you left it.
- The detach icon on a tile header returns that terminal to the tabs; the icon on the split
  tab returns all of them.
- Drag a tab or a tile header onto a session on the left to move the terminal there, with
  whatever is running in it.
- An empty tile offers to open a new terminal or take one from the tabs. Terminals that
  don't fit a smaller layout keep running in their tabs.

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

### Themes: easy on your eyes

- Pick one in Settings and it applies at once: Tokyo Night, Storm and Moon; Catppuccin Latte,
  Frappe, Macchiato and Mocha; Gruvbox Light and Dark; Ayu Light and Dark.
- Give the terminal its own theme; the list previews the terminal colours.
- Interface and console fonts are chosen separately. Secondary text and borders are kept
  readable in every theme.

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

The check runs shortly after every startup, then once a day while open, and sends GitHub only the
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

## Quick start

You don't have to start from an empty list: use the commands in the ready-made backup. It holds
235 described commands on 76 cards.

1. Download [commands-en.cnemo](backups/commands-en.cnemo)
   ([Turkish](backups/commands-tr.cnemo)); both are also in the `backups` folder of the package.
2. Open Settings with the gear in the title bar and choose *Restore…* next to *Commands and data*,
   then pick the file.
3. Choose *Add commands*. Only the ones you don't have are added.

A new installation already comes with these commands, in your system's language. The backup is
for getting them back after you deleted or changed them, or for having them in the other language.

## Using it

**Commands.** Each saved command is a card that can hold several templates. Open a card in the
builder to pick a template, put the command together from its options, or repeat one of the
last 10 commands you ran or copied from it. The play icon runs the card's last command again;
the arrow next to it lets you choose another one. Commands with `{{name}}` fields are pasted,
not run, so you can fill them in first. In history, the bookmark icon saves a command to your
library. Commands that start with a space are not recorded. The copy button pastes the command
straight into the terminal without running it and leaves your clipboard alone.

A new command can be plain text, parametric (options with rules, such as `tar`) or a chain of
commands joined with `|`, `&&`, `||` or `;`. Parametric definitions have a visual editor
behind the `>_` icon to the left of Settings; their JSON source can be viewed and edited too.
Type a fixed value under an option that takes one, or leave it empty to keep the `{{name}}`
field and fill it in at the terminal.
*Add from man page* reads the options from a command's man page or from pasted `--help`
output, and can update an existing definition the same way. 27 parametric
definitions come with the app, among them `tar`, `grep`, `find` and `rsync`.

### Shortcuts

| Shortcut | Action |
| --- | --- |
| ↑ ↓, Enter, Ctrl+Enter, Esc | In command search: move, paste, run, back to the console |
| Enter, Shift+Enter, Esc | In output search: match above, match below, close |
| Ctrl+Shift+Space | Next field to fill in |
| Ctrl+Shift+O | New session |
| Ctrl+Shift+PageUp / PageDown | Switch between open sessions |
| Ctrl+Shift+T / W | Open / close terminal |
| Ctrl+Tab, Ctrl+Shift+Tab, Alt+1…9 | Switch terminal |
| Ctrl+Shift+B / E | Toggle left / right panel |
| Ctrl+Shift+C / V | Copy / paste |
| Ctrl+click | Open a link; show a menu for a file or folder |
| Shift+PageUp / PageDown | Scroll the output by a page |
| Ctrl + / − / 0 | Font size |

File paths in the output are looked up in the terminal's current folder; paths with spaces, in
quotes or wrapped onto the next line work too. While Ctrl is held, clickable text is underlined.
While the terminal is connected to a remote machine over SSH, files are not opened and you get a
notification instead; web addresses still work. SSH inside a local `tmux` is not noticed.

Settings, help, search and new commands open from their buttons, not from shortcuts. When a session
has a single terminal, Alt+1…9 goes to the program in it.

These shortcuts and all the features are also explained in the *Help* window, behind the book
icon in the title bar.

In programs that use the mouse, such as vim, open the context menu with Shift+right click.

## Your data

Everything is stored in `~/.local/share/CmdNemo/commands.db`. Set `CMDNEMO_DB` to use
another file. History can contain sensitive text, so the folder is readable only by you.

### Backing up and restoring

In Settings, next to *Commands and data*:

- **Back up → Everything:** commands, sessions, notes, AI chats, history, settings and the vault in its
  encrypted form. It can contain sensitive text; keep it to yourself. You can protect the backup
  with a password; if you forget it, the backup cannot be opened.
- **Back up → Commands only:** cards, templates, your definitions and categories. Sessions,
  notes, chats, history and recent commands are left out, so you can share it. Check first that your own
  commands hold no server name or password.
- **Restore…** offers two ways. *Add commands* adds only what you don't have and changes nothing
  else. *Replace with backup* puts the backup in place of your data: a commands-only backup keeps
  your sessions, notes, chats and history, a full one replaces everything and restarts the application.

Before replacing, your current data is saved next to the database as
`cmdnemo-before-restore-<date>.cnemo`; restore that file to undo it. Backups are binary `.cnemo`
files (CBOR compressed with zstd). JSON backups from 0.8.0 and earlier can no longer be opened.

### Freeing up space

The *Storage* section in Settings shows how much space is used. You can delete all history or only
what is older than 30 or 90 days, choose how many commands to keep, and remove the old copies the
application made before upgrades and restores. The database file itself does not shrink; the freed
space is reused, and deleted text can stay in the file until it is overwritten.

When you update from an older version, the database is first copied to
`commands.db.v<version>.bak`, then the starter commands are added once; the ones you delete
don't come back.

## Development

```sh
cargo test
UPDATE_BACKUPS=1 cargo test starter_backups   # refresh backups/ after changing the starter commands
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
