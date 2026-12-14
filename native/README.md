# Rebase, natively

Rebase as a program for Sunday, written with [iced](https://iced.rs): no web view, and
Rebase's own look. The app in the rest of this repository is not touched by it.

So far: the window with its columns, the machines with how they are doing, their files as a
tree where they are made, renamed and deleted, opening, editing and saving them in tabs and
splits, viewers for files that aren't text, terminals in the same tabs, projects, the state
of git, a command palette, notifications, and settings. Next: Crucible. What texts are edited
with is in [docs/editor.md](docs/editor.md).

## The window

| Part | |
|---|---|
| Servers | Those that are connected first. Figures turn yellow at 70% and orange at 90%, the temperature within 5° of the limit of its sensor |
| Files | The tree of the chosen server. The field above it takes any path. What can be done with a file or folder is in the menu of the right button, and beside the lines the one for the folder at the top |
| Projects | In the same column, behind the second button over it: the projects of all servers, with their folders. The third is there while one is open |
| Settings | In the same column, behind the last button over it |
| The middle | The open files and terminals, in tabs. A tab can be dragged to another place among the tabs, or to a side of a part to split it. It stays when another server is chosen |
| Tools | The terminals that are open, and a button for another one |
| The line at the bottom | The project that is open, with the way out of it, the connection, the server, the branch and how many files are changed there, the path of the file or whose terminal it is, how many files have changes that aren't saved, a button for a new terminal, and the bell with the notifications |
| Home, at the end of it | Back to Sunday's Home. Rebase stays as it is |

Every column can be folded, and the edges between columns and between parts of the middle
dragged. That, the machine, the open folders and the open files are remembered, in
`rebase.json` in the state directory, and projects in `projects.json` beside it. What is in the files is not: a file is read again when
its tab shows, and changes that weren't saved are gone with the program. Sunday is told which
files those are, and asks before it closes Rebase.

A tab with changes has a dot, and closing it asks first. If something else changed the file
meanwhile, nothing is overwritten: the line above the text says so.

A name is typed where it will be, in the tree. Enter takes it, and so does going on to
something else; Esc doesn't. If it can't be had, the line below says why, and another can be
typed. Open files go along when they or their folder are renamed, and close when they are
deleted. Deleting asks first, and so does anything in a folder that the system needs.

### Files that aren't text

What opens a file depends on what is in it, not on its name. Only Markdown and SVG go by the
name as well, because they are text.

| File | |
|---|---|
| PNG, JPEG, GIF, WebP, BMP, ICO | The picture, made smaller if it doesn't fit. The button above it shows it in its own size. Of a GIF only the first picture is shown |
| SVG | The drawing. It can't load anything, neither from the machine nor from the network |
| Markdown | What it says. A link to a heading or another file is followed, and the address of any other can be copied. Of pictures only the description is shown |
| PDF | The pages, each drawn when it comes into view |
| zip, and what is one inside (jar, docx and so on) | The list of what is in it, and the text or picture that is chosen. Only the list and that one are read from the machine |
| Text in UTF-16 | The text, which can't be changed |
| Everything else | The bytes, 16 in a line. Any size works, as only those near the view are read |

Ctrl+Shift+V, or the button above it, switches Markdown and SVG between that and their
source, where they are edited. Markdown over 500 KB only has its source: all of it would be
laid out at once, which took 6 seconds for 1.9 MB.

Pictures and PDFs can have up to 64 MB. What is larger or damaged is shown as bytes, and the
line above says why. So are sound, video, AVIF, HEIC and TIFF: nothing here decodes them.

### Projects

A project is a name for some folders of one server. "New Project from Folder", in the menu of
a folder, makes one, and so does the button over the list. More folders are added in the
project's menu by their path, or with "Add to …" in the menu of a folder. A folder that is in
another one of the same project can't be added, so that no file is there twice. Deleting a
project deletes no files.

Pressing a project shows its folders, and pressing twice opens it. The window is for that
project alone then:

- The column shows its folders, and only its server is left of the others, which are folded.
  They can be opened.
- The middle has the tabs, splits and terminals of the project. Those of other projects, and
  those without one, stay as they were: nothing is closed, and changes that aren't saved are
  still there. A dot beside a project in the list says that it has some.
- A new terminal starts in its first folder.

The ◆ in the line at the bottom leads out of it, back to what was open before. Rebase starts
with the project that was open last.

If a server comes back under another id, because it was set up again for example, its projects
go along, as long as only one server can be meant. "Move to Another Server…" does that by hand.

### Git

The branch and the number of changed files are those of the first folder of the project that
is open, or else of the folder at the top of the tree. Rebase asks the machine again when a
file was saved, made, renamed or deleted, when a command has ended in a terminal there (in
shells that tell), when the machine is back, and when it is pressed. A folder that isn't in a
repository shows nothing. If git doesn't say, only its icon is there, with the reason in its
hint and in the column of the project.

Git runs there as the account of the agent, and doesn't read repositories of other accounts.
The agent has to be allowed to run `git status`, as it is by default.

### Terminals

A terminal is one of the machine itself: its own `login` asks for the password. Rebase asks
for the account, once for each machine, and takes the one that Sunday's Home used there, if
there is one. "New Terminal As…", in the menu of the right button, asks again.

| | |
|---|---|
| Closing a tab | ends its terminal, and what runs in it. Nothing asks first |
| Typing `exit` | closes the tab |
| Closing Rebase | leaves the terminals running. Rebase goes back to them when it starts |
| The network, the server or the agent is gone for a while | the line above says so. What runs in the terminal goes on, and what is typed meanwhile isn't sent |
| The terminal has ended otherwise, for example because the machine was restarted | the tab stays and says so. Enter starts another |

A new terminal goes beside the other ones. If there are none, it goes in a new part below the
files. Home's own Terminal doesn't take over those that Rebase has open.

"Open in Terminal", in the menu of a folder, types `cd` there. It waits until a shell is seen
to be ready for a command, because before that it would be typed as the password. The line
above says so, and has a button for shells that don't tell (Rebase goes by bracketed paste).
It is greyed out for folders with control characters in their name.

Nearly all keys are for the program in the terminal. These are for the window:

| Key in a terminal | |
|---|---|
| Ctrl+Shift+P | the command palette |
| Ctrl+Tab, Shift+F6 | the next tab; out of the terminal |
| Ctrl+Shift+C, Ctrl+Shift+V | copy and paste |
| Ctrl+Shift+F | find in what was printed. The newest match comes first; Enter and ↑ go back, ↓ forward, Esc closes it |
| Ctrl+Shift+K | clear |
| Ctrl+Shift+W | close the tab |
| Ctrl+Shift+\ | put the tab in a new part below |
| Shift+Page Up, Shift+Page Down | scroll |

### The command palette

Ctrl+Shift+P opens a list of everything that can be done now, with its keys: what the buttons
and menus do, going to a server, project or terminal, and the commands of the editor for the
text that shows. Letters of a name are enough to find it, as long as they are in order: `tsb`
finds "Toggle Servers Sidebar". ↑, ↓, Page Up and Page Down choose, Enter does it, and Esc or
the same keys close the list.

### Notifications

What went wrong, and when the connection is lost or back, shows at the bottom right. Errors
stay until they are put away, the others 5 or 8 seconds, and longer while the pointer is on
one. At most four show at once.

All of them are kept behind the bell, up to 200 and until Rebase ends. Its number says how many
are new. The alerts of the server that is chosen are in the same list: what its agent found in
the log of the system, such as a disk that fails or a program that ran out of memory. In the
list ↑ and ↓ choose one, and Delete removes it.

What can be put right at once is said elsewhere: what is wrong with a name under its field, with
a path in the line at the bottom, and with a file that can't be saved above its text.

### Settings

The last button over the column with the files shows them. Everything is used at once, also for
what is open already, and is for this device only: `settings.json` in the state directory. If
that can't be read, everything is as it was at first, and a notification says so.

| | |
|---|---|
| UI scale | 80% to 150% of the size that Sunday has. With the pointer the window follows once the slider is let go |
| Theme | Midnight, Dim or High contrast. The colours in code stay the same |
| Accent | One of six colours, or any other, written like `#f2778a`. It stays when the theme changes |
| Font size, Tab size | Of texts, and of terminals the font size |
| Line numbers, Highlight active line, Code folding gutter, Bracket matching, Auto-close brackets, Indent with tabs | On or off. Without the gutter, code can still be folded with keys |

Two settings of the app aren't here. Long lines are always wrapped
([docs/editor.md](docs/editor.md) says why), and there is no completion yet that could be
turned off.

### Keys

| Key | |
|---|---|
| Ctrl+Shift+P | the command palette |
| Ctrl+` | a new terminal on the chosen server |
| Tab, Shift+Tab | the next or previous part of the window |
| Enter, Space | press a button, choose a machine, open or close a folder, open a project |
| ↑ ↓ Home End | move in a list, or between settings |
| → ← | open a folder and go into it; close it and go out. The next or previous value of a setting |
| Esc | empty the search; put the path back; give up a name; close a menu or a question |
| F2, Delete | rename or delete what is selected in the tree, or the project |
| Menu, Shift+F10 | what can be done with it |
| F6, Shift+F6 | the next or previous of: the servers, the files, every part of the middle. In a text Tab is for the text, so this is the way out |
| Ctrl+S | save |
| Ctrl+W | close the tab |
| Ctrl+Tab, Ctrl+Page Down; with Shift, Ctrl+Page Up | the next or previous tab |
| Ctrl+\, Ctrl+Shift+\ | put the tab in a new part on the right, or below |
| Ctrl+Shift+V | switch Markdown or SVG between its source and what it says |
| ↑ ↓ Page Up, Page Down, Home, End | scroll what isn't text, or move in the list of an archive |
| Ctrl+B, Ctrl+J | fold the servers, or the tools |

## How it fits together

One thread (`src/connection.rs`) talks to the compute-agent-server over the WebSocket that
its dashboard uses. `src/app.rs` decides what each message changes, and `src/view.rs` draws.

The look is that of the app in this repository: its themes
(`src/services/appearance.ts`), its sizes, and Heroicons. `src/paint.rs` has the colours and
`src/look.rs` the rest, and nothing else has a colour of its own. The letters are JetBrains Mono, which the app asks for
by name and this one brings along.

| In `src/` | |
|---|---|
| `connection/requests.rs` | reading, saving, making, renaming and deleting files on machines, and asking git there |
| `machines.rs` | the machines and their figures |
| `app/projects.rs` | what is done with projects: the list, the forms, opening one and leaving it |
| `projects.rs` | which projects there are |
| `settings.rs`, `app/settings.rs` | what can be set, and what follows when it changes |
| `kept.rs` | files in the state directory. A damaged one is put aside and said to be, never overwritten |
| `files.rs`, `paths.rs` | the tree, and paths on machines that can be Windows ones |
| `layout.rs` | the columns, and what is remembered between starts |
| `middle.rs` | what is open: what is done with tabs, and what that needs from the window |
| `panes.rs` | how the middle is divided, and which tabs are in which part |
| `tabs.rs` | one open file: reading and saving it, and what is special about it |
| `viewers.rs`, `viewers/` | files that aren't text: what one is, reading as much of it as is needed, and decoding and drawing it beside the window's own thread |
| `terminals.rs` | one terminal: what it is doing, and when it can be told to go to a folder. The terminal itself is the kit's |
| `git.rs` | what git says about a folder, and when to ask it |
| `front.rs` | what is in front of the window: menus, questions, the command palette and the list of notifications |
| `notifications.rs` | what happened: how long each shows, and what is new |
| `palette.rs`, `app/commands.rs` | the command palette: finding a command, and which there are |
| `input.rs` | keys and clicks |
| `around.rs` | a widget for what iced's own don't tell |
| `apart.rs` | a widget that keeps what one tab remembers away from the next |
| `keeps.rs` | a widget that keeps how far something was scrolled while another tab shows |
| `document.rs`, `document/` | a file being edited, of any size: what is loaded, what was changed, undo, and what is saved |
| `bar.rs` | the scrollbar of a whole file, of which the editor has a part |
| `paint.rs` | the colours of the theme that is set |
| `look.rs` | letters, icons, and the buttons and fields made of them. What an editor and a terminal are set up with |
| `view/` | a file for each part of the window |

What is asked of machines is in `src/connection/requests.rs`. Files are read and changed in
parts ([docs/PROTOCOL-RANGED-IO.md](../docs/PROTOCOL-RANGED-IO.md)), which takes v0.3.2 of
compute-agent-server and v0.0.59 of compute-agent, or later ones. With an older server Rebase says
so, and with an older agent files can only be read. Agents list at most 5,000 names of a folder;
Rebase says when there are more.

## Building

It is built with `sunday-kit`, the library that Sunday's programs share: the connection to
the server, the sign-in, terminals and the keyboard's ring. `Cargo.toml` expects
[Sunday](https://github.com/austinkregel/Sunday) in `../../buildroot/sunday`, seen from this folder,
and our copy of the editor, on its branch `trial`, in `../../iced-code-editor`. That copy isn't
public yet ([docs/editor.md](docs/editor.md)), so for now only we can build this.

Exactly one renderer is built in, as in Sunday: `gpu` (wgpu) or `software` (tiny-skia).

```bash
cargo test --features software
mkdir -p target/state
SUNDAY_SERVER_URL=https://machines.example.com STATE_DIRECTORY=$PWD/target/state \
    SUNDAY_UI_SCALE=1 RUST_LOG=info cargo run --features software
```

GitHub runs the tests, clippy, whose warnings count as errors there, and a check that the version
for the device compiles, with the newest Sunday and editor (`.github/workflows/ci.yml`).

Rebase doesn't sign in itself. It uses the sign-in that Sunday's Home has left in the state
directory (`account.json`), and says so when there is none. The Home button needs Sunday's
consoles; elsewhere it says why it can't. Sunday also sets `SUNDAY_RUN`, and then its notices about
an empty battery show at the top of the window. Esc or their button closes them.
