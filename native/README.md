# Rebase, natively

Rebase as a program for Sunday, written with [iced](https://iced.rs): no web view, and
Rebase's own look. The app in the rest of this repository is not touched by it.

So far: the window with its columns, the machines with how they are doing, their files as a
tree where they are made, renamed and deleted, and opening, editing and saving them in tabs
and splits. Next: terminals. What texts are edited with is in [docs/editor.md](docs/editor.md).

## The window

| Part | |
|---|---|
| Servers | Those that are connected first. Figures turn yellow at 70% and orange at 90%, the temperature within 5° of the limit of its sensor |
| Files | The tree of the chosen server. The field above it takes any path. What can be done with a file or folder is in the menu of the right button, and beside the lines the one for the folder at the top |
| The middle | The open files, in tabs. A tab can be dragged to another place among the tabs, or to a side of a part to split it. It stays when another server is chosen |
| Tools | Empty |
| The line at the bottom | The connection, the server, the path of the file, and how many files have changes that aren't saved |
| Home, at the end of it | Back to Sunday's Home. Rebase stays as it is |

Every column can be folded, and the edges between columns and between parts of the middle
dragged. That, the machine, the open folders and the open files are remembered, in
`rebase.json` in the state directory. What is in the files is not: a file is read again when
its tab shows, and changes that weren't saved are gone with the program. Sunday is told which
files those are, and asks before it closes Rebase.

A tab with changes has a dot, and closing it asks first. If something else changed the file
meanwhile, nothing is overwritten: the line above the text says so.

A name is typed where it will be, in the tree. Enter takes it, and so does going on to
something else; Esc doesn't. If it can't be had, the line below says why, and another can be
typed. Open files go along when they or their folder are renamed, and close when they are
deleted. Deleting asks first, and so does anything in a folder that the system needs.

| Key | |
|---|---|
| Tab, Shift+Tab | the next or previous part of the window |
| Enter, Space | press a button, choose a machine, open or close a folder |
| ↑ ↓ Home End | move in a list |
| → ← | open a folder and go into it; close it and go out |
| Esc | empty the search; put the path back; give up a name; close a menu or a question |
| F2, Delete | rename or delete what is selected in the tree |
| Menu, Shift+F10 | what can be done with it |
| F6, Shift+F6 | the next or previous of: the servers, the files, every part of the middle. In a text Tab is for the text, so this is the way out |
| Ctrl+S | save |
| Ctrl+W | close the tab |
| Ctrl+Tab, Ctrl+Page Down; with Shift, Ctrl+Page Up | the next or previous tab |
| Ctrl+\, Ctrl+Shift+\ | put the tab in a new part on the right, or below |
| Ctrl+B, Ctrl+J | fold the servers, or the tools |

## How it fits together

One thread (`src/connection.rs`) talks to the compute-agent-server over the WebSocket that
its dashboard uses. `src/app.rs` decides what each message changes, and `src/view.rs` draws.

The look is that of the app in this repository: the colours of "Midnight"
(`src/services/appearance.ts`), its sizes, and Heroicons. `src/look.rs` has all of it, and
nothing else has a colour of its own. The letters are JetBrains Mono, which the app asks for
by name and this one brings along.

| In `src/` | |
|---|---|
| `connection/requests.rs` | reading, saving, making, renaming and deleting files on machines |
| `machines.rs` | the machines and their figures |
| `files.rs`, `paths.rs` | the tree, and paths on machines that can be Windows ones |
| `layout.rs` | the columns, and what is remembered between starts |
| `middle.rs` | the open files: what is done with tabs, and what that needs from the window |
| `panes.rs` | how the middle is divided, and which tabs are in which part |
| `tabs.rs` | one open file: reading and saving it, and what is special about it |
| `front.rs` | menus and questions, in front of the window |
| `input.rs` | keys and clicks |
| `around.rs` | a widget for what iced's own don't tell |
| `document.rs`, `document/` | a file being edited, of any size: what is loaded, what was changed, undo, and what is saved |
| `bar.rs` | the scrollbar of a whole file, of which the editor has a part |
| `look.rs` | colours, letters, icons, and the buttons and fields made of them |
| `view/` | a file for each part of the window |

What is asked of machines is in `src/connection/requests.rs`. Files are read and changed in
parts ([docs/PROTOCOL-RANGED-IO.md](../docs/PROTOCOL-RANGED-IO.md)), which takes versions after
v0.3.1 of compute-agent-server and v0.0.58 of compute-agent. With an older server Rebase says
so, and with an older agent files can only be read. Agents list at most 5,000 names of a folder;
Rebase says when there are more.

## Building

It is built with `sunday-kit`, the library that Sunday's programs share: the connection to
the server, the sign-in and the keyboard's ring. That isn't published. `Cargo.toml` expects Sunday
in `../../buildroot/sunday`, seen from this folder, and our copy of the editor, on its branch
`trial`, in `../../iced-code-editor`.

Exactly one renderer is built in, as in Sunday: `gpu` (wgpu) or `software` (tiny-skia).

```bash
cargo test --features software
mkdir -p target/state
SUNDAY_SERVER_URL=https://machines.example.com STATE_DIRECTORY=$PWD/target/state \
    SUNDAY_UI_SCALE=1 RUST_LOG=info cargo run --features software
```

Rebase doesn't sign in itself. It uses the sign-in that Sunday's Home has left in the state
directory (`account.json`), and says so when there is none. The Home button needs Sunday's
consoles; elsewhere it says why it can't.
