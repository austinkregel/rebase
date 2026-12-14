//! What has to be known about Markdown beside iced's own reading of it: the HTML that people
//! write into it, which iced leaves out with all that is in it, and where links lead.

use pulldown_cmark::{Event, Options, Parser};

use crate::paths;

/// The text with its HTML as Markdown, as far as there is a way to say it. What other tags are
/// around stays, and the tags go.
pub fn without_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    let mut state = State::default();
    // Lines of HTML that belong together come one by one.
    for (event, place) in Parser::new_ext(text, Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS).into_offset_iter() {
        let is_block = matches!(event, Event::Html(_));
        if !is_block && !matches!(event, Event::InlineHtml(_)) || place.start < at {
            continue;
        }
        out.push_str(&text[at..place.start]);
        for line in text[place.clone()].split_inclusive('\n') {
            // Further in than this, Markdown takes it for code.
            state.convert(if is_block { line.trim_start_matches([' ', '\t']) } else { line }, is_block, &mut out);
        }
        at = place.end;
    }
    out.push_str(&text[at..]);
    out
}

#[derive(Default)]
struct State {
    /// What the links that are open lead to.
    links: Vec<String>,
    /// Text that isn't to be read ends with this.
    until: Option<&'static str>,
}

impl State {
    fn convert(&mut self, html: &str, is_block: bool, out: &mut String) {
        let mut rest = html;
        while !rest.is_empty() {
            if let Some(end) = self.until {
                let Some(at) = rest.to_ascii_lowercase().find(end) else { return };
                rest = &rest[at + end.len()..];
                self.until = None;
                continue;
            }
            let Some(start) = rest.find('<') else {
                out.push_str(rest);
                return;
            };
            out.push_str(&rest[..start]);
            rest = &rest[start..];
            if rest.starts_with("<!--") {
                self.until = Some("-->");
                continue;
            }
            // A tag can go on in the next line. Then it isn't worth much here.
            let end = rest.find('>').map_or(rest.len(), |at| at + 1);
            self.tag(&rest[1..end], is_block, out);
            rest = &rest[end..];
        }
    }

    fn tag(&mut self, tag: &str, is_block: bool, out: &mut String) {
        let inner = tag.trim_end_matches('>').trim_end_matches('/');
        let (is_end, inner) = inner.strip_prefix('/').map_or((false, inner), |inner| (true, inner));
        let name = inner.split(|letter: char| !letter.is_ascii_alphanumeric()).next().unwrap_or_default().to_ascii_lowercase();
        match (name.as_str(), is_end) {
            ("script", false) => self.until = Some("</script>"),
            ("style", false) => self.until = Some("</style>"),
            ("img", _) => {
                let alt = value(inner, "alt").unwrap_or_default();
                let source = value(inner, "src").unwrap_or_default();
                out.push_str(&format!("![{}](<{source}>)", if alt.is_empty() { paths::name(source) } else { alt }));
            }
            ("a", false) => {
                self.links.push(value(inner, "href").unwrap_or_default().to_owned());
                if self.links.last().is_some_and(|link| !link.is_empty()) {
                    out.push('[');
                }
            }
            ("a", true) => {
                if let Some(link) = self.links.pop().filter(|link| !link.is_empty()) {
                    out.push_str(&format!("](<{link}>)"));
                }
            }
            ("b" | "strong", _) => out.push_str("**"),
            ("i" | "em", _) => out.push('*'),
            ("s" | "del", _) => out.push_str("~~"),
            ("code" | "kbd" | "samp", _) => out.push('`'),
            ("br", _) => out.push_str(if is_block { "\\\n" } else { " " }),
            ("hr", _) => out.push_str("\n\n---\n\n"),
            ("li", false) => out.push_str("\n- "),
            ("td" | "th", true) => out.push_str("  "),
            ("h1" | "h2" | "h3" | "h4" | "h5" | "h6", false) => {
                out.push_str("\n\n");
                out.push_str(&"#".repeat(name[1..].parse().expect("a digit")));
                out.push(' ');
            }
            ("summary", _) => out.push_str(if is_end { "**\n\n" } else { "\n\n**" }),
            _ if is_block => out.push_str("\n\n"),
            _ => {}
        }
    }
}

/// What an attribute of a tag is set to.
fn value<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
    let lower = tag.to_ascii_lowercase();
    let at = lower.match_indices(name).map(|(at, _)| at).find(|at| {
        lower[..*at].ends_with(|before: char| before.is_whitespace()) && lower[at + name.len()..].trim_start().starts_with('=')
    })?;
    let rest = tag[at + name.len()..].trim_start().strip_prefix('=')?.trim_start();
    match rest.chars().next()? {
        quote @ ('"' | '\'') => rest[1..].split(quote).next(),
        _ => rest.split(char::is_whitespace).next(),
    }
}

/// The name that a link within the file calls a heading by, as GitHub makes it.
pub fn anchor(heading: &str) -> String {
    let kept = heading.trim().chars().filter(|letter| letter.is_alphanumeric() || [' ', '-', '_'].contains(letter));
    kept.map(|letter| if letter == ' ' { '-' } else { letter }).collect::<String>().to_lowercase()
}

/// Where a link leads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    /// A heading of the same file.
    Heading(String),
    /// A file on the same machine.
    File(String),
    /// Somewhere else, in another program.
    Elsewhere(String),
}

