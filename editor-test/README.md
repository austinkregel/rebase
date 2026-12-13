# editor-test

A small program that tries [iced-code-editor](https://github.com/LuDog71FR/iced-code-editor)
as the editor of a native Rebase (Rust and iced, without a web view).

```sh
cargo run --release -- FILE...                # opens the files in a window
cargo run --release -- --make-files files     # writes the large made-up files
cargo run --release -- --measure FILE         # times the editor, painting in software
cargo run --release -- --measure-gpu FILE     # the same, painting with the GPU
cargo run --release -- --measure-parts FILE   # times reading a file of over 2 MB in parts
cargo run --release -- --slow 600 FILE...     # in a window, with reads that take 600 ms longer
```

Nothing is ever saved: Ctrl+S only shows that the editor asked for it. `--measure` sends real
key and mouse events through iced, without a window. The made-up files take 160 MB.

## Our copy of the editor

Rebase uses a copy of iced-code-editor with changes of ours. `Cargo.toml` expects it beside
this repository, in `../../iced-code-editor`, on the branch `trial`. That branch starts from
the project's own `main` (d636281, after 0.7.1) and has one commit for each change.

We contribute the changes back in one step of its own, once Rebase has what it needs and has
been using them for a while, not one by one. To keep that possible, each commit follows the
project's rules (`docs/DEV.md` there): tests that were seen failing without the change, the
linter and formatter clean, and an entry in the changelog. Before contributing:

1. take in what is new on the project's `main`, and drop what it has solved by then;
2. run all its tests, and the tests here, again;
3. ask the author whether they want it as one pull request or several;
4. say in it that AI wrote the changes. The project has no rules about that (looked up on
   2026-12-12), and its author does the same.

## What came out (2026-12-13)

It is going to be Rebase's editor, with the fixes below. Lines are always wrapped.

Milliseconds from a key press until the editor has handed over what to draw, on a desktop
processor; a frame at 60 Hz has 16.7. Painting adds 8 to 20 with a GPU (RTX 4070 Ti), also
for long lines. A laptop will be slower; that has not been measured.

| File | Typing near the top, usual / longest | Longest frame after jumping to the end, as published | With the fixes |
| --- | --- | --- | --- |
| Vue component, 901 lines | 1.6 / 2.3 | 76 | 25 |
| PHP class, 4,162 lines | 2.1 / 3.6 | 364 | 21 |
| `package-lock.json`, 9,834 lines | 1.1 / 1.7 | 71 | 10 |
| made-up PHP, 100,807 lines | 3.5 / 6.0 | 363 | 17 |
| made-up log, 25 MB, 388,773 lines | 4.5 / 6.4 | 175 | 18 |

Files that are one very long line, or nearly:

| File | A key press, as published | With the fixes | Searching, as published | With the fixes |
| --- | --- | --- | --- | --- |
| JSON, 10 kB | 9 | 1.7 | | 0.4 |
| JSON, 50 kB | 56 | 2.4 | | 2.3 |
| JSON, 200 kB | 217 | 3.1 | 1,100 | 3.4 |
| JSON, 1 MB | | 8.0 | | 7.2 |
| plain text, 1 MB | 29 | 5.6 | 27,000 to 33,000 | 5.9 |
| `bootstrap.min.css`, 162 kB | | 2.3 | | 2.5 |
| `forge.min.js`, 282 kB | | 4.2 | | 3.9 |

Opening takes 20 to 70 ms. The first file of a language takes about 100 ms more, and the
first use of some of its rules up to 550 ms, once each time the program runs. The 25 MB log
(the most Rebase opens) takes about 380 MB of memory once it is all coloured. Such a file is
only loaded whole to edit it, see below.

PHP and Vue are coloured properly, with the crate's `two-face` feature.

### Fixed in our copy

1. **Stuttering while it colours.** Colouring may take 8 ms of a frame, but every visible
   line started that anew. Jumping to the end of the 100,807 lines gave 9 s of 200 ms frames.
   Now colouring takes as long, but doesn't hold up anything else.
2. **Colouring that stops halfway.** It went on only with the next redraw, which may not come
   while nobody does anything.
3. **Pinned headers that stay plain.** A header shown before its line was coloured never got
   its colours, and colouring it had no time limit.
4. **Opening or closing search scrolled to the top** of the file, and so did turning line
   wrapping on or off.
5. **Very long lines.** The whole line was coloured and measured again for each key, also what
   is out of view. Now it is coloured in pieces, as far as it is shown. Checked with 207 real
   files with lines of 3 to 120 kB, in 26 languages: 199 have the same colours as before. Four
   have a stretch that can't be cut, over 16 kB, which stays plain. Two minified JavaScript
   files differ in less than 1 % of the text, and two C++ files that end in `.inc`, taken for
   assembly, in about 25 %.
6. **Searching a very long line** drew every match, also far out of view.
7. **Editing coloured everything below again**, also for undo. Now only what really changes.
8. **Wrapped rows ran under the scrollbar**, and a few pixels past the edge.
9. **Plain text after a jump far ahead**, until everything before it was coloured: about 10 s
   in the 100,807 lines of PHP, 30 s in the 25 MB log. Now the text in view gets colours
   within 2 to 8 frames (0.1 s), worked out from the lines around it, and the exact ones
   replace them. In 523 real files of 25 languages 1.3 % of the characters have another colour
   until then. Minified JavaScript is the weak spot: 16 %. Text inside a string or comment of
   hundreds of lines can be wrong too.
10. **Searching jumped to the first match in the file**, not to the next one from the cursor.
11. **Two cursors that an edit brought to one place** stayed two, and the next Backspace
    deleted twice.
12. **Some JavaScript froze the editor for good**: `for (;;) {` with two comments before its
    end. The mistake is in the grammar of `two-face` 0.5.2; 0.5.3 is now required. The editor
    has no guard against another grammar with such a mistake.
13. **Line numbers of six digits were cut off.**
14. **The editor can be read-only**, and can show a part of a longer document. Both are new.

## Files over 2 MB

Up to 2 MB a file is loaded whole. A larger one is read in parts of 1 MB (`src/document.rs`):

- The editor holds the parts around what is in view, about 4 MB at most. The next one is read when
  less than 0.5 MB is left before it, and distant ones are dropped. Text that is selected is
  not, up to 25 MB.
- The scrollbar stands for the whole file. Dragging it shows what is loaded at once, and reads
  the rest after a pause of 150 ms or on letting go. Ctrl+Home, Ctrl+End and going to a line
  work for the whole file too.
- It is read-only. "Load whole file to edit" loads all of it, up to 25 MB.

It only uses what Rebase's agent can do today: reading a range of a file
(`docs/PROTOCOL-RANGED-IO.md`).

Milliseconds on the same desktop processor, with `--measure-parts`, usual / longest:

| | PHP, 97 MB | JSON, 32 MB on one line | Log, 25 MB |
| --- | --- | --- | --- |
| A frame while scrolling | 10 / 18 | 19 / 32 | 11 / 16 |
| Taking in 1 MB | 20 to 25 / 42 | 13 to 20 / 32 | 13 to 16 / 33 |
| The frame after that | 13 to 15 / 22 | 22 to 26 / 33 | 12 / 17 |
| Frames until a jump has its colours | 6 to 8 | 2 to 4 | 3 to 6 |
| Opening | 11 | 11 | 11 |
| Memory, after jumping around | 280 MB | 310 MB | 240 MB |

Loading all 25 MB of the log takes 0.5 s, of which 0.17 s at once at the end: the window
stands still for that long. Reading over a network comes on top of all these.

Taking in a part does not change what is in view, with these exceptions:

- the line numbers get more room once there are 100,000 of them, and again at a million;
- a pinned header disappears when the line it shows is dropped.

### What to know about it

- **Line numbers are unknown after a jump**, until everything before has been read once.
  The gutter is empty then. Going to a line reads everything before it: 48 MB for line
  2,000,000 of the PHP file.
- **Search, "select all" and pinned headers only know what is loaded.** The line above the
  text says so for the first two.
- A very long line can only be read from somewhere in its middle. The part then starts after
  what looks like the end of a value (`},`, `;`). Where that is wrong, or there is none, the
  colours are wrong up to the end of the line. The column is not shown there.
- **A file that changes while it is open is only noticed when it gets shorter.** The protocol
  gives its size, but not when it was changed. It allows a size of -1 for unknown, which is
  not handled here.
- Characters that are not UTF-8 can't be edited, as in small files.
- **The line height is 21 pixels**, 1.4 times the font size as in Rebase, and must be whole
  pixels. Otherwise rounding moves the rows by one now and then, millions of pixels down.
- The editor's own scrollbar, in a file of 25 MB loaded whole, has a handle of 2 pixels, which
  is hard to grab.

Saving only what changed, so that files over 25 MB could be edited, needs new commands in the
agent and the server. The protocol is written, but not built.

### To work around, or to fix

- **Without wrapping, very long lines don't work**: the cursor drifts away from the text,
  several characters at 50 kB, and at the end of a 200 kB line no text is drawn at all.
  Wrapped lines don't have that. gpui's editor does (../editor-test-gpui).
- A few things still read a whole long line: double-clicking a word, finding the matching
  bracket, following a link with Ctrl, and searching for whole words or patterns.
- **Bracket colours by depth must stay off** (`set_bracket_pair_colorization_enabled`). They
  take time with the square of a line's length: 76 s for that 1 MB line. Rebase has none today.
- **Mixed line endings are changed on saving**, all to the more common kind, without a word.
  Rebase should notice them when opening the file.
- **Deleting everything leaves an empty line** in a file that ended with one.
- **Fonts must be loaded before the first editor is made** (`look::load_fonts`). iced loads
  them with its first window; until then the editor measures another font, and text overlaps.
- **iced's default features are always on**: both renderers, X11, and the desktop's theme. A
  build with only the GPU renderer needs a change in the crate.
- **Pinned headers show the wrong line** where the brace is on a line of its own, as in PHP:
  `{` instead of the class, `/**` for a comment.
- Characters outside ASCII are drawn in iced's default font, not the editor's, so they
  don't line up in columns.

### Missing, compared with Rebase's editor today

- selecting a rectangle
- colours for keywords, functions and types of one's own (six other kinds can be set), and
  italic comments

### Not tried

Language servers, input methods, the clipboard between programs, a laptop's GPU, and macOS
and Windows.
