//! What to open, and made-up files of the sizes and shapes that are hard on an editor.

use std::fmt::Write;
use std::path::Path;

/// The name iced-code-editor finds a syntax by: the file's extension, or its whole name.
pub fn syntax(path: &Path) -> String {
    path.extension().or(path.file_name()).map(|s| s.to_string_lossy().to_lowercase()).unwrap_or_default()
}

/// The largest text file Rebase opens (MAX_TEXT_BYTES in src/services/fileService.ts).
const LARGEST: usize = 25 << 20;

pub fn make(folder: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(folder)?;
    for (name, text) in [
        ("large.php", php(2_430_000)),
        ("large.log", log(LARGEST)),
        ("one-line.json", one_line(1 << 20)),
        ("huge.php", php(97_000_000)),
        ("huge-line.json", one_line(32_000_000)),
        ("mixed-ends.txt", "one\r\ntwo\nthree\r\nfour\n\n".into()),
    ] {
        std::fs::write(folder.join(name), &text)?;
        println!("{name}: {} bytes, {} lines", text.len(), text.lines().count());
    }
    Ok(())
}

fn php(bytes: usize) -> String {
    let mut out = String::from("<?php\n\nnamespace App\\Services;\n\nclass Orders\n{\n");
    for i in 0.. {
        if out.len() >= bytes {
            break;
        }
        for j in 0..100 {
            let n = i * 100 + j;
            write!(
                out,
                "    /**\n     * Totals order {n}.\n     */\n    public function total{n}(Order $order, int $rate = {n}): ?float\n    {{\n        \
                 if ($order->lines()->where('kind', \"tax-{{$rate}}\")->exists()) {{\n            return array_sum([1.5, $rate, {n}]); // with tax\n        \
                 }}\n\n        return null;\n    }}\n\n"
            )
            .expect("writing to a String");
        }
    }
    out + "}\n"
}

fn log(bytes: usize) -> String {
    let mut out = String::with_capacity(bytes + 100);
    for i in 0.. {
        if out.len() >= bytes - 100 {
            break;
        }
        writeln!(out, "2026-12-12T07:{:02}:{:02}Z INFO request {i} GET /api/orders/{i} 200", i / 60 % 60, i % 60).expect("writing to a String");
    }
    out
}

fn one_line(bytes: usize) -> String {
    let mut out = String::from("[");
    for i in 0.. {
        if out.len() >= bytes {
            break;
        }
        write!(out, "{{\"id\":{i},\"name\":\"order {i}\",\"paid\":true}},").expect("writing to a String");
    }
    out + "null]"
}
