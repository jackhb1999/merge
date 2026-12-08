//! Git access for the Merge side bar.
//!
//! All commands run through the approved `git` program, which requires the
//! high-risk `process:git` capability and `project.read`. The host starts the
//! process in the project root, so a command for another worktree is prefixed
//! with `-C <repo>`; a project can contain several git repositories.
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
    /// The file has changes in the index. Unmerged files are not staged yet:
    /// showing them in the staged group would make an incomplete merge look
    /// ready to commit.
    pub fn staged(&self) -> bool {
        !self.conflicted() && self.index != ' ' && self.index != '?'
    }

    /// The file has unstaged changes, or is untracked.
    pub fn working(&self) -> bool {
        self.worktree != ' ' || self.index == '?'
    }

    /// The file is unmerged after a pull/merge. Porcelain uses `A`, `D` and
    /// `U` in both slots for these records (`UU`, `AA`, `DU`, ...).
    pub fn conflicted(&self) -> bool {
        matches!(self.index, 'A' | 'D' | 'U') && matches!(self.worktree, 'A' | 'D' | 'U')
    }

    pub fn untracked(&self) -> bool {
        self.index == '?' && self.worktree == '?'
    }

    /// The whole file was added: staged with `A`, or still untracked.
    pub fn added(&self) -> bool {
        self.index == 'A' || self.worktree == 'A' || self.untracked()
    }

    /// The whole file was deleted, in the index or in the working tree.
    pub fn deleted(&self) -> bool {
        self.index == 'D' || self.worktree == 'D'
    }
}

/// Check `git ls-files --unmerged -z` output for one side of a path. Stage 2
/// is ours and stage 3 is theirs; either can be absent in a delete/modify
/// conflict.
fn has_unmerged_stage(output: &str, path: &str, stage: u8) -> bool {
    let suffix = format!(" {stage}");
    output.split('\0').any(|record| {
        record
            .split_once('\t')
            .is_some_and(|(meta, file)| file == path && meta.ends_with(&suffix))
    })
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
    /// The line's text without its terminator. The CR of a CRLF file belongs
    /// to the content and is kept, so a rebuilt patch matches the same bytes.
    pub content: String,
    /// The file's line ends without a newline: git wrote a
    /// `\ No newline at end of file` marker after it.
    pub no_newline: bool,
}

/// A hunk of a patch.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub header: String,
    pub old_start: u32,
    pub new_start: u32,
    /// The text after the closing `@@`, e.g. ` fn main()`.
    pub context: String,
    pub lines: Vec<DiffLine>,
}

/// One file of a diff: its header lines and its hunks.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PatchFile {
    /// Lines before the first hunk (`diff --git`, `index`, `---`, `+++`).
    pub meta: Vec<String>,
    pub hunks: Vec<Hunk>,
}

impl PatchFile {
    /// The size of the patch as text, used to skip huge diffs before rendering.
    pub fn byte_len(&self) -> usize {
        let mut size: usize = self.meta.iter().map(|line| line.len() + 1).sum();
        for hunk in &self.hunks {
            size += hunk.header.len() + 1;
            for line in &hunk.lines {
                size += line.content.len() + 1;
            }
        }
        size
    }
}

/// A parsed `git diff` patch.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Patch {
    /// One entry per file in the diff.
    pub files: Vec<PatchFile>,
    /// The file's diff was too large to render; the view offers the editor.
    pub oversized: bool,
}

/// An empty file section, used when a diff had no hunks.
static EMPTY_FILE: PatchFile = PatchFile {
    meta: Vec::new(),
    hunks: Vec::new(),
};

impl Patch {
    /// The first file of the diff, or an empty one.
    pub fn first(&self) -> &PatchFile {
        self.files.first().unwrap_or(&EMPTY_FILE)
    }

    /// A fingerprint of the patch.
    ///
    /// The plugin renders a diff only when the fingerprint changed: rendering
    /// a big diff again is what made a click slow.
    pub fn fingerprint(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut write = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0100_0000_01b3);
            }
        };
        for file in &self.files {
            for hunk in &file.hunks {
                for line in &hunk.lines {
                    write(&[kind_of(line.kind)]);
                    write(&line.old_no.unwrap_or(0).to_le_bytes());
                    write(&line.new_no.unwrap_or(0).to_le_bytes());
                    write(&[u8::from(line.no_newline)]);
                    write(line.content.as_bytes());
                    write(b"\n");
                }
            }
        }
        hash
    }
}

