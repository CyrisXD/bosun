//! Reading git's own output: `status --porcelain=v2 -z`, unified diffs, and `--numstat -z`.
//! Pure functions over text, tested on fixed samples.

use bosun_proto::{GitDiffFile, GitDiffLine, GitFile, GitHunk};

/// What `git status --porcelain=v2 -z --branch` says.
#[derive(Debug, Default, PartialEq)]
pub struct Status {
    pub branch: String,
    pub upstream: Option<String>,
    pub ahead: u32,
    pub behind: u32,
    pub files: Vec<GitFile>,
}

fn letter(c: char) -> String {
    if c == '.' { String::new() } else { c.to_string() }
}

pub fn parse_status(text: &str) -> Status {
    let mut out = Status::default();
    let mut records = text.split('\0');
    while let Some(rec) = records.next() {
        if let Some(h) = rec.strip_prefix("# ") {
            if let Some(b) = h.strip_prefix("branch.head ") {
                out.branch = if b == "(detached)" { String::new() } else { b.to_string() };
            } else if let Some(u) = h.strip_prefix("branch.upstream ") {
                out.upstream = Some(u.to_string());
            } else if let Some(ab) = h.strip_prefix("branch.ab ") {
                let mut n = ab.split(' ').map(|p| p[1..].parse::<u32>().unwrap_or(0));
                out.ahead = n.next().unwrap_or(0);
                out.behind = n.next().unwrap_or(0);
            }
            continue;
        }
        let (kind, rest) = match rec.split_once(' ') {
            Some(p) => p,
            None => continue,
        };
        match kind {
            // 1 XY sub mH mI mW hH hI path
            "1" => {
                let mut f = rest.splitn(8, ' ');
                let xy: Vec<char> = f.next().unwrap_or("..").chars().collect();
                let Some(path) = f.nth(6) else { continue };
                out.files.push(GitFile {
                    path: path.to_string(),
                    orig_path: None,
                    staged: letter(xy[0]),
                    unstaged: letter(*xy.get(1).unwrap_or(&'.')),
                    conflicted: false,
                });
            }
            // 2 XY sub mH mI mW hH hI Xscore path NUL origPath
            "2" => {
                let mut f = rest.splitn(9, ' ');
                let xy: Vec<char> = f.next().unwrap_or("..").chars().collect();
                let Some(path) = f.nth(7) else { continue };
                let orig = records.next().map(str::to_string);
                out.files.push(GitFile {
                    path: path.to_string(),
                    orig_path: orig,
                    staged: letter(xy[0]),
                    unstaged: letter(*xy.get(1).unwrap_or(&'.')),
                    conflicted: false,
                });
            }
            // u XY sub m1 m2 m3 mW h1 h2 h3 path
            "u" => {
                let mut f = rest.splitn(10, ' ');
                let xy: Vec<char> = f.next().unwrap_or("UU").chars().collect();
                let Some(path) = f.nth(8) else { continue };
                out.files.push(GitFile {
                    path: path.to_string(),
                    orig_path: None,
                    staged: letter(xy[0]),
                    unstaged: letter(*xy.get(1).unwrap_or(&'U')),
                    conflicted: true,
                });
            }
            "?" => out.files.push(GitFile {
                path: rest.to_string(),
                orig_path: None,
                staged: String::new(),
                unstaged: "?".into(),
                conflicted: false,
            }),
            _ => {}
        }
    }
    out
}

