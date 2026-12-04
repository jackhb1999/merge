//! Git access for the Merge side bar.
//!
//! All commands run through the approved `git` program in the project root,
//! which requires the high-risk `process:git` capability and `project.read`.
//! [`Git`] keeps the exact commands it executed so the view can show them.

use openidea_plugin::{Error, Project};

/// Which side of the index a file belongs to in the side bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Section {
    Working,
    Staged,
}

impl Section {
    pub fn key(self) -> &'static str {
        match self {
            Section::Working => "wd",
            Section::Staged => "staged",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        match key {
            "wd" => Some(Section::Working),
            "staged" => Some(Section::Staged),
            _ => None,
        }
    }

    /// The badge shown before the file and its tab.
    pub fn badge(self) -> &'static str {
        match self {
            Section::Working => "M",
            Section::Staged => "S",
        }
    }
}

/// One record of `git status --porcelain=v1 -z`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Current path, relative to the repository root.
    pub path: String,
    /// Source path of a rename/copy.
    pub old_path: Option<String>,
    /// Index status (`X` in the `XY` porcelain pair).
    pub index: char,
    /// Working-tree status (`Y` in the `XY` porcelain pair).
    pub worktree: char,
}

impl Entry {
    /// The file has changes in the index.
    pub fn staged(&self) -> bool {
        self.index != ' ' && self.index != '?'
    }

    /// The file has unstaged changes, or is untracked.
    pub fn working(&self) -> bool {
        self.worktree != ' ' || self.index == '?'
    }

    pub fn untracked(&self) -> bool {
        self.index == '?' && self.worktree == '?'
    }

    /// The whole file was deleted, in the index or in the working tree.
    pub fn deleted(&self) -> bool {
        self.index == 'D' || self.worktree == 'D'
    }
}

/// Parse NUL-separated porcelain v1 records. Renames and copies carry a
/// second field with the old path, and paths may contain spaces or quotes.
pub fn parse_status_porcelain_z(data: &str) -> Vec<Entry> {
    let mut fields = data.split('\0').filter(|field| !field.is_empty());
    let mut entries = Vec::new();

    while let Some(record) = fields.next() {
        let bytes = record.as_bytes();
        if bytes.len() < 4 || bytes[2] != b' ' {
            continue;
        }
        let index = bytes[0] as char;
        let worktree = bytes[1] as char;
        let path = record[3..].to_owned();
        let renamed = matches!(index, 'R' | 'C') || matches!(worktree, 'R' | 'C');
        let old_path = renamed
            .then(|| fields.next().unwrap_or("").to_owned())
            .filter(|p| !p.is_empty());
        entries.push(Entry {
            path,
            old_path,
            index,
            worktree,
        });
    }

    entries
}

/// Kind of a line in a unified diff.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffKind {
    Meta,
    Add,
    Remove,
    Context,
}

/// A line inside a hunk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DiffLine {
    pub kind: DiffKind,
    pub old_no: Option<u32>,
    pub new_no: Option<u32>,
    pub mark: char,
    pub content: String,
}

/// A hunk of a patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    pub lines: Vec<DiffLine>,
}

/// A parsed `git diff` patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Patch {
    /// Lines before the first hunk (`diff --git`, `index`, `---`, `+++`).
    pub meta: Vec<String>,
    pub hunks: Vec<Hunk>,
}

struct HunkBuilder {
    header: String,
    old_start: u32,
    new_start: u32,
    old_no: u32,
    new_no: u32,
    lines: Vec<DiffLine>,
}

fn parse_hunk_start(head: &str) -> (u32, u32) {
    let mut old_start = 1;
    let mut new_start = 1;
    for part in head.split_whitespace() {
        let (sign, value) = match part.as_bytes().first() {
            Some(b'-') => ('-', &part[1..]),
            Some(b'+') => ('+', &part[1..]),
            _ => continue,
        };
        if let Some(start) = value.split(',').next().and_then(|n| n.parse::<u32>().ok()) {
            if sign == '-' {
                old_start = start;
            } else {
                new_start = start;
            }
        }
    }
    (old_start, new_start)
}

