# Rebase, natively

Rebase as a program for Sunday, written with [iced](https://iced.rs): no web view, and
Rebase's own look. The app in the rest of this repository is not touched by it.

So far: the window with its columns, the machines with how they are doing, and their files as
a tree. Next: opening and saving files, and terminals. What files are edited with is there and
tested, but not used by the window yet: see [docs/editor.md](docs/editor.md).

## The window

| Part | |
|---|---|
| Servers | Those that are connected first. Figures turn yellow at 70% and orange at 90%, the temperature within 5° of the limit of its sensor |
| Files | The tree of the chosen server. The field above it takes any path |
| The middle | Where files will be open |
| Tools | Empty |
| The line at the bottom | The connection, the server, and the path of what is chosen |
| Home, at the end of it | Back to Sunday's Home. Rebase stays as it is |

Every column can be folded, and the edges between them dragged. That, the machine and the
open folders are remembered, in `rebase.json` in the state directory.

| Key | |
|---|---|
| Tab, Shift+Tab | the next or previous part of the window |
| Enter, Space | press a button, choose a machine, open or close a folder |
| ↑ ↓ Home End | move in a list |
| → ← | open a folder and go into it; close it and go out |
| Esc | empty the search; put the path back |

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
| `input.rs` | keys and clicks |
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