/// The kind of a line as a byte, for the fingerprint of a patch.
fn kind_of(kind: DiffKind) -> u8 {
    match kind {
        DiffKind::Meta => 0,
        DiffKind::Add => 1,
        DiffKind::Remove => 2,
        DiffKind::Context => 3,
    }
}

struct HunkBuilder {
    header: String,
    old_start: u32,
    new_start: u32,
    context: String,
    old_no: u32,
    new_no: u32,
    lines: Vec<DiffLine>,
}

impl HunkBuilder {
    fn build(self) -> Hunk {
        Hunk {
            header: self.header,
            old_start: self.old_start,
            new_start: self.new_start,
            context: self.context,
            lines: self.lines,
        }
    }
}

/// The old and new start of a hunk, and the text after its closing `@@`.
fn parse_hunk_header(line: &str) -> (u32, u32, String) {
    let mut old_start = 1;
    let mut new_start = 1;
    for part in line.split_whitespace() {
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
    let context = match line.match_indices("@@").nth(1) {
        Some((index, _)) => line[index + 2..].to_owned(),
        None => String::new(),
    };
    (old_start, new_start, context)
}

/// The lines of a patch, without their terminators. The CR of a CRLF file
/// belongs to the line and is kept.
fn split_lines(diff: &str) -> Vec<&str> {
    let mut lines: Vec<&str> = diff.split('\n').collect();
    if lines.last().is_some_and(|line| line.is_empty()) {
        lines.pop();
    }
    lines
}

/// Parse a `git diff` patch into hunks with old/new line numbers.
///
/// The bytes git wrote are kept: a CR that belongs to a CRLF file stays in
/// the content, and a `\ No newline at end of file` marker becomes a flag on
/// the line it follows. Only the lines before a hunk are read as file
/// headers, so a `+++` or `---` inside a hunk stays content.
pub fn parse_patch(diff: &str) -> Patch {
    let mut files: Vec<PatchFile> = Vec::new();
    let mut meta: Vec<String> = Vec::new();
    let mut hunks: Vec<Hunk> = Vec::new();
    let mut current: Option<HunkBuilder> = None;

    for raw in split_lines(diff) {
        if raw.starts_with("diff --git ") {
            // A new file: the previous headers and hunk are complete.
            if let Some(builder) = current.take() {
                hunks.push(builder.build());
            }
            if !meta.is_empty() || !hunks.is_empty() {
                files.push(PatchFile {
                    meta: std::mem::take(&mut meta),
                    hunks: std::mem::take(&mut hunks),
                });
            }
            meta.push(raw.to_owned());
            continue;
        }
        if raw.starts_with("@@") {
            if let Some(builder) = current.take() {
                hunks.push(builder.build());
            }
            let (old_start, new_start, context) = parse_hunk_header(raw);
            current = Some(HunkBuilder {
                header: raw.to_owned(),
                old_start,
                new_start,
                context,
                old_no: old_start,
                new_no: new_start,
                lines: Vec::new(),
            });
            continue;
        }

        let Some(builder) = &mut current else {
            meta.push(raw.to_owned());
            continue;
        };

        let Some(first) = raw.as_bytes().first().copied() else {
            continue;
        };
        if first == b'\\' {
            // `\ No newline at end of file` belongs to the line above it.
            if let Some(last) = builder.lines.last_mut() {
                last.no_newline = true;
            }
            continue;
        }
        let (kind, mark, content) = match first {
            b'+' => (DiffKind::Add, '+', raw[1..].to_owned()),
            b'-' => (DiffKind::Remove, '-', raw[1..].to_owned()),
            b' ' => (DiffKind::Context, ' ', raw[1..].to_owned()),
            _ => (DiffKind::Meta, '\\', raw.to_owned()),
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
            no_newline: false,
        });
    }

    if let Some(builder) = current.take() {
        hunks.push(builder.build());
    }
    if !meta.is_empty() || !hunks.is_empty() {
        files.push(PatchFile { meta, hunks });
    }
    Patch {
        files,
        oversized: false,
    }
}

