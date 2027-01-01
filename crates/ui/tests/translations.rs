//! Every text on screen can be translated.

#![allow(clippy::unwrap_used, reason = "helpers of a test may panic")]

use std::fs;
use std::path::{Path, PathBuf};

fn pages() -> Vec<(PathBuf, String)> {
    let mut folders = vec![Path::new(env!("CARGO_MANIFEST_DIR")).join("ui")];
    let mut pages = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in fs::read_dir(folder).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                folders.push(path);
            } else {
                let text = fs::read_to_string(&path).unwrap();
                pages.push((path, text));
            }
        }
    }
    assert!(pages.len() > 15);
    pages
}

/// The texts between quotes, each with what stands before it in its line.
fn quoted(line: &str) -> impl Iterator<Item = (&str, &str)> {
    let mut start = 0;
    std::iter::from_fn(move || {
        let open = start + line[start..].find('"')?;
        let close = open + 1 + line[open + 1..].find('"')?;
        start = close + 1;
        Some((&line[..open], &line[open + 1..close]))
    })
}

/// Without `\{...}`.
fn words(text: &str) -> String {
    let mut parts = text.split("\\{");
    let first = parts.next().unwrap_or_default().to_owned();
    parts.fold(first, |words, part| {
        words + part.split_once('}').map_or("", |(_, rest)| rest)
    })
}

#[test]
fn no_text_is_written_directly_into_a_page() {
    for (path, text) in pages() {
        for line in text.lines().map(str::trim) {
            if ["import", "}", "//"]
                .iter()
                .any(|start| line.starts_with(start))
                || line.contains("<string> font")
            {
                continue;
            }
            for (before, text) in quoted(line) {
                // The second is a file, and the third a drawing.
                let translated = before.contains("@tr(")
                    || before.ends_with("@image-url(")
                    || before.ends_with("commands: ");
                let letters = words(text).chars().filter(|c| c.is_alphabetic()).count();
                assert!(
                    translated || letters < 2 || ["OpenFlashback", "Open"].contains(&text),
                    "{}: use @tr for {text:?}",
                    path.display()
                );
            }
        }
    }
}

#[test]
fn the_template_for_translators_is_complete() {
    let template = Path::new(env!("CARGO_MANIFEST_DIR")).join("lang/flashback-ui.pot");
    // Long texts continue on the next line.
    let template = fs::read_to_string(template)
        .unwrap()
        .replace("\r\n", "\n")
        .replace("\"\n\"", "");
    for (path, text) in pages() {
        for (_, text) in text
            .lines()
            .flat_map(quoted)
            .filter(|(before, _)| before.ends_with("@tr("))
        {
            assert!(
                template.contains(&format!("msgid \"{text}\"")),
                "{}: {text:?} is new; run scripts/texts.ps1",
                path.display()
            );
        }
    }
}