/// Undo git's C-style quoting of a path (`"caf\303\251 \"x\".txt"`). Plain paths pass through.
pub fn unquote(path: &str) -> String {
    let Some(inner) = path.strip_prefix('"').and_then(|p| p.strip_suffix('"')) else {
        return path.to_string();
    };
    let mut bytes = vec![];
    let mut it = inner.bytes().peekable();
    while let Some(b) = it.next() {
        if b != b'\\' {
            bytes.push(b);
            continue;
        }
        match it.next() {
            Some(b'n') => bytes.push(b'\n'),
            Some(b't') => bytes.push(b'\t'),
            Some(b'r') => bytes.push(b'\r'),
            Some(d @ b'0'..=b'7') => {
                let mut v = (d - b'0') as u32;
                for _ in 0..2 {
                    match it.peek() {
                        Some(n @ b'0'..=b'7') => {
                            v = v * 8 + (*n - b'0') as u32;
                            it.next();
                        }
                        _ => break,
                    }
                }
                bytes.push(v as u8);
            }
            Some(other) => bytes.push(other),
            None => {}
        }
    }
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The path from a `--- a/x` or `+++ b/x` line. `None` for `/dev/null`.
fn side_path(rest: &str) -> Option<String> {
    // Git ends a name that has spaces with a tab.
    let p = unquote(rest.strip_suffix('\t').unwrap_or(rest));
    if p == "/dev/null" {
        return None;
    }
    Some(p.strip_prefix("a/").or_else(|| p.strip_prefix("b/")).unwrap_or(&p).to_string())
}

/// The path from `diff --git a/P b/P` when both sides are the same name (all that is left when
/// there are no `---`/`+++` lines and no rename lines).
fn header_path(rest: &str) -> String {
    if let Some(inner) = rest.strip_prefix('"') {
        // "a/x" "b/x": take the first quoted name.
        let end = inner.find("\" ").map(|i| i + 2).unwrap_or(rest.len());
        let p = unquote(&rest[..end]);
        return p.strip_prefix("a/").unwrap_or(&p).to_string();
    }
    let half = rest.len().saturating_sub(1) / 2;
    rest.get(..half).and_then(|a| a.strip_prefix("a/")).unwrap_or(rest).to_string()
}

fn hunk_start(line: &str) -> Option<(u32, u32, String)> {
    // @@ -12,7 +12,9 @@ fn name()
    let rest = line.strip_prefix("@@ -")?;
    let (ranges, header) = rest.split_once(" @@")?;
    let (old, new) = ranges.split_once(" +")?;
    let first = |r: &str| r.split(',').next().and_then(|n| n.parse::<u32>().ok());
    Some((first(old)?, first(new)?, header.trim().to_string()))
}

/// Parse `git diff` / `git show` patch text. Stops after `max_lines` diff lines and says so.
pub fn parse_diff(text: &str, max_lines: usize) -> (Vec<GitDiffFile>, bool) {
    let mut files: Vec<GitDiffFile> = vec![];
    let (mut old_no, mut new_no) = (0u32, 0u32);
    let mut in_hunk = false;
    let mut taken = 0usize;
    for line in text.split('\n') {
        if let Some(rest) = line.strip_prefix("diff --git ") {
            files.push(GitDiffFile {
                path: header_path(rest),
                old_path: None,
                status: "M".into(),
                binary: false,
                insertions: 0,
                deletions: 0,
                hunks: vec![],
            });
            in_hunk = false;
            continue;
        }
        let Some(file) = files.last_mut() else { continue };
        if !in_hunk {
            if line.starts_with("new file mode") {
                file.status = "A".into();
            } else if line.starts_with("deleted file mode") {
                file.status = "D".into();
            } else if let Some(from) = line.strip_prefix("rename from ") {
                file.status = "R".into();
                file.old_path = Some(unquote(from));
            } else if let Some(to) = line.strip_prefix("rename to ") {
                file.path = unquote(to);
            } else if line.starts_with("Binary files ") || line == "GIT binary patch" {
                file.binary = true;
            } else if let Some(rest) = line.strip_prefix("--- ")
                && file.status == "D"
                && let Some(p) = side_path(rest)
            {
                file.path = p;
            } else if let Some(rest) = line.strip_prefix("+++ ")
                && let Some(p) = side_path(rest)
            {
                file.path = p;
            }
        }
        if let Some((old, new, header)) = hunk_start(line) {
            file.hunks.push(GitHunk { header, old_start: old, new_start: new, lines: vec![] });
            (old_no, new_no) = (old, new);
            in_hunk = true;
            continue;
        }
        if !in_hunk {
            continue;
        }
        let Some(hunk) = file.hunks.last_mut() else { continue };
        let (kind, body) = match line.chars().next() {
            Some('+') => ("+", &line[1..]),
            Some('-') => ("-", &line[1..]),
            Some(' ') => (" ", &line[1..]),
            // "\ No newline at end of file", or the blank line after the last hunk.
            _ => continue,
        };
        if taken >= max_lines {
            return (files, true);
        }
        taken += 1;
        let (old, new) = match kind {
            "+" => {
                file.insertions += 1;
                new_no += 1;
                (None, Some(new_no - 1))
            }
            "-" => {
                file.deletions += 1;
                old_no += 1;
                (Some(old_no - 1), None)
            }
            _ => {
                old_no += 1;
                new_no += 1;
                (Some(old_no - 1), Some(new_no - 1))
            }
        };
        hunk.lines.push(GitDiffLine {
            kind: kind.into(),
            text: body.trim_end_matches('\r').to_string(),
            old,
            new,
        });
    }
    (files, false)
}

/// Parse `--numstat -z` joined with `--name-status -z` output for the same diff: the counts and
/// the status letter of every file, renames included. No hunks.
pub fn parse_stats(numstat: &str, name_status: &str) -> Vec<GitDiffFile> {
    // name-status: "M\0path\0" or "R100\0old\0new\0"
    let mut letters = std::collections::HashMap::new();
    let mut ns = name_status.split('\0');
    while let Some(code) = ns.next() {
        if code.is_empty() {
            continue;
        }
        let first = code.chars().next().unwrap_or('M');
        if matches!(first, 'R' | 'C') {
            ns.next();
        }
        if let Some(path) = ns.next() {
            letters.insert(path.to_string(), if first == 'C' { 'A' } else { first });
        }
    }
    // numstat: "3\t1\tpath\0" or "3\t1\t\0old\0new\0"; "-\t-\t" for binary.
    let mut files = vec![];
    let mut it = numstat.split('\0');
    while let Some(rec) = it.next() {
        let mut f = rec.splitn(3, '\t');
        let (Some(ins), Some(del), Some(path)) = (f.next(), f.next(), f.next()) else { continue };
        let (path, old_path) = if path.is_empty() {
            let old = it.next().unwrap_or("").to_string();
            (it.next().unwrap_or("").to_string(), Some(old))
        } else {
            (path.to_string(), None)
        };
        let status = letters.get(&path).copied().unwrap_or('M').to_string();
        files.push(GitDiffFile {
            binary: ins == "-",
            insertions: ins.parse().unwrap_or(0),
            deletions: del.parse().unwrap_or(0),
            old_path: old_path.filter(|_| status == "R"),
            status,
            path,
            hunks: vec![],
        });
    }
    files
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn status_reads_branch_changes_renames_conflicts_and_odd_names() {
        let text = [
            "# branch.oid 1234",
            "# branch.head main",
            "# branch.upstream origin/main",
            "# branch.ab +2 -1",
            "1 .M N... 100644 100644 100644 aaa bbb src/lib.rs",
            "1 A. N... 000000 100644 100644 000 ccc my notes.txt",
            "1 MM N... 100644 100644 100644 aaa bbb both.rs",
            "1 D. N... 100644 000000 000000 aaa 000 gone.rs",
            "2 R. N... 100644 100644 100644 aaa aaa R100 docs/new name.md",
            "docs/old name.md",
            "u UU N... 100644 100644 100644 100644 a b c clash.rs",
            "? café/naïve file.txt",
            "? tab\there.txt",
            "! ignored.log",
            "",
        ]
        .join("\0");
        let s = parse_status(&text);
        assert_eq!(
            (s.branch.as_str(), s.upstream.as_deref(), s.ahead, s.behind),
            ("main", Some("origin/main"), 2, 1)
        );
        let got: Vec<(&str, &str, &str, bool)> = s
            .files
            .iter()
            .map(|f| (f.path.as_str(), f.staged.as_str(), f.unstaged.as_str(), f.conflicted))
            .collect();
        assert_eq!(
            got,
            [
                ("src/lib.rs", "", "M", false),
                ("my notes.txt", "A", "", false),
                ("both.rs", "M", "M", false),
                ("gone.rs", "D", "", false),
                ("docs/new name.md", "R", "", false),
                ("clash.rs", "U", "U", true),
                ("café/naïve file.txt", "", "?", false),
                ("tab\there.txt", "", "?", false),
            ]
        );
        assert_eq!(s.files[4].orig_path.as_deref(), Some("docs/old name.md"));

        let detached = parse_status("# branch.oid 1\0# branch.head (detached)\0");
        assert_eq!((detached.branch.as_str(), detached.upstream), ("", None));
    }

    #[test]
    fn quoted_paths_are_unquoted() {
        assert_eq!(unquote("plain/path.rs"), "plain/path.rs");
        assert_eq!(unquote(r#""caf\303\251 \"x\".txt""#), "café \"x\".txt");
        assert_eq!(unquote(r#""tab\there""#), "tab\there");
    }

    const PATCH: &str = "\
diff --git a/src/app.rs b/src/app.rs
index 1111111..2222222 100644
--- a/src/app.rs
+++ b/src/app.rs
@@ -1,4 +1,5 @@ fn main() {
 fn main() {
-    old();
+    new();
+    more();
 }
 // end
@@ -20,2 +21,2 @@
 keep
-last
\\ No newline at end of file
+last line
diff --git a/my notes.txt b/my notes.txt
new file mode 100644
index 0000000..3333333
--- /dev/null
+++ b/my notes.txt\t
@@ -0,0 +1,2 @@
+one
+two
diff --git a/gone.rs b/gone.rs
deleted file mode 100644
index 4444444..0000000
--- a/gone.rs
+++ /dev/null
@@ -1 +0,0 @@
-bye
diff --git a/docs/old name.md b/docs/new name.md
similarity index 90%
rename from docs/old name.md
rename to docs/new name.md
index 5555555..6666666 100644
--- a/docs/old name.md\t
+++ b/docs/new name.md\t
@@ -1 +1 @@
-title
+Title
diff --git a/logo.png b/logo.png
index 7777777..8888888 100644
Binary files a/logo.png and b/logo.png differ
diff --git \"a/caf\\303\\251.txt\" \"b/caf\\303\\251.txt\"
new file mode 100644
index 0000000..9999999
--- /dev/null
+++ \"b/caf\\303\\251.txt\"
@@ -0,0 +1 @@
+ol\u{e9}
diff --git a/empty file.txt b/empty file.txt
new file mode 100644
index 0000000..e69de29
";

    #[test]
    fn diffs_are_read_with_renames_binary_files_and_odd_names() {
        let (files, cut) = parse_diff(PATCH, 10_000);
        assert!(!cut);
        let got: Vec<(&str, &str, bool, u32, u32)> = files
            .iter()
            .map(|f| (f.path.as_str(), f.status.as_str(), f.binary, f.insertions, f.deletions))
            .collect();
        assert_eq!(
            got,
            [
                ("src/app.rs", "M", false, 3, 2),
                ("my notes.txt", "A", false, 2, 0),
                ("gone.rs", "D", false, 0, 1),
                ("docs/new name.md", "R", false, 1, 1),
                ("logo.png", "M", true, 0, 0),
                ("café.txt", "A", false, 1, 0),
                ("empty file.txt", "A", false, 0, 0),
            ]
        );
        assert_eq!(files[3].old_path.as_deref(), Some("docs/old name.md"));

        // Hunks carry line numbers for both sides.
        let app = &files[0];
        assert_eq!(app.hunks.len(), 2);
        assert_eq!(
            (app.hunks[0].header.as_str(), app.hunks[0].old_start, app.hunks[0].new_start),
            ("fn main() {", 1, 1)
        );
        let lines: Vec<(&str, Option<u32>, Option<u32>, &str)> =
            app.hunks[0].lines.iter().map(|l| (l.kind.as_str(), l.old, l.new, l.text.as_str())).collect();
        assert_eq!(
            lines,
            [
                (" ", Some(1), Some(1), "fn main() {"),
                ("-", Some(2), None, "    old();"),
                ("+", None, Some(2), "    new();"),
                ("+", None, Some(3), "    more();"),
                (" ", Some(3), Some(4), "}"),
                (" ", Some(4), Some(5), "// end"),
            ]
        );
        // The "no newline" marker is not a line.
        assert_eq!(app.hunks[1].lines.len(), 3);
        assert_eq!((app.hunks[1].lines[2].new, app.hunks[1].lines[2].text.as_str()), (Some(22), "last line"));

        // A very large diff is cut and says so.
        let (cut_files, cut) = parse_diff(PATCH, 4);
        assert!(cut);
        assert_eq!(cut_files[0].hunks[0].lines.len(), 4);
    }

    #[test]
    fn numstat_and_name_status_are_joined() {
        let numstat = "3\t2\tsrc/app.rs\x001\t1\t\0docs/old name.md\0docs/new name.md\0-\t-\tlogo.png\x002\t0\tmy notes.txt\0";
        let names = "M\0src/app.rs\0R090\0docs/old name.md\0docs/new name.md\0M\0logo.png\0A\0my notes.txt\0";
        let files = parse_stats(numstat, names);
        let got: Vec<(&str, &str, bool, u32, u32)> = files
            .iter()
            .map(|f| (f.path.as_str(), f.status.as_str(), f.binary, f.insertions, f.deletions))
            .collect();
        assert_eq!(
            got,
            [
                ("src/app.rs", "M", false, 3, 2),
                ("docs/new name.md", "R", false, 1, 1),
                ("logo.png", "M", true, 0, 0),
                ("my notes.txt", "A", false, 2, 0),
            ]
        );
        assert_eq!(files[1].old_path.as_deref(), Some("docs/old name.md"));
    }
}