/// Decode a path git wrote with C-style quotes, as it does for names with
/// spaces or non-ASCII characters.
fn unquote_path(raw: &str) -> String {
    /// Decode a run of octal escapes: git writes non-ASCII path bytes, not
    /// Unicode scalar values, as `\nnn`.
    fn flush(out: &mut String, escaped: &mut Vec<u8>) {
        if !escaped.is_empty() {
            out.push_str(&String::from_utf8_lossy(escaped.as_slice()));
            escaped.clear();
        }
    }

    let raw = raw.trim();
    if !raw.starts_with('"') || !raw.ends_with('"') {
        return raw.to_owned();
    }
    let inner = &raw[1..raw.len() - 1];
    let mut out = String::with_capacity(inner.len());
    let mut escaped: Vec<u8> = Vec::new();
    let mut chars = inner.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            flush(&mut out, &mut escaped);
            out.push(ch);
            continue;
        }
        match chars.next() {
            Some('n') => {
                flush(&mut out, &mut escaped);
                out.push('\n');
            }
            Some('t') => {
                flush(&mut out, &mut escaped);
                out.push('\t');
            }
            Some('r') => {
                flush(&mut out, &mut escaped);
                out.push('\r');
            }
            Some('"') => {
                flush(&mut out, &mut escaped);
                out.push('"');
            }
            Some('\\') => {
                flush(&mut out, &mut escaped);
                out.push('\\');
            }
            Some(first @ '0'..='7') => {
                let mut value = first.to_digit(8).unwrap_or(0);
                for _ in 0..2 {
                    let Some(next) = chars.peek().and_then(|ch| ch.to_digit(8)) else {
                        break;
                    };
                    value = value * 8 + next;
                    chars.next();
                }
                escaped.push(value as u8);
            }
            Some(other) => {
                flush(&mut out, &mut escaped);
                out.push('\\');
                out.push(other);
            }
            None => {
                flush(&mut out, &mut escaped);
                out.push('\\');
            }
        }
    }
    flush(&mut out, &mut escaped);
    out
}

/// The path of a file in a full `git diff`, from its `+++` / `---` header.
/// The `a/` and `b/` prefixes git adds are removed.
pub fn patch_file_path(file: &PatchFile) -> Option<String> {
    let plus = file
        .meta
        .iter()
        .find_map(|line| line.strip_prefix("+++ "))?;
    let minus = file.meta.iter().find_map(|line| line.strip_prefix("--- "));
    let raw = if plus.trim() == "/dev/null" {
        minus?
    } else {
        plus
    };
    let path = unquote_path(raw);
    for prefix in ["b/", "a/"] {
        if let Some(rest) = path.strip_prefix(prefix) {
            return Some(rest.to_owned());
        }
    }
    Some(path)
}

/// What a line of a hunk becomes in the generated patch.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Unchanged: it is on both sides.
    Context,
    /// A new line the user staged.
    Add,
    /// A removed line the user staged.
    Remove,
    /// Not part of the patch.
    Drop,
    /// A removed line the user did not stage: it stays in the index.
    Kept,
}

/// Write one line of a patch body, with git's marker for a missing newline.
fn push_line(out: &mut String, mark: char, line: &DiffLine, no_newline: bool) {
    out.push(mark);
    out.push_str(&line.content);
    out.push('\n');
    if no_newline {
        out.push_str("\\ No newline at end of file\n");
    }
}

/// A hunk range as git writes it: the count is left out when it is one.
fn range(start: u32, count: u32) -> String {
    if count == 1 {
        start.to_string()
    } else {
        format!("{start},{count}")
    }
}

/// Whether the new side of the patch has a line after `index`.
fn new_side_continues(roles: &[Role], index: usize) -> bool {
    roles[index + 1..]
        .iter()
        .any(|role| matches!(role, Role::Context | Role::Add | Role::Kept))
}

