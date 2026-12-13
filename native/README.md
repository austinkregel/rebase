# Rebase, natively

Rebase as a program for Sunday, written with [iced](https://iced.rs): no web view, and the
look of Sunday's own screens. The app in the rest of this repository is not touched by it.

So far: the window with its columns, the machines with how they are doing, and their files as
a tree. Next: opening and saving files, with the editor from `../editor-test`, and terminals.

## The window

| Part | |
|---|---|
| Machines | Those that are connected first. Figures in orange are worth a look: 90% or more, or a sensor within 5° of its limit |
| Files | The tree of the chosen machine. The field above it takes any path |
| The middle | Where files will be open |
| Tools | Empty |
| Home, at the top | Back to Sunday's Home. Rebase stays as it is |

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

| In `src/` | |
|---|---|
| `machines.rs` | the machines and their figures |
| `files.rs`, `paths.rs` | the tree, and paths on machines that can be Windows ones |
| `layout.rs` | the columns, and what is remembered between starts |
| `input.rs` | keys and clicks |

The server has to pass `dir_list_request` on to agents. Where one doesn't, as v0.3.1, Rebase
says so in place of the files. Agents list at most
5,000 names of a folder, without saying that there are more; Rebase does.

## Building

It is built with `sunday-kit`, the library that Sunday's programs share: the look, the
connection to the server and the sign-in. That isn't published. `Cargo.toml` expects Sunday
in `../../buildroot/sunday`, seen from this folder.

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
