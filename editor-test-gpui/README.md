# editor-test-gpui

The same tests as [editor-test](../editor-test/README.md), for the code editor of
[gpui-component](https://github.com/longbridge/gpui-kit) 0.13.0, on gpui (the toolkit of the
Zed editor). It shows which of iced-code-editor's problems are its own.

```sh
cargo run --release -- FILE                       # opens the file in a window
cargo run --release -- --measure FILE             # times the editor, without a window
cargo run --release -- --picture FILE PNG KEY...  # presses keys, then saves a picture
cargo run --release -- --keys FILE KEY...         # presses keys, then prints the text
```

Needs Rust 1.100 (gpui uses `std::mem::DropGuard`). The made-up files come from
`../editor-test` (`--make-files`). Nothing is ever saved.

## What came out (2026-12-12)

The editor is faster and more complete than iced-code-editor, and shares only its trouble
with very long lines. But it is part of another toolkit: gpui's widgets and iced's can't be
in one window.

Milliseconds from a key press until the editor has handed over what to draw, as in
editor-test, on the same desktop. "iced" is iced-code-editor with the fixes in our copy of it.

| | iced | gpui |
| --- | --- | --- |
| Typing near the top, usual / longest: Vue, 901 lines | 0.7 / 1.3 | 1.7 / 3.5 |
| PHP class, 4,162 lines | 5.8 / 7.5 | 3.4 / 4.3 |
| `package-lock.json`, 9,834 lines | 1.6 / 2.3 | 1.2 / 1.6 |
| made-up PHP, 100,807 lines | 9 / 16 | 4.3 / 6.3 |
| made-up log, 25 MB, 388,773 lines | 12 / 13 | 0.7 / 1.2 (not coloured) |
| Longest frame around a jump to the end, all five files | 11 to 28 | 1.2 to 5.3 |
| 100,807 lines of PHP coloured after | 9.8 s, once at the end | 0.7 s, in the background |
| Searching "order" in the 25 MB log | 6 | 120 to 170 for each letter typed |

Painting takes 10 to 21 ms, of 1.8 times as many pixels as in editor-test.

### iced-code-editor's problems, here

- **Stuttering while it colours, and colouring that stops:** no. It parses on other threads.
- **Search scrolls to the top:** no.
- **Mixed line endings are changed on saving:** no, the file stays as it is. But Enter always
  puts in `\n`, also in a file with `\r\n`, so typing can mix them.
- **Deleting everything leaves an empty line:** no.
- **Line numbers of six digits are cut off:** no.
- **No read-only files, rectangle selection, or colours of one's own for every kind of
  word:** it has all three, and folding. Only the colours have been tried.
- **Characters outside ASCII don't line up in columns:** the same.
- **Very long lines:** the same trouble, with other numbers.

| One line of | iced, coloured, per key | gpui, per key |
| --- | --- | --- |
| 10 kB | 9 | 2.6 |
| 50 kB | 51 | 12 |
| 200 kB | | 51 |
| 1 MB | first frame 7,900 (as plain text 30 per key) | 355 |

Lines of over 10,000 characters are not coloured. Searching for "order" in the 1 MB line
holds everything up for 20 s for each letter typed (iced: 33 s once).

**In both, the cursor drifts away from the text** on such lines: here by one character at
10 kB and over twenty at 50 kB, and at the end of the 1 MB line no text is drawn at all. With
iced-code-editor, text is gone at the end of 200 kB. Rebase must not let anyone edit such
lines like this, whichever editor it has.

### Its own problems

- **No Vue.** With tree-sitter, the HTML grammar stands in for it here (`look::languages`):
  tags, attributes, scripts and styles are coloured, `{{ }}` and code in attributes are not,
  and TypeScript in a script has not been tried. The other way of colouring (the `syntect`
  feature) knows Vue, but parses a file of up to 64 kB again for each key: 94 ms in the Vue
  file above.
- **No colours for logs** with tree-sitter.
- The documentation promises "large text up to about 50K lines" and "simple code editing",
  the README "200K lines". 388,773 lines worked.
- It changes quickly: gpui comes as a weekly copy of Zed's, and needs the newest Rust.
- 861 packages instead of 460, and 97 MB instead of 23 MB for this program, with 35 languages
  and gpui's test support. `tree-sitter-graphql` names no licence; it can be left out.

### Not tried

Language servers, input methods, the clipboard between programs, wrapping very long lines,
a laptop's GPU, and macOS and Windows.
