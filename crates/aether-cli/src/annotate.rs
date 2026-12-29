//! `aether annotate`: writes `WebMCP` attributes into built pages, as a patch or in place.

use crate::store;
use aether_core::contract::{Built, build};
use aether_core::webmcp::{Candidate, annotate, candidates};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Lines of context around a change in the patch.
const CONTEXT: usize = 3;

/// A built page.
pub struct Source {
    /// Path from the site root, with `/` on every system.
    pub name: String,
    pub path: PathBuf,
    pub html: String,
}

/// Reads one page, or every `.html` page of a folder and its subfolders, in path order.
pub fn sources(root: &Path) -> Result<Vec<Source>, String> {
    let mut files = Vec::new();
    if root.is_dir() {
        walk(root, &mut files)?;
    } else {
        files.push(root.to_owned());
    }
    let mut out = Vec::new();
    for path in files {
        let inside = path.strip_prefix(root).unwrap_or(&path);
        let inside = if inside.as_os_str().is_empty() {
            Path::new(path.file_name().unwrap_or_default())
        } else {
            inside
        };
        let name = inside
            .components()
            .map(|c| c.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        let bytes =
            std::fs::read(&path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
        // Guessing the encoding would damage the file when it is written back.
        let html =
            String::from_utf8(bytes).map_err(|_| format!("{} is not UTF-8", path.display()))?;
        out.push(Source { name, path, html });
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    if out.is_empty() {
        return Err(format!("no .html files in {}", root.display()));
    }
    Ok(out)
}

fn walk(dir: &Path, files: &mut Vec<PathBuf>) -> Result<(), String> {
    let fail = |e: std::io::Error| format!("cannot read {}: {e}", dir.display());
    for entry in std::fs::read_dir(dir).map_err(fail)? {
        let entry = entry.map_err(fail)?;
        let path = entry.path();
        // `file_type` does not follow links, so a link to a parent folder cannot cause a loop.
        let kind = entry.file_type().map_err(fail)?;
        let html = path
            .extension()
            .is_some_and(|x| x.eq_ignore_ascii_case("html") || x.eq_ignore_ascii_case("htm"));
        if kind.is_dir() {
            walk(&path, files)?;
        } else if kind.is_file() && html {
            files.push(path);
        }
    }
    Ok(())
}

/// Compiles every page and combines the result.
pub fn compile(version: &str, sources: &[Source]) -> (Vec<(String, Vec<Candidate>)>, Built) {
    let pages: Vec<(String, Vec<Candidate>)> = sources
        .iter()
        .map(|s| (s.name.clone(), candidates(&s.html)))
        .collect();
    let built = build(version, &pages);
    (pages, built)
}

/// Annotated pages that differ from their source.
pub struct Annotated<'a> {
    pub source: &'a Source,
    pub html: String,
}

pub fn run(sources: &[Source]) -> (Vec<Annotated<'_>>, String) {
    let (pages, built) = compile("1.0.0", sources);
    let mut out = Vec::new();
    let (mut forms, mut others) = (0, 0);
    for ((source, (_, found)), names) in sources.iter().zip(&pages).zip(&built.names) {
        forms += found.iter().filter(|c| c.is_form).count();
        others += found.iter().filter(|c| !c.is_form).count();
        let html = annotate(&source.html, found, names);
        if html != source.html {
            out.push(Annotated { source, html });
        }
    }
    let note = format!(
        "{forms} forms on {} pages, {} pages changed. {others} tools are buttons outside a form, which \
         WebMCP attributes cannot describe.",
        sources.len(),
        out.len()
    );
    (out, note)
}

/// Writes the pages back, or into another folder.
pub fn write(pages: &[Annotated<'_>], out: Option<&Path>) -> Result<(), String> {
    for p in pages {
        let path = out.map_or_else(|| p.source.path.clone(), |dir| dir.join(&p.source.name));
        store::write_text(&path, &p.html)?;
    }
    Ok(())
}

/// A unified diff for `git apply` or `patch -p1`. Annotations never add or remove a line, so both sides
/// have the same line numbers.
pub fn patch(name: &str, old: &str, new: &str) -> String {
    let (a, b): (Vec<&str>, Vec<&str>) = (
        old.split_inclusive('\n').collect(),
        new.split_inclusive('\n').collect(),
    );
    let changed: Vec<usize> = (0..a.len()).filter(|&i| a.get(i) != b.get(i)).collect();
    // A tab ends a name with spaces in it.
    let end = if name.contains(' ') { "\t" } else { "" };
    let mut out = format!("--- a/{name}{end}\n+++ b/{name}{end}\n");
    let mut line = |sign: char, text: &str| {
        out.push(sign);
        out.push_str(text);
        if !text.ends_with('\n') {
            out.push_str("\n\\ No newline at end of file\n");
        }
    };
    let mut hunks: Vec<(usize, usize)> = Vec::new();
    for i in changed {
        let (from, to) = (i.saturating_sub(CONTEXT), (i + CONTEXT + 1).min(a.len()));
        match hunks.last_mut() {
            Some(last) if from <= last.1 => last.1 = to,
            _ => hunks.push((from, to)),
        }
    }
    for (from, to) in hunks {
        let mut head = String::new();
        let _ = write!(head, "@ -{0},{1} +{0},{1} @@", from + 1, to - from);
        line('@', &format!("{head}\n"));
        let mut i = from;
        while i < to {
            if a[i] == b[i] {
                line(' ', a[i]);
                i += 1;
                continue;
            }
            // Neighbouring changes are listed old lines first, as every diff tool does.
            let run = (i..to).take_while(|&k| a[k] != b[k]).count();
            a[i..i + run].iter().for_each(|t| line('-', t));
            b[i..i + run].iter().for_each(|t| line('+', t));
            i += run;
        }
    }
    out
}
