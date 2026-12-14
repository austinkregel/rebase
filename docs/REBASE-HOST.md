# rebase-host: Rebase's own program on a machine

**A proposal. Nothing of it is built.** It is about the native Rebase (`native/`). "Checked"
means read in the code or measured on 2026-12-14; "expected" means it isn't.

## What is wrong today

Files are read and changed by compute-agent, which runs as root on Linux and macOS:

- New files and folders belong to root (checked; a file that is changed keeps its owner).
- Nothing stops a person from changing files that their own account couldn't.
- git runs as root too. It refuses repositories of other accounts, which is nearly all of them.
- Every new ability (watching files, searching, more of git) means a new message in
  compute-agent and in compute-agent-server, and an update of both everywhere.
- Crucible's `rebase-indexer` has to be let through the list of allowed commands.

## The idea

`rebase-host` is a small program that **runs as the person, in a login of theirs**, and does
everything about projects there. compute-agent does what it is good at: it opens the login.

```
 Rebase ── compute-agent-server ── compute-agent (root) ── login ── rebase-host (the person)
                                                                    files, git, search,
                                                                    watching, Crucible
```

1. Rebase opens a terminal for the account, the same way as for a terminal tab. The machine's
   own `login` asks for the password, where the account needs one.
2. In that terminal it starts `rebase-host`, which switches the terminal to raw mode and says
   hello. From then on Rebase and the program talk over it in messages.
3. If Rebase closes, or the network, the server or the agent goes away, the program stays. The
   terminal's keeper holds it, as it holds every terminal. Rebase attaches again.

Nobody gets more rights by it: the program can do what the person could type in a terminal.

### Why over a terminal

| Way | Why (not) |
|---|---|
| **A login terminal** | Is there today, opens a real session of the account, and survives restarts and updates. Already allowed, signed and recorded by the server |
| A new channel through agent and server | Somewhat faster, but both have to change, and something still has to open the login |
| The agent starts it as another user | Root then decides who somebody is, without `login` having asked. This is what we want to get away from |
| SSH | Ruled out: going through compute-agent-server is the point |

Is it quick enough? Checked, through compute-agent's real keeper, on a machine that was busy:

| | |
|---|---|
| There and back | 0.17 ms |
| Reading, 256 to 512 kB at a time, two requests on their way | 55 to 70 MB/s |
| Writing, 64 to 256 kB at a time | 49 to 54 MB/s |

The network and the server come on top, as they do now. Base64 takes a quarter of it, because
terminals carry text only. Nothing was lost.

## The parts

### Messages

- One JSON object on each line; contents of files as base64.
- Every request has a number, and answers come in any order. Large answers are cut into pieces
  of 64 kB, so that a small one never waits for a large one.
- **At most 512 kB are on their way** before Rebase has confirmed them. The keeper remembers
  the last 1 MB (checked), so nothing can be lost while Rebase is away for a moment.
- After an interruption Rebase attaches from the last byte it has. What it sent last may not
  have arrived, so it asks for the number of the last request that did, and sends the rest again.
- Saving stays as it is: only the new text is sent, and nothing is written if the file was
  changed meanwhile. So sending it twice does no harm.
- The first message says the version. If it doesn't fit, Rebase installs its own.

### Getting it onto the machine

**Rebase brings the program along and sends it over the terminal**, into
`~/.local/share/rebase/host/<version>/`. The machine needs no internet, the versions always
match, and what is trusted is the Rebase that the person is using; on Sunday that is part of the
signed image. So there is no download from GitHub on the machine, no checksum to keep up to
date, and no entry in the list of allowed commands.

- Builds: Linux on x86-64 and ARM without depending on the system's libraries, and macOS on
  ARM. Built and signed in CI; Sunday's image takes them with a fixed checksum.
- An update is put next to the old version. The old one ends when nobody uses it any more.
- If the home folder doesn't allow running programs, Rebase says that. It doesn't try elsewhere.

### Passwords

Accounts that the agent opens without a password aren't asked for one. For the others Rebase
asks **once for each machine, until that is restarted**: the program keeps running when Rebase
closes. While nobody is connected it watches nothing. The menu of a server gets "Sign out
there", which ends it.

### What moves

| | Today | Then |
|---|---|---|
| Reading, saving, making, renaming, deleting | compute-agent, as root | `rebase-host` |
| git | `git status` through the allowed commands | `rebase-host`, with the person's own settings |
| Noticing that a file was changed by something else | only on reading more, or on saving | `rebase-host` says so |
| Searching all of a project, and for file names | not there | `rebase-host` |
| Crucible | `rebase-indexer` through the allowed commands | started by `rebase-host`, as the person |
| Terminals | compute-agent | stay there |
| Machines, their figures and alerts | compute-agent | stay there |

`connection/requests.rs` is the only place in the native Rebase that asks about files, so the
tree, the editor and the viewers stay as they are.

## What it costs

- **Files of root can only be edited by a project that is open as root.** Today that works with
  any file, by accident. Others open to be read, if the account may read them.
- **The server's record no longer names files.** It has the path of every file that is read or
  changed through the agent (checked: `auditDetail`). Of a terminal it records who opened it,
  when and for which account, and counts what is sent.
- **Windows has no login terminals in compute-agent** (checked), so this can't work there yet.
- A second device that opens "the last terminal" could take this one. Home leaves alone what
  Rebase keeps, but only on the same device (checked). A label for a terminal, given when it is
  opened and shown in the list, solves that: one more field in compute-agent and in the server.
  It is the only change there.

## Steps

1. The program with hello, listing and reading, sent and started by Rebase; attaching again.
   The account of a project. The label in compute-agent.
2. Saving, making, renaming, deleting. From here Rebase no longer uses the agent's file
   messages on Linux and macOS.
3. git, and noticing changes.
4. Searching a project for text and file names.
5. Crucible on top of that.

The web version of Rebase keeps using the agent's messages, so those stay in compute-agent.

## Decided (2026-12-14)

1. **Files of root**: a project can be opened as another account, root included, where the
   machine allows that. Running as the person is the aim, but on many machines root is the only
   account there is, or the only one that may enter the folders that matter. So root is a choice
   like any other here, and not an exception with a warning at every step.
2. **Windows** keeps the agent's messages, because compute-agent can't open logins there. Rebase
   says so.
3. **The server's record** has who was signed in as whom, and when. That is the audit trail;
   `rebase-host` doesn't keep a list of its own.