/// Build a patch containing only `selected` changed lines of one hunk.
///
/// Unselected removals become context lines (they stay in the index) and
/// unselected additions are dropped, which is the same transformation
/// `git add -p` applies. The hunk counts are recomputed so `git apply`
/// accepts the result. Line terminators and the state of the file's last
/// line are kept, so the patch applies to the same bytes git wrote.
/// `selected` holds indices into `Hunk::lines`; an empty slice means the
/// whole hunk.
pub fn build_partial_patch(
    patch: &Patch,
    file_index: usize,
    hunk_index: usize,
    selected: &[usize],
) -> Option<String> {
    let file = patch.files.get(file_index)?;
    let hunk = file.hunks.get(hunk_index)?;
    let all = selected.is_empty();

    let roles: Vec<Role> = hunk
        .lines
        .iter()
        .enumerate()
        .map(|(index, line)| {
            let included = all || selected.contains(&index);
            match line.kind {
                DiffKind::Context => Role::Context,
                DiffKind::Add => {
                    if included {
                        Role::Add
                    } else {
                        Role::Drop
                    }
                }
                DiffKind::Remove => {
                    if included {
                        Role::Remove
                    } else {
                        Role::Kept
                    }
                }
                DiffKind::Meta => Role::Drop,
            }
        })
        .collect();

    // The last line of the new file decides whether the staged file ends
    // with a newline.
    let new_file_no_newline = hunk
        .lines
        .iter()
        .rev()
        .find(|line| matches!(line.kind, DiffKind::Context | DiffKind::Add))
        .is_some_and(|line| line.no_newline);

    let mut body = String::new();
    let mut old_count = 0_u32;
    let mut new_count = 0_u32;
    let mut staged_any = false;

    for (index, line) in hunk.lines.iter().enumerate() {
        match roles[index] {
            Role::Context => {
                push_line(&mut body, ' ', line, line.no_newline);
                old_count += 1;
                new_count += 1;
            }
            Role::Add => {
                push_line(&mut body, '+', line, line.no_newline);
                new_count += 1;
                staged_any = true;
            }
            Role::Remove => {
                push_line(&mut body, '-', line, line.no_newline);
                old_count += 1;
                staged_any = true;
            }
            Role::Kept => {
                if !line.no_newline {
                    // The same on both sides.
                    push_line(&mut body, ' ', line, false);
                    old_count += 1;
                    new_count += 1;
                } else if !new_side_continues(&roles, index) && new_file_no_newline {
                    // The staged file ends here without a newline, like the
                    // file it is staged from.
                    push_line(&mut body, ' ', line, true);
                    old_count += 1;
                    new_count += 1;
                } else {
                    // The old side's line has no newline but the new side
                    // needs one, which one context line cannot say: git
                    // shows the line as a removal and an addition.
                    push_line(&mut body, '-', line, true);
                    push_line(&mut body, '+', line, false);
                    old_count += 1;
                    new_count += 1;
                }
            }
            Role::Drop => {}
        }
    }

    if !staged_any {
        return None;
    }
    let header = format!(
        "@@ -{} +{} @@{}",
        range(hunk.old_start, old_count),
        range(hunk.new_start, new_count),
        hunk.context
    );
    let mut out = String::new();
    for line in &file.meta {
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
    /// The worktree the commands run in. Empty means the project root.
    repo: String,
    pub commands: Vec<String>,
}

/// Split `remote/branch` as git prints remote refs. A branch may itself
/// contain slashes; only the first segment is the remote.
fn split_remote_branch(spec: &str) -> Result<(&str, &str), Error> {
    let (remote, branch) = spec
        .split_once('/')
        .ok_or_else(|| Error::Invalid("Choose a remote branch first.".into()))?;
    if remote.is_empty() || branch.is_empty() {
        return Err(Error::Invalid("Choose a remote branch first.".into()));
    }
    Ok((remote, branch))
}

impl<'a> Git<'a> {
    pub fn new(project: &'a Project, repo: &str) -> Self {
        Self {
            project,
            repo: repo.trim_end_matches(['/', '\\']).to_owned(),
            commands: Vec::new(),
        }
    }

    pub fn run(&mut self, args: &[&str]) -> Result<String, Error> {
        self.run_with_stdin(args, None)
    }

    pub fn run_with_stdin(&mut self, args: &[&str], stdin: Option<&str>) -> Result<String, Error> {
        // `run_process` always starts in the project root. `-C` selects the
        // worktree of this view, also when several are mapped in one folder.
        let mut full: Vec<&str> = Vec::with_capacity(args.len() + 2);
        if !self.repo.is_empty() {
            full.push("-C");
            full.push(&self.repo);
        }
        full.extend_from_slice(args);
        self.commands.push(describe_command(&full));
        let owned: Vec<String> = full.iter().map(|arg| (*arg).to_owned()).collect();
        let output = self.project.run_process("git", &owned, stdin)?;
        if output.status != Some(0) {
            // A failed pull can print its conflict report on stdout. Keep
            // both streams so the view can show what actually happened.
            let stderr = output.stderr.trim();
            let stdout = output.stdout.trim();
            let detail = match (stderr.is_empty(), stdout.is_empty()) {
                (false, false) => format!("{stderr}\n{stdout}"),
                (false, true) => stderr.to_owned(),
                (true, false) => stdout.to_owned(),
                (true, true) => format!("{} failed", describe_command(&full)),
            };
            return Err(Error::Failed(detail));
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

    /// The remote branches in `remote/branch` form.
    pub fn remote_branches(&mut self) -> Result<Vec<String>, Error> {
        let out = self.run(&["for-each-ref", "--format=%(refname:short)", "refs/remotes/"])?;
        Ok(out
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.ends_with("/HEAD"))
            .map(str::to_owned)
            .collect())
    }

    /// The upstream of the current branch, when one is configured.
    pub fn upstream(&mut self) -> Result<Option<String>, Error> {
        match self.run(&[
            "rev-parse",
            "--abbrev-ref",
            "--symbolic-full-name",
            "@{upstream}",
        ]) {
            Ok(out) => {
                let name = out.trim();
                Ok((!name.is_empty()).then(|| name.to_owned()))
            }
            Err(_) => Ok(None),
        }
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

    /// One command for the whole working tree or index. The caller splits the
    /// patch by path, so expanding N files does not spawn N git processes.
    pub fn diff_all(&mut self, section: Section, ignore_whitespace: bool) -> Result<String, Error> {
        let mut args = vec!["diff"];
        if section == Section::Staged {
            args.push("--cached");
        }
        if ignore_whitespace {
            args.push("-w");
        }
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

    /// Resolve one unmerged file by taking one side and staging the result.
    pub fn resolve_conflict(&mut self, path: &str, theirs: bool) -> Result<(), Error> {
        let stage = if theirs { 3 } else { 2 };
        let side = if theirs { "--theirs" } else { "--ours" };
        let unmerged = self.run(&["ls-files", "--unmerged", "-z", "--", path])?;
        if has_unmerged_stage(&unmerged, path, stage) {
            self.run(&["checkout", side, "--", path])?;
            self.stage(&[path.to_owned()])
        } else {
            // The chosen side deleted the file, so there is no stage to
            // check out; removing it resolves and stages the deletion.
            self.run(&["rm", "-f", "--", path]).map(|_| ())
        }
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

    /// Merge the selected remote branch into the current branch. Pulling
    /// always merges: a configured `pull.rebase` must not turn it into a
    /// rebase.
    pub fn pull(&mut self, remote_branch: Option<&str>) -> Result<(), Error> {
        match remote_branch.map(str::trim).filter(|spec| !spec.is_empty()) {
            Some(spec) => {
                let (remote, branch) = split_remote_branch(spec)?;
                self.run(&["pull", "--no-rebase", remote, branch])
                    .map(|_| ())
            }
            None => self.run(&["pull", "--no-rebase"]).map(|_| ()),
        }
    }

    /// Push the current branch to the explicitly selected remote branch.
    /// Without a selection there is no safe destination: a new feature branch
    /// must not be pushed to an unrelated branch through git's defaults.
    pub fn push(&mut self, remote_branch: Option<&str>) -> Result<(), Error> {
        match remote_branch.map(str::trim).filter(|spec| !spec.is_empty()) {
            Some(spec) => {
                let (remote, branch) = split_remote_branch(spec)?;
                let refspec = format!("HEAD:{branch}");
                self.run(&["push", remote, &refspec]).map(|_| ())
            }
            None => Err(Error::Invalid("Choose a remote branch first.".into())),
        }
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
    use std::io::Write;
    use std::path::{Path, PathBuf};
    use std::process::{Command, Stdio};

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

    fn hunks(patch: &Patch) -> &[Hunk] {
        &patch.files[0].hunks
    }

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
    fn unmerged_entries_are_conflicts_not_staged_changes() {
        let entries = parse_status_porcelain_z(concat!(
            "UU a.rs\0AA b.rs\0DU c.rs\0AU e.rs\0UA f.rs\0UD g.rs\0DD h.rs\0M  d.rs\0"
        ));
        for entry in &entries[..7] {
            assert!(entry.conflicted());
            assert!(entry.working(), "a conflict stays visible in the worktree");
            assert!(!entry.staged(), "a conflict is not ready to commit");
        }
        assert!(!entries[7].conflicted());
        assert!(entries[7].staged());
    }

    #[test]
    fn reads_the_requested_side_of_an_unmerged_file() {
        let unmerged = "100644 1111111 1\ta.rs\u{0}100644 2222222 3\ta.rs\u{0}";
        assert!(has_unmerged_stage(unmerged, "a.rs", 3));
        assert!(!has_unmerged_stage(unmerged, "a.rs", 2));
        assert!(!has_unmerged_stage(unmerged, "b.rs", 3));
    }

    #[test]
    fn parses_a_patch_with_hunk_and_line_numbers() {
        let patch = parse_patch(PATCH);
        assert_eq!(patch.files.len(), 1);
        assert_eq!(patch.files[0].meta.len(), 4);
        assert_eq!(hunks(&patch).len(), 1);
        let hunk = &hunks(&patch)[0];
        assert_eq!((hunk.old_start, hunk.new_start), (4, 4));
        assert_eq!(hunk.lines.len(), 5);
        assert_eq!(
            hunk.lines[0],
            DiffLine {
                kind: DiffKind::Context,
                old_no: Some(4),
                new_no: Some(4),
                mark: ' ',
                content: "old".into(),
                no_newline: false,
            }
        );
        assert_eq!(
            hunk.lines[1],
            DiffLine {
                kind: DiffKind::Remove,
                old_no: Some(5),
                new_no: None,
                mark: '-',
                content: "gone".into(),
                no_newline: false,
            }
        );
        assert_eq!(
            hunk.lines[2],
            DiffLine {
                kind: DiffKind::Add,
                old_no: None,
                new_no: Some(5),
                mark: '+',
                content: "added".into(),
                no_newline: false,
            }
        );
        assert_eq!(
            hunk.lines[4],
            DiffLine {
                kind: DiffKind::Context,
                old_no: Some(6),
                new_no: Some(7),
                mark: ' ',
                content: "end".into(),
                no_newline: false,
            }
        );
    }

    #[test]
    fn whole_hunk_patch_keeps_every_changed_line() {
        let patch = parse_patch(PATCH);
        let built = build_partial_patch(&patch, 0, 0, &[]).unwrap();
        assert!(built.contains("@@ -4,3 +4,4 @@"));
        assert!(built.contains("-gone"));
        assert!(built.contains("+added"));
        assert!(built.contains("+also"));
    }

    #[test]
    fn whole_hunk_patch_is_the_patch_git_wrote() {
        let patch = parse_patch(PATCH);
        let built = build_partial_patch(&patch, 0, 0, &[]).unwrap();
        assert_eq!(built, PATCH);
    }

    #[test]
    fn partial_patch_keeps_unselected_removals_as_context() {
        let patch = parse_patch(PATCH);
        let built = build_partial_patch(&patch, 0, 0, &[2]).unwrap();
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
        patch.files[0].hunks[0]
            .lines
            .retain(|line| line.kind == DiffKind::Context);
        assert_eq!(build_partial_patch(&patch, 0, 0, &[]), None);
    }

    #[test]
    fn command_description_quotes_paths_with_spaces() {
        assert_eq!(
            describe_command(&["add", "--", "my file.rs"]),
            "git add -- \"my file.rs\""
        );
    }

    #[test]
    fn keeps_the_carriage_return_of_a_crlf_file() {
        let diff = "diff --git a/f b/f\n--- a/f\n+++ b/f\n@@ -1 +1 @@\n-old\r\n+new\r\n";
        let patch = parse_patch(diff);
        let hunk = &hunks(&patch)[0];
        assert_eq!(hunk.lines[0].content, "old\r");
        assert_eq!(hunk.lines[1].content, "new\r");
        let built = build_partial_patch(&patch, 0, 0, &[]).unwrap();
        assert_eq!(built, diff);
    }

    #[test]
    fn marks_the_line_without_a_final_newline() {
        let diff = concat!(
            "diff --git a/f b/f\n",
            "--- a/f\n",
            "+++ b/f\n",
            "@@ -1 +1 @@\n",
            "-old\n",
            "\\ No newline at end of file\n",
            "+new\n",
            "\\ No newline at end of file\n",
        );
        let patch = parse_patch(diff);
        let hunk = &hunks(&patch)[0];
        assert!(hunk.lines[0].no_newline);
        assert!(hunk.lines[1].no_newline);
        let built = build_partial_patch(&patch, 0, 0, &[]).unwrap();
        assert_eq!(built, diff);
    }

    #[test]
    fn treats_header_lookalikes_inside_a_hunk_as_content() {
        let diff = concat!(
            "diff --git a/f b/f\n",
            "--- a/f\n",
            "+++ b/f\n",
            "@@ -1 +1 @@\n",
            "-old\n",
            "+++counter;\n",
        );
        let patch = parse_patch(diff);
        let hunk = &hunks(&patch)[0];
        assert_eq!(hunk.lines[0].kind, DiffKind::Remove);
        assert_eq!(hunk.lines[1].kind, DiffKind::Add);
        assert_eq!(hunk.lines[1].content, "++counter;");
        let built = build_partial_patch(&patch, 0, 0, &[]).unwrap();
        assert_eq!(built, diff);
    }

    #[test]
    fn reads_the_headers_of_every_file_of_a_diff() {
        let diff = concat!(
            "diff --git a/a.txt b/a.txt\n",
            "--- a/a.txt\n",
            "+++ b/a.txt\n",
            "@@ -1 +1 @@\n",
            "-one\n",
            "+two\n",
            "diff --git a/b.txt b/b.txt\n",
            "--- a/b.txt\n",
            "+++ b/b.txt\n",
            "@@ -1 +1 @@\n",
            "-three\n",
            "+four\n",
        );
        let patch = parse_patch(diff);
        assert_eq!(patch.files.len(), 2);
        assert_eq!(patch.files[0].hunks.len(), 1);
        assert_eq!(patch.files[1].hunks.len(), 1);
        assert_eq!(patch.files[1].meta[0], "diff --git a/b.txt b/b.txt");
        let built = build_partial_patch(&patch, 1, 0, &[]).unwrap();
        assert!(built.starts_with("diff --git a/b.txt b/b.txt\n"));
        assert!(built.contains("-three"));
    }

    #[test]
    fn reads_the_path_of_a_quoted_file_from_a_full_diff() {
        let diff = concat!(
            "diff --git \"a/a b.txt\" \"b/a b.txt\"\n",
            "--- \"a/a b.txt\"\n",
            "+++ \"b/a b.txt\"\n",
            "@@ -1 +1 @@\n",
            "-one\n",
            "+two\n",
        );
        let patch = parse_patch(diff);
        assert_eq!(patch_file_path(&patch.files[0]).as_deref(), Some("a b.txt"));
    }

    #[test]
    fn reads_the_path_of_a_quoted_utf8_file_from_a_full_diff() {
        let diff = concat!(
            "diff --git \"a/\\344\\270\\255\\346\\226\\207.txt\" \"b/\\344\\270\\255\\346\\226\\207.txt\"\n",
            "--- \"a/\\344\\270\\255\\346\\226\\207.txt\"\n",
            "+++ \"b/\\344\\270\\255\\346\\226\\207.txt\"\n",
            "@@ -1 +1 @@\n",
            "-before\n",
            "+AFTER_CONTENT_SENTINEL\n",
        );
        let patch = parse_patch(diff);
        assert_eq!(
            patch_file_path(&patch.files[0]).as_deref(),
            Some("中文.txt")
        );
    }

    /// Whether the real `git` can be run.
    fn git_available() -> bool {
        Command::new("git").arg("--version").output().is_ok()
    }

    /// A throwaway repository that runs the real `git`.
    struct Repo {
        dir: PathBuf,
    }

    impl Repo {
        fn new(name: &str) -> Option<Repo> {
            let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("target")
                .join("merge-git-tests")
                .join(name);
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).ok()?;
            let repo = Repo { dir };
            repo.run(&["init", "--quiet"])?;
            repo.run(&["config", "user.email", "test@example.com"])?;
            repo.run(&["config", "user.name", "Test"])?;
            repo.run(&["config", "core.autocrlf", "false"])?;
            Some(repo)
        }

        fn run(&self, args: &[&str]) -> Option<String> {
            let output = Command::new("git")
                .args(args)
                .current_dir(&self.dir)
                .output()
                .ok()?;
            if !output.status.success() {
                return None;
            }
            Some(String::from_utf8_lossy(&output.stdout).into_owned())
        }

        fn write(&self, name: &str, bytes: &[u8]) {
            std::fs::write(self.dir.join(name), bytes).unwrap();
        }

        /// Apply a patch to the index, the way the plugin stages a hunk.
        fn apply_cached(&self, patch: &str) -> bool {
            let mut child = match Command::new("git")
                .args(["apply", "--cached", "--whitespace=nowarn", "-"])
                .current_dir(&self.dir)
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .spawn()
            {
                Ok(child) => child,
                Err(_) => return false,
            };
            if let Some(mut stdin) = child.stdin.take() {
                let _ = stdin.write_all(patch.as_bytes());
            }
            child.wait().map(|status| status.success()).unwrap_or(false)
        }

        /// The bytes the index holds for a path.
        fn index_bytes(&self, path: &str) -> Vec<u8> {
            Command::new("git")
                .args(["show", &format!(":{path}")])
                .current_dir(&self.dir)
                .output()
                .map(|output| output.stdout)
                .unwrap_or_default()
        }

        /// Stage the first hunk of a file's diff, as the plugin does.
        fn stage_first_hunk(&self, path: &str) -> Option<Vec<u8>> {
            self.stage_hunk(path, &[])
        }

        /// Stage one hunk of a file's diff with the given selected lines.
        fn stage_hunk(&self, path: &str, selected: &[usize]) -> Option<Vec<u8>> {
            let diff = self.run(&["diff", "--", path])?;
            let patch = parse_patch(&diff);
            let built = build_partial_patch(&patch, 0, 0, selected)?;
            if !self.apply_cached(&built) {
                return None;
            }
            Some(self.index_bytes(path))
        }
    }

    #[test]
    fn stages_a_hunk_without_adding_a_final_newline() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("eof-added") else {
            return;
        };
        repo.write("f.txt", b"old\n");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"new");
        assert_eq!(
            repo.stage_first_hunk("f.txt").as_deref(),
            Some(&b"new"[..]),
            "the staged file keeps the missing final newline"
        );
    }

    #[test]
    fn stages_a_hunk_when_neither_side_ends_with_a_newline() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("eof-both") else {
            return;
        };
        repo.write("f.txt", b"old");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"new");
        assert_eq!(
            repo.stage_first_hunk("f.txt").as_deref(),
            Some(&b"new"[..]),
            "a patch without final newlines applies"
        );
    }

    #[test]
    fn stages_a_hunk_of_a_crlf_file() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("crlf") else {
            return;
        };
        repo.write("f.txt", b"a\r\nb\r\n");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"a\r\nB\r\n");
        assert_eq!(
            repo.stage_first_hunk("f.txt").as_deref(),
            Some(&b"a\r\nB\r\n"[..]),
            "the CR of a CRLF file survives"
        );
    }

    #[test]
    fn stages_a_hunk_whose_line_looks_like_a_header() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("lookalike") else {
            return;
        };
        repo.write("f.txt", b"old\n");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"++counter;\n");
        assert_eq!(
            repo.stage_first_hunk("f.txt").as_deref(),
            Some(&b"++counter;\n"[..]),
            "a line that looks like a header is content"
        );
    }

    #[test]
    fn stages_a_hunk_that_removes_a_markdown_divider() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("divider") else {
            return;
        };
        repo.write("f.txt", b"a\n---\nb\n");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"a\nb\n");
        assert_eq!(
            repo.stage_first_hunk("f.txt").as_deref(),
            Some(&b"a\nb\n"[..]),
            "a removed divider is content, not a header"
        );
    }

    #[test]
    fn stages_only_the_selected_lines_of_a_hunk() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("partial") else {
            return;
        };
        repo.write("f.txt", b"a\nb\n");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"a\nB\nc\n");
        assert_eq!(
            repo.stage_hunk("f.txt", &[1, 2]).as_deref(),
            Some(&b"a\nB\n"[..]),
            "only the selected lines are staged"
        );
    }

    #[test]
    fn stages_a_part_that_ends_without_a_newline() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("partial-eof") else {
            return;
        };
        repo.write("f.txt", b"a\nb\n");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"a\nB");
        assert_eq!(
            repo.stage_hunk("f.txt", &[1, 2]).as_deref(),
            Some(&b"a\nB"[..]),
            "a staged part keeps the missing final newline"
        );
    }

    #[test]
    fn keeps_the_missing_newline_of_an_added_line() {
        if !git_available() {
            return;
        }
        let Some(repo) = Repo::new("added-eof") else {
            return;
        };
        repo.write("f.txt", b"a\nb\n");
        repo.run(&["add", "f.txt"]);
        repo.run(&["commit", "--quiet", "-m", "base"]);
        repo.write("f.txt", b"a\nb\nc");
        assert_eq!(
            repo.stage_hunk("f.txt", &[2]).as_deref(),
            Some(&b"a\nb\nc"[..]),
            "an added line without a final newline stays that way"
        );
    }
}