/// Parse a `git diff` patch into hunks with old/new line numbers.
pub fn parse_patch(diff: &str) -> Patch {
    let mut meta = Vec::new();
    let mut hunks = Vec::new();
    let mut current: Option<HunkBuilder> = None;

    for raw in diff.lines() {
        let text = raw.strip_suffix('\r').unwrap_or(raw).to_owned();
        if let Some(head) = text.strip_prefix("@@") {
            if let Some(builder) = current.take() {
                hunks.push(Hunk {
                    header: builder.header,
                    old_start: builder.old_start,
                    new_start: builder.new_start,
                    lines: builder.lines,
                });
            }
            let (old_start, new_start) = parse_hunk_start(head);
            current = Some(HunkBuilder {
                header: text.clone(),
                old_start,
                new_start,
                old_no: old_start,
                new_no: new_start,
                lines: Vec::new(),
            });
            continue;
        }

        let Some(builder) = &mut current else {
            meta.push(text);
            continue;
        };

        let first = text.as_bytes().first().copied();
        let (kind, mark, content) = match first {
            Some(b'+') if !text.starts_with("+++") => (DiffKind::Add, '+', text[1..].to_owned()),
            Some(b'-') if !text.starts_with("---") => (DiffKind::Remove, '-', text[1..].to_owned()),
            Some(b' ') => (DiffKind::Context, ' ', text[1..].to_owned()),
            _ => (DiffKind::Meta, '\\', text.clone()),
        };

        let (old_no, new_no) = match kind {
            DiffKind::Add => (None, Some(builder.new_no)),
            DiffKind::Remove => (Some(builder.old_no), None),
            DiffKind::Context => (Some(builder.old_no), Some(builder.new_no)),
            DiffKind::Meta => (None, None),
        };
        match kind {
            DiffKind::Add => builder.new_no += 1,
            DiffKind::Remove => builder.old_no += 1,
            DiffKind::Context => {
                builder.old_no += 1;
                builder.new_no += 1;
            }
            DiffKind::Meta => {}
        }
        builder.lines.push(DiffLine {
            kind,
            old_no,
            new_no,
            mark,
            content,
        });
    }

    if let Some(builder) = current.take() {
        hunks.push(Hunk {
            header: builder.header,
            old_start: builder.old_start,
            new_start: builder.new_start,
            lines: builder.lines,
        });
    }
    Patch { meta, hunks }
}

/// Build a patch containing only `selected` changed lines of one hunk.
///
/// Unselected removals become context lines (they stay in the index) and
/// unselected additions are dropped, which is the same transformation
/// `git add -p` applies. The hunk counts are recomputed so `git apply`
/// accepts the result. `selected` holds indices into `Hunk::lines`; an
/// empty slice means the whole hunk.
pub fn build_partial_patch(patch: &Patch, hunk_index: usize, selected: &[usize]) -> Option<String> {
    let hunk = patch.hunks.get(hunk_index)?;
    let all = selected.is_empty();
    let mut body = String::new();
    let mut old_count = 0_u32;
    let mut new_count = 0_u32;
    let mut staged_any = false;

    for (index, line) in hunk.lines.iter().enumerate() {
        let included = all || selected.contains(&index);
        match line.kind {
            DiffKind::Context => {
                body.push(' ');
                body.push_str(&line.content);
                body.push('\n');
                old_count += 1;
                new_count += 1;
            }
            DiffKind::Add => {
                if included {
                    body.push('+');
                    body.push_str(&line.content);
                    body.push('\n');
                    new_count += 1;
                    staged_any = true;
                }
            }
            DiffKind::Remove => {
                if included {
                    body.push('-');
                    body.push_str(&line.content);
                    body.push('\n');
                    old_count += 1;
                    staged_any = true;
                } else {
                    body.push(' ');
                    body.push_str(&line.content);
                    body.push('\n');
                    old_count += 1;
                    new_count += 1;
                }
            }
            DiffKind::Meta => {}
        }
    }

    if !staged_any {
        return None;
    }
    let header = format!(
        "@@ -{},{} +{},{} @@",
        hunk.old_start, old_count, hunk.new_start, new_count
    );
    let mut out = String::new();
    for line in &patch.meta {
        out.push_str(line);
        out.push('\n');
    }
    out.push_str(&header);
    out.push('\n');
    out.push_str(&body);
    Some(out)
}

/// What to do with a generated hunk patch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PatchAction {
    Stage,
    Unstage,
    Discard,
}

fn describe_command(args: &[&str]) -> String {
    let mut out = String::from("git");
    for arg in args {
        out.push(' ');
        if arg
            .chars()
            .any(|ch| ch.is_whitespace() || ch == '"' || ch == '\'')
        {
            out.push('"');
            for ch in arg.chars() {
                if ch == '"' {
                    out.push('\\');
                }
                out.push(ch);
            }
            out.push('"');
        } else {
            out.push_str(arg);
        }
    }
    out
}

