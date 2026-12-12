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

## What came out (2026-12-12)

It is going to be Rebase's editor, with the fixes below and a rule for very long lines.

Milliseconds from a key press until the editor has handed over what to draw, on a desktop
processor; a frame at 60 Hz has 16.7. Painting adds 8 to 18 with a GPU (RTX 4070 Ti). A
laptop will be slower; that has not been measured.

| File | Typing near the top, usual / longest | Longest frame after jumping to the end, as published | With the fixes |
| --- | --- | --- | --- |
| Vue component, 901 lines | 0.7 / 1.3 | 76 | 19 |
| PHP class, 4,162 lines | 5.8 / 7.5 | 364 | 28 |
| `package-lock.json`, 9,834 lines | 1.6 / 2.3 | 71 | 11 |
| made-up PHP, 100,807 lines | 9 / 16 | 363 | 20 |
| made-up log, 25 MB, 388,773 lines | 12 / 13 | 175 | 22 |

Opening takes 20 to 70 ms. The first file of a language takes about 100 ms more, and the
first use of some of its rules up to 550 ms, once each time the program runs. The 25 MB log
(the most Rebase opens) takes about 700 MB of memory once it is all coloured.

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

### To work around, or to fix

- **Very long lines.** The whole line is coloured and drawn again for each key, also what is
  out of view. Coloured JSON on one line takes 9 ms per key at 10 kB, 51 ms at 50 kB, and
  7.9 s for the first frame at 1 MB. As plain text, 1 MB takes 30 ms per key, but searching
  in it 33 s. Rebase should open files with such lines as plain text and say so.
- **The cursor drifts away from the text on very long lines**: several characters at 50 kB,
  and at the end of a 200 kB line no text is drawn at all. An edit then isn't where it seems
  to be. gpui's editor does the same (../editor-test-gpui), so being plain text is not enough.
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
