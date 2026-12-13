# editor-test

A small program that tries [iced-code-editor](https://github.com/LuDog71FR/iced-code-editor)
as the editor of a native Rebase (Rust and iced, without a web view).

```sh
cargo run --release -- FILE...                # opens the files in a window
cargo run --release -- --make-files files     # writes the large made-up files
cargo run --release -- --measure FILE         # times the editor, painting in software
cargo run --release -- --measure-gpu FILE     # the same, painting with the GPU
```

Nothing is ever saved: Ctrl+S only shows that the editor asked for it. `--measure` sends real
key and mouse events through iced, without a window.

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
| PHP class, 4,162 lines | 2.1 / 3.6 | 364 | 28 |
| `package-lock.json`, 9,834 lines | 1.1 / 1.7 | 71 | 12 |
| made-up PHP, 100,807 lines | 3.5 / 6.0 | 363 | 32 |
| made-up log, 25 MB, 388,773 lines | 4.2 / 5.9 | 175 | 29 |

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
(the most Rebase opens) takes about 380 MB of memory once it is all coloured.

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
   within 2 to 4 frames, worked out from the lines around it, and the exact ones replace them.
   In 523 real files of 25 languages 1.3 % of the characters have another colour until then.
   Minified JavaScript is the weak spot: 16 %, and 12 frames. Text inside a string or comment
   of hundreds of lines can be wrong too. The frame of the jump itself takes up to 20 ms more
   for it, which the table above includes.
10. **Searching jumped to the first match in the file**, not to the next one from the cursor.
11. **Two cursors that an edit brought to one place** stayed two, and the next Backspace
    deleted twice.
12. **Some JavaScript froze the editor for good**: `for (;;) {` with two comments before its
    end. The mistake is in the grammar of `two-face` 0.5.2; 0.5.3 is now required. The editor
    has no guard against another grammar with such a mistake.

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
- Line numbers of six digits are cut off.
- **Pinned headers show the wrong line** where the brace is on a line of its own, as in PHP:
  `{` instead of the class, `/**` for a comment.
- Characters outside ASCII are drawn in iced's default font, not the editor's, so they
  don't line up in columns.

### Missing, compared with Rebase's editor today

- read-only files (Rebase uses that for shortened and binary ones)
- selecting a rectangle
- colours for keywords, functions and types of one's own (six other kinds can be set), and
  italic comments

### Not tried

Language servers, input methods, the clipboard between programs, a laptop's GPU, and macOS
and Windows.