/// Runs git commands for one render or action and records their exact text.
pub struct Git<'a> {
    project: &'a Project,
    pub commands: Vec<String>,
}

impl<'a> Git<'a> {
    pub fn new(project: &'a Project) -> Self {
        Self {
            project,
            commands: Vec::new(),
        }
    }

    pub fn run(&mut self, args: &[&str]) -> Result<String, Error> {
        self.run_with_stdin(args, None)
    }

    pub fn run_with_stdin(&mut self, args: &[&str], stdin: Option<&str>) -> Result<String, Error> {
        self.commands.push(describe_command(args));
        let owned: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let output = self.project.run_process("git", &owned, stdin)?;
        if output.status != Some(0) {
            let detail = output.stderr.trim();
            return Err(Error::Failed(if detail.is_empty() {
                format!("{} failed", describe_command(args))
            } else {
                detail.to_owned()
            }));
        }
        Ok(output.stdout)
    }

    pub fn status(&mut self) -> Result<Vec<Entry>, Error> {
        let out = self.run(&["status", "--porcelain=v1", "-z", "--untracked-files=all"])?;
        Ok(parse_status_porcelain_z(&out))
    }

    pub fn branch(&mut self) -> Result<String, Error> {
        let out = self.run(&["rev-parse", "--abbrev-ref", "HEAD"])?;
        let name = out.trim();
        Ok(if name.is_empty() || name == "HEAD" {
            "(detached)".to_owned()
        } else {
            name.to_owned()
        })
    }

    pub fn branches(&mut self) -> Result<Vec<String>, Error> {
        let out = self.run(&["for-each-ref", "--format=%(refname:short)", "refs/heads/"])?;
        Ok(out
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .map(str::to_owned)
            .collect())
    }

    /// The `Name <email>` shown under the commit message.
    pub fn author(&mut self) -> Result<String, Error> {
        let out = self.run(&["var", "GIT_AUTHOR_IDENT"])?;
        let line = out.lines().next().unwrap_or("").trim();
        Ok(match line.find('>') {
            Some(index) => line[..=index].to_owned(),
            None => line.to_owned(),
        })
    }

    pub fn diff(
        &mut self,
        path: &str,
        section: Section,
        ignore_whitespace: bool,
    ) -> Result<String, Error> {
        let mut args = vec!["diff"];
        if section == Section::Staged {
            args.push("--cached");
        }
        if ignore_whitespace {
            args.push("-w");
        }
        args.extend(["--", path]);
        self.run(&args)
    }

    pub fn stage(&mut self, paths: &[String]) -> Result<(), Error> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut args = vec!["add", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.run(&args).map(|_| ())
    }

    pub fn unstage(&mut self, paths: &[String]) -> Result<(), Error> {
        if paths.is_empty() {
            return Ok(());
        }
        let mut args = vec!["restore", "--staged", "--"];
        args.extend(paths.iter().map(String::as_str));
        self.run(&args).map(|_| ())
    }

    /// Discard unstaged changes; untracked files are removed with `git clean`.
    pub fn discard(&mut self, entries: &[Entry]) -> Result<(), Error> {
        let tracked: Vec<String> = entries
            .iter()
            .filter(|e| !e.untracked())
            .map(|e| e.path.clone())
            .collect();
        let untracked: Vec<String> = entries
            .iter()
            .filter(|e| e.untracked())
            .map(|e| e.path.clone())
            .collect();

        if !tracked.is_empty() {
            let mut args = vec!["restore", "--"];
            args.extend(tracked.iter().map(String::as_str));
            self.run(&args)?;
        }
        if !untracked.is_empty() {
            let mut args = vec!["clean", "-f", "--"];
            args.extend(untracked.iter().map(String::as_str));
            self.run(&args)?;
        }
        Ok(())
    }

    pub fn stage_all(&mut self) -> Result<(), Error> {
        self.run(&["add", "-A"]).map(|_| ())
    }

    pub fn unstage_all(&mut self) -> Result<(), Error> {
        self.run(&["restore", "--staged", "--", "."]).map(|_| ())
    }

    pub fn commit(&mut self, message: &str) -> Result<(), Error> {
        if message.trim().is_empty() {
            return Err(Error::Invalid("Enter a commit message first.".into()));
        }
        self.run(&["commit", "-m", message]).map(|_| ())
    }

    pub fn switch_branch(&mut self, name: &str) -> Result<(), Error> {
        if name.trim().is_empty() {
            return Err(Error::Invalid("Choose a branch first.".into()));
        }
        self.run(&["switch", name]).map(|_| ())
    }