pub fn target(link: &str, file: &str) -> Target {
    if let Some(heading) = link.strip_prefix('#') {
        return Target::Heading(decoded(heading).to_lowercase());
    }
    let scheme = link.split_once(':').map(|(scheme, _)| scheme);
    if link.starts_with("//") || scheme.is_some_and(|it| it.len() > 1 && it.chars().all(|letter| letter.is_ascii_alphanumeric() || "+-.".contains(letter))) {
        return Target::Elsewhere(link.to_owned());
    }
    let path = decoded(link.split(['#', '?']).next().unwrap_or_default());
    let folder = paths::parent(file).unwrap_or(file);
    let mut at = if path.starts_with('/') { paths::start(if file.starts_with('/') { "" } else { "windows" }).to_owned() } else { folder.to_owned() };
    for name in path.split('/') {
        match name {
            "" | "." => {}
            ".." => at = paths::parent(&at).unwrap_or(&at).to_owned(),
            name => at = paths::join(&at, name),
        }
    }
    Target::File(at)
}

/// Without the `%20`s of addresses.
fn decoded(link: &str) -> String {
    let bytes = link.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut at = 0;
    while at < bytes.len() {
        let code = (bytes[at] == b'%').then(|| link.get(at + 1..at + 3)).flatten().and_then(|code| u8::from_str_radix(code, 16).ok());
        out.push(code.unwrap_or(bytes[at]));
        at += if code.is_some() { 3 } else { 1 };
    }
    String::from_utf8(out).unwrap_or_else(|_| link.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What is left once Markdown has been read: its words, and what else there is.
    fn read(text: &str) -> String {
        use pulldown_cmark::Tag;
        let mut out = String::new();
        for event in Parser::new(&without_html(text)) {
            match event {
                Event::Text(text) => out += &text,
                Event::Code(code) => out += &format!("`{code}`"),
                Event::Start(Tag::Heading { level, .. }) => out += &format!("<{level}>"),
                Event::Start(Tag::Image { dest_url, .. }) => out += &format!("<image {dest_url}>"),
                Event::Start(Tag::Link { dest_url, .. }) => out += &format!("<link {dest_url}>"),
                Event::Start(Tag::Strong) => out += "<strong>",
                Event::Start(Tag::Item) => out += "<item>",
                Event::Start(Tag::CodeBlock(_)) => out += "<code>",
                Event::HardBreak => out += "<break>",
                Event::Html(html) | Event::InlineHtml(html) => panic!("{html} is left"),
                _ => {}
            }
        }
        out
    }

    #[test]
    fn html_is_read_as_far_as_it_goes() {
        let head = "<div align=\"center\">\n  <h1>Rebase</h1>\n  <a href=\"https://a.b/c\">\n    <img src=\"logo.png\" alt=\"The logo\" width=100>\n  </a>\n      <p>An <b>editor</b></p>\n</div>\n\nMore";
        let says = read(head);
        for part in ["<H1>Rebase", "<link https://a.b/c>", "<image logo.png>The logo", "An <strong>editor", "More"] {
            assert!(says.to_lowercase().contains(&part.to_lowercase()), "{part} isn't in {says}");
        }
        assert!(!says.contains("<code>"), "{says}");
        assert_eq!(read("Press <kbd>Ctrl</kbd> now"), "Press `Ctrl` now");
        assert_eq!(read("<!-- not\nthis -->\n\nbut this"), "but this");
        assert_eq!(read("<ul>\n<li>one</li>\n<li>two</li>\n</ul>"), "<item>one<item>two");
        assert_eq!(read("<details>\n<summary>More</summary>\n\nHidden\n\n</details>"), "<strong>MoreHidden");
        assert_eq!(read("<p>one<br>two</p>"), "one<break>two");
        assert_eq!(read("<script>\nalert(1)\n</script>\n\ntext"), "text");
    }

    #[test]
    fn what_has_no_html_stays_the_same() {
        for text in ["# a\n\n- b\n- `<c>`\n\n```html\n<div>\n```\n\n| a | b |\n|---|---|\n| 1 | 2 |\n", "1 < 2 and 3 > 2", ""] {
            assert_eq!(without_html(text), text);
        }
    }

    #[test]
    fn links_lead_somewhere() {
        let file = "/srv/app/docs/readme.md";
        for (link, to) in [
            ("#Getting-started", Target::Heading("getting-started".into())),
            ("setup.md", Target::File("/srv/app/docs/setup.md".into())),
            ("./a%20b.md#part", Target::File("/srv/app/docs/a b.md".into())),
            ("../../x/y.rs", Target::File("/srv/x/y.rs".into())),
            ("/etc/hosts", Target::File("/etc/hosts".into())),
            ("https://a.b/c#d", Target::Elsewhere("https://a.b/c#d".into())),
            ("mailto:a@b.c", Target::Elsewhere("mailto:a@b.c".into())),
            ("100%.md", Target::File("/srv/app/docs/100%.md".into())),
        ] {
            assert_eq!(target(link, file), to);
        }
        assert_eq!(target("../b/c.md", "C:\\a\\d.md"), Target::File("C:\\b\\c.md".into()));
        assert_eq!(anchor(" What's new, in `v2`? "), "whats-new-in-v2");
    }
}