    pub fn pull(&mut self) -> Result<(), Error> {
        self.run(&["pull"]).map(|_| ())
    }

    pub fn push(&mut self) -> Result<(), Error> {
        self.run(&["push"]).map(|_| ())
    }

    /// Apply a generated hunk patch to the index or the working tree.
    pub fn apply_patch(&mut self, action: PatchAction, patch: &str) -> Result<(), Error> {
        let args: &[&str] = match action {
            PatchAction::Stage => &["apply", "--cached", "--whitespace=nowarn", "-"],
            PatchAction::Unstage => &["apply", "--cached", "-R", "--whitespace=nowarn", "-"],
            PatchAction::Discard => &["apply", "-R", "--whitespace=nowarn", "-"],
        };
        self.run_with_stdin(args, Some(patch)).map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PATCH: &str = concat!(
        "diff --git a/README.md b/README.md\n",
        "index 1234567..89abcde 100644\n",
        "--- a/README.md\n",
        "+++ b/README.md\n",
        "@@ -4,3 +4,4 @@\n",
        " old\n",
        "-gone\n",
        "+added\n",
        "+also\n",
        " end\n",
    );

    #[test]
    fn parses_status_including_rename_and_untracked() {
        let data = " M README.md\0M  lib.rs\0?? notes.txt\0R  new.rs\0old.rs\0";
        let entries = parse_status_porcelain_z(data);
        assert_eq!(entries.len(), 4);
        assert_eq!(entries[0].path, "README.md");
        assert_eq!((entries[0].index, entries[0].worktree), (' ', 'M'));
        assert!(!entries[0].staged() && entries[0].working());
        assert_eq!(entries[1].path, "lib.rs");
        assert!(entries[1].staged() && !entries[1].working());
        assert!(entries[2].untracked());
        assert_eq!(entries[3].path, "new.rs");
        assert_eq!(entries[3].old_path.as_deref(), Some("old.rs"));
    }

    #[test]
    fn parses_a_patch_with_hunk_and_line_numbers() {
        let patch = parse_patch(PATCH);
        assert_eq!(patch.meta.len(), 4);
        assert_eq!(patch.hunks.len(), 1);
        let hunk = &patch.hunks[0];
        assert_eq!((hunk.old_start, hunk.new_start), (4, 4));
        assert_eq!(hunk.lines.len(), 5);
        assert_eq!(
            hunk.lines[0],
            DiffLine {
                kind: DiffKind::Context,
                old_no: Some(4),
                new_no: Some(4),
                mark: ' ',
                content: "old".into()
            }
        );
        assert_eq!(
            hunk.lines[1],
            DiffLine {
                kind: DiffKind::Remove,
                old_no: Some(5),
                new_no: None,
                mark: '-',
                content: "gone".into()
            }
        );
        assert_eq!(
            hunk.lines[2],
            DiffLine {
                kind: DiffKind::Add,
                old_no: None,
                new_no: Some(5),
                mark: '+',
                content: "added".into()
            }
        );
        assert_eq!(
            hunk.lines[4],
            DiffLine {
                kind: DiffKind::Context,
                old_no: Some(6),
                new_no: Some(7),
                mark: ' ',
                content: "end".into()
            }
        );
    }

    #[test]
    fn whole_hunk_patch_keeps_every_changed_line() {
        let patch = parse_patch(PATCH);
        let built = build_partial_patch(&patch, 0, &[]).unwrap();
        assert!(built.contains("@@ -4,3 +4,4 @@"));
        assert!(built.contains("-gone"));
        assert!(built.contains("+added"));
        assert!(built.contains("+also"));
    }

    #[test]
    fn partial_patch_keeps_unselected_removals_as_context() {
        let patch = parse_patch(PATCH);
        let built = build_partial_patch(&patch, 0, &[2]).unwrap();
        assert!(built.contains("@@ -4,3 +4,4 @@"));
        assert!(
            built.contains(" gone"),
            "unselected removal becomes context"
        );
        assert!(built.contains("+added"));
        assert!(!built.contains("-gone"));
        assert!(!built.contains("+also"));
    }

    #[test]
    fn empty_selection_of_only_context_has_no_patch() {
        let mut patch = parse_patch(PATCH);
        patch.hunks[0]
            .lines
            .retain(|line| line.kind == DiffKind::Context);
        assert_eq!(build_partial_patch(&patch, 0, &[]), None);
    }

    #[test]
    fn command_description_quotes_paths_with_spaces() {
        assert_eq!(
            describe_command(&["add", "--", "my file.rs"]),
            "git add -- \"my file.rs\""
        );
    }
}
