//! Merge — a precise Git commit side bar for OpenIDEA.
//!
//! The view is a themed HTML body: a switchable branch header with pull/push,
//! tabs with M/S badges, a commit message box, and Working Directory / Staged
//! Files groups whose file triangles expand an inline diff. Hunks can be
//! staged, unstaged or discarded as a whole or line by line. Git state comes
//! from the approved `git` process; the IDE's pending commit draft is read
//! through `vcs.read`.
//!
//! The plugin instance is shared by every window of the IDE, so the state is
//! kept per project and repository: the project root and the worktree root are
//! the key. Without it the sidebar would show the files of the project or the
//! repository that was looked at last.

mod ai;
mod git;
mod highlight;
mod i18n;
mod protocol;
mod ui;

use std::collections::HashMap;

use git::{
    Entry, Git, Patch, PatchAction, PatchFile, Section, build_partial_patch, parse_patch,
    patch_file_path,
};
use openidea_plugin::host;
use openidea_plugin::views::{Body, Button, View, ViewEvent, Viewport, Views};
use openidea_plugin::{Error, Event, Invocation, Plugin, register_plugin};
use protocol::{Action, Message};
use ui::{FileDiff, RenderInput};

const VIEW: &str = "merge";
const COMMAND_LOG_LIMIT: usize = 16;
/// The biggest markup one message carries. The IDE refuses a message of more
/// than 8 MiB, and a smaller message keeps the page responsive.
const MESSAGE_LIMIT: usize = 1 << 20;
/// A single file's diff above this size is not parsed into DOM rows.
const MAX_DIFF_BYTES: usize = 4 << 20;
/// A whole `git diff` above this size is discarded before parsing.
const MAX_FULL_DIFF_BYTES: usize = 16 << 20;

/// The storage prefix of the pull/push branch choices.
const REMOTE_BRANCH_PREFIX: &str = "merge.remote-branch";

/// Save a choice under the repository and local branch it belongs to. JSON
/// encoding keeps the key unambiguous when a path or branch contains `:`.
fn remote_branch_key(kind: &str, repo: &str, branch: &str) -> String {
    format!(
        "{REMOTE_BRANCH_PREFIX}.{kind}.{}",
        serde_json::to_string(&(repo, branch)).unwrap_or_default()
    )
}

/// The state of one project.
#[derive(Debug)]
struct State {
    message: String,
    active_tab: String,
    /// Files whose inline diff is expanded in the summary list.
    expanded: Vec<(Section, String)>,
    hide_whitespace: bool,
    word_wrap: bool,
    command_log: Vec<String>,
    error: Option<String>,
    /// The status line of the last read.
    status: String,
    /// The files of the last read, so a click does not need the status again.
    entries: Vec<Entry>,
    /// The branches of the last read.
    branch: String,
    /// The local branches of the last read.
    branches: Vec<String>,
    /// The remote branches of the last read, in `remote/branch` form.
    remote_branches: Vec<String>,
    /// The upstream of the current branch, when one is configured.
    upstream: Option<String>,
    /// The pull branch saved for this repository and local branch.
    pull_branch: Option<String>,
    /// The push branch saved for this repository and local branch.
    push_branch: Option<String>,
    /// The author of the last read.
    author: String,
    /// The diffs that were read, so a click does not run `git diff` again.
    diffs: Vec<(Section, String, Patch)>,
    /// Whether the diffs must be read again.
    diffs_dirty: bool,
    /// Whether the files must be read again.
    ///
    /// A click that only changes the view does not need the files again: they
    /// are read when the repository changed.
    files_dirty: bool,
    /// Whether the branch and the author must be read again.
    meta_dirty: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            message: String::new(),
            active_tab: "summary".into(),
            expanded: Vec::new(),
            hide_whitespace: false,
            word_wrap: false,
            command_log: Vec::new(),
            error: None,
            status: String::new(),
            entries: Vec::new(),
            branch: String::new(),
            branches: Vec::new(),
            remote_branches: Vec::new(),
            upstream: None,
            pull_branch: None,
            push_branch: None,
            author: String::new(),
            diffs: Vec::new(),
            diffs_dirty: true,
            files_dirty: true,
            meta_dirty: true,
        }
    }
}

fn patch_text(file: &PatchFile) -> String {
    let mut out = String::new();
    for line in &file.meta {
        out.push_str(line);
        out.push('\n');
    }
    for hunk in &file.hunks {
        out.push_str(&hunk.header);
        out.push('\n');
        for line in &hunk.lines {
            out.push(line.mark);
            out.push_str(&line.content);
            out.push('\n');
            if line.no_newline {
                out.push_str("\\ No newline at end of file\n");
            }
        }
    }
    out
}

impl State {
    /// Generate the commit message from this repository's staged diff.
    ///
    /// This only fills the side bar's composer: the IDE's pending commit draft
    /// is not changed, so no `vcs.write` permission is needed.
    fn generate_commit_message(
        &mut self,
        action: &Action,
        ctx: &Invocation,
        repo: &str,
    ) -> Result<bool, Error> {
        let strings = i18n::strings(&host::locale());
        let Some(project) = ctx.project() else {
            return Err(Error::Failed(strings.no_project.into()));
        };
        let mut git = Git::new(&project, repo);
        let entries: Vec<Entry> = git.status()?.into_iter().filter(Entry::staged).collect();
        if entries.is_empty() {
            return Err(Error::Failed(strings.ai_no_staged.into()));
        }
        let patch = parse_patch(&git.diff_all(Section::Staged, self.hide_whitespace)?);
        let diffs: HashMap<String, String> = patch
            .files
            .iter()
            .filter_map(|file| patch_file_path(file).map(|path| (path, patch_text(file))))
            .collect();
        let changes: Vec<ai::Change> = entries
            .into_iter()
            .map(|entry| ai::Change {
                index: entry.index,
                path: entry.path.clone(),
                old_path: entry.old_path.clone(),
                diff: diffs.get(&entry.path).cloned(),
            })
            .collect();

        let backend = ai::Backend::from_setting();
        let options = ai::Options::from_settings();
        let prompt = ai::build(&action.message, &changes, &options);
        let task = host::begin_task(
            &format!("{} ({})", strings.ai_commit, backend.label()),
            true,
        );
        task.report(0, None, Some(strings.ai_generating));
        let answer = ai::ask(backend, ai::SYSTEM, &prompt, Some(&project));
        if task.is_cancelled() {
            return Err(Error::Cancelled);
        }
        let answer =
            answer.map_err(|error| Error::Failed(format!("{} {}", strings.ai_failed, error)))?;
        task.report(1, Some(1), Some(strings.task_done));

        let message = ai::clean(&answer);
        if message.is_empty() {
            return Err(Error::Failed(format!(
                "{} The model returned an empty message.",
                strings.ai_failed
            )));
        }
        self.message = message;
        self.error = None;
        Ok(true)
    }
}

impl State {
    /// Load the choices saved for this repository and local branch. A missing
    /// or denied store simply leaves the default choice in place.
    fn load_remote_branches(&mut self, repo: &str) {
        self.pull_branch = host::storage::get(&remote_branch_key("pull", repo, &self.branch))
            .ok()
            .flatten()
            .filter(|value| !value.is_empty());
        self.push_branch = host::storage::get(&remote_branch_key("push", repo, &self.branch))
            .ok()
            .flatten()
            .filter(|value| !value.is_empty());
    }

    /// Remember one choice for this repository and local branch.
    fn save_remote_branch(&mut self, kind: &str, repo: &str, value: &str) {
        let value = value.trim().to_owned();
        if value.is_empty() {
            return;
        }
        // A denied store must not stop the git action that follows.
        let _ = host::storage::set(&remote_branch_key(kind, repo, &self.branch), &value);
        if kind == "pull" {
            self.pull_branch = Some(value);
        } else {
            self.push_branch = Some(value);
        }
    }

    /// Save the branch of a selector change or a pull/push action.
    fn save_action_branch(&mut self, action: &Action, repo: &str) {
        let kind = match action.id.as_str() {
            "pull" | "pull-branch" => "pull",
            "push" | "push-branch" => "push",
            _ => return,
        };
        if let Some(value) = action.value.as_deref() {
            self.save_remote_branch(kind, repo, value);
        }
    }
}

/// The files of a group: the path, the row and whether its diff is open.
type GroupFiles = Vec<(String, String, bool)>;

/// What the page shows, so only what changed is sent to it.
///
/// Sending the whole view on every click rebuilt the page and made it flash;
/// the page patches the parts that changed instead.
#[derive(Debug, Default)]
struct Sent {
    /// `summary` or `tab`: the mode of the content region.
    mode: Option<&'static str>,
    /// Whether the empty summary was sent, so a box left by an older version
    /// of the page is removed.
    summary_cleared: bool,
    /// The groups: the section, the header and the files.
    groups: Vec<(Section, String, GroupFiles)>,
    /// The diffs that were sent: the section, the path, the fingerprint of the
    /// patch and the markup.
    inlines: Vec<(Section, String, u64, String)>,
    /// The file a tab shows: the section, the path and the row.
    tab: Option<(Section, String, String)>,
    /// The context blocks that were sent: the section, the path, the hunk and
    /// the range of lines.
    contexts: Vec<(Section, String, usize, usize, usize)>,
}

impl Sent {
    /// The files of a group that were sent.
    fn group(&self, section: Section) -> Option<&GroupFiles> {
        self.groups
            .iter()
            .find(|(sec, _, _)| *sec == section)
            .map(|(_, _, files)| files)
    }

    /// Remember the files of a group.
    fn set_group(&mut self, section: Section, head: String, files: GroupFiles) {
        self.groups.retain(|(sec, _, _)| *sec != section);
        self.groups.push((section, head, files));
    }

    /// The fingerprint of the diff that was sent.
    fn inline(&self, section: Section, path: &str) -> Option<u64> {
        self.inlines
            .iter()
            .find(|(sec, p, _, _)| *sec == section && p == path)
            .map(|(_, _, fingerprint, _)| *fingerprint)
    }

    /// Remember the markup of a diff.
    fn set_inline(&mut self, section: Section, path: &str, fingerprint: u64, html: String) {
        self.inlines
            .retain(|(sec, p, _, _)| !(*sec == section && p == path));
        self.inlines
            .push((section, path.to_owned(), fingerprint, html));
    }

    /// Whether the context block was sent.
    fn has_context(
        &self,
        section: Section,
        path: &str,
        hunk: usize,
        from: usize,
        to: usize,
    ) -> bool {
        self.contexts.iter().any(|(sec, p, h, f, t)| {
            *sec == section && p == path && *h == hunk && *f == from && *t == to
        })
    }

    /// Remember that a context block was sent.
    fn set_context(&mut self, section: Section, path: &str, hunk: usize, from: usize, to: usize) {
        self.contexts.retain(|(sec, p, h, f, t)| {
            !(*sec == section && p == path && *h == hunk && *f == from && *t == to)
        });
        self.contexts
            .push((section, path.to_owned(), hunk, from, to));
    }
}

/// The state of one project and what its page shows.
#[derive(Debug, Default)]
struct Project {
    state: State,
    sent: Sent,
}

/// Everything the view shows, read from the repository.
struct Snapshot {
    entries: Vec<Entry>,
    branch: String,
    branches: Vec<String>,
    remote_branches: Vec<String>,
    upstream: Option<String>,
    author: String,
    included: Vec<String>,
    active_file: Option<(Section, String)>,
    patches: Vec<(Section, String, Patch)>,
    /// Why the repository could not be read, if it could not.
    failure: Option<String>,
}

/// The plugin: one instance for every window of the IDE.
#[derive(Default)]
pub struct Merge {
    /// The state of every project and repository that was looked at.
    projects: HashMap<(String, String), Project>,
    /// The worktrees mapped in each project, keyed by the project root.
    repos: HashMap<String, Vec<String>>,
    /// The worktree chosen in each project.
    selected: HashMap<String, String>,
    /// The project and repository of the last message, so a keystroke does
    /// not ask the host for them again.
    current: Option<(String, String)>,
    /// Whether the page asked for the state, so the view is open.
    view_ready: bool,
}

/// The key of a project: the root of its path.
///
/// The root is what tells the projects apart: the plugin instance is shared
/// by every window of the IDE.
fn project_root(project: &host::Project) -> String {
    match project.root() {
        Ok(root) => root.trim_end_matches(['/', '\\']).to_owned(),
        // The root cannot be read: the project is still known, but it cannot
        // be told apart from another one.
        Err(_) => String::new(),
    }
}

/// The root of the project the invocation belongs to.
fn root_of(ctx: &Invocation) -> Option<String> {
    Some(project_root(&ctx.project()?))
}

/// Normalize a path for comparisons across separators and Windows casing.
fn norm_path(path: &str) -> String {
    let mut value = path.trim_end_matches(['/', '\\']).replace('\\', "/");
    if cfg!(windows) {
        value.make_ascii_lowercase();
    }
    value
}

fn same_path(left: &str, right: &str) -> bool {
    !left.is_empty() && norm_path(left) == norm_path(right)
}

/// Whether `path` is `root` or one of its descendants.
fn is_inside(path: &str, root: &str) -> bool {
    let path = norm_path(path);
    let root = norm_path(root);
    !root.is_empty() && (path == root || path.starts_with(&format!("{root}/")))
}

/// The path of `path` relative to `root`, with forward slashes. Comparison
/// ignores case and separators, but the returned path keeps their original
/// spelling so the folder a user created is shown as it is named.
fn relative_to(root: &str, path: &str) -> Option<String> {
    let root = norm_path(root);
    let path_norm = norm_path(path);
    if root.is_empty() || path_norm == root {
        return None;
    }
    let prefix = format!("{root}/");
    if !path_norm.starts_with(&prefix) {
        return None;
    }
    let source = path.trim_end_matches(['/', '\\']);
    source
        .get(prefix.len()..)
        .map(|rest| rest.replace('\\', "/"))
}

/// The full path of the repository folder relative to the project folder.
/// The project folder itself is shown as `.`.
fn repo_relative(root: &str, repo: &str) -> String {
    relative_to(root, repo).unwrap_or_else(|| ".".into())
}

/// The git worktrees inside this folder. Only the repositories the IDE mapped
/// under the project root are listed: a repository that encloses the folder is
/// not one of its subprojects. The project root itself is the fallback when no
/// worktree is mapped, keeping single-repository projects unchanged.
fn discover_repos(project: &host::Project, root: &str) -> Vec<String> {
    let mut repos: Vec<String> = project
        .vcs_roots()
        .unwrap_or_default()
        .into_iter()
        .map(|path| path.trim_end_matches(['/', '\\']).to_owned())
        .filter(|path| is_inside(path, root))
        .collect();
    repos.sort_by_key(|path| repo_relative(root, path));
    repos.dedup_by(|left, right| same_path(left, right));
    if repos.is_empty() {
        repos.push(root.to_owned());
    }
    repos
}

/// The repository to show before the user chooses one: the folder itself when
/// it is a repository, otherwise the first subrepository by relative path.
fn default_repo(root: &str, repos: &[String]) -> String {
    repos
        .iter()
        .find(|repo| same_path(repo, root))
        .cloned()
        .or_else(|| repos.first().cloned())
        .unwrap_or_else(|| root.to_owned())
}

fn find_entry<'a>(entries: &'a [Entry], section: Section, path: &str) -> Option<&'a Entry> {
    entries.iter().find(|entry| {
        entry.path == path
            && match section {
                Section::Working => entry.working(),
                Section::Staged => entry.staged(),
            }
    })
}

fn required_path(action: &Action) -> Result<&str, Error> {
    action
        .path
        .as_deref()
        .ok_or_else(|| Error::Invalid("This action needs a file path.".into()))
}

/// The markup of a diff with the other word wrap setting.
///
/// The page toggles the class itself, so the markup the plugin remembers has
/// to be toggled too: otherwise the diff is sent again for nothing.
fn flip_word_wrap(html: &str) -> String {
    if html.contains(r#"class="diff wrap""#) {
        html.replace(r#"class="diff wrap""#, r#"class="diff""#)
    } else {
        html.replace(r#"class="diff""#, r#"class="diff wrap""#)
    }
}

/// Split the items of a group into chunks that fit in one message.
fn split_items(items: Vec<serde_json::Value>, limit: usize) -> Vec<Vec<serde_json::Value>> {
    let mut chunks: Vec<Vec<serde_json::Value>> = Vec::new();
    let mut current: Vec<serde_json::Value> = Vec::new();
    let mut size = 0;
    for item in items {
        let length = item.to_string().len();
        if !current.is_empty() && size + length > limit {
            chunks.push(std::mem::take(&mut current));
            size = 0;
        }
        size += length;
        current.push(item);
    }
    if !current.is_empty() || chunks.is_empty() {
        chunks.push(current);
    }
    chunks
}

/// Run the git part of an action. The caller records the commands afterwards.
fn run_git_action(
    git: &mut Git<'_>,
    action: &Action,
    message: &str,
    hide_whitespace: bool,
) -> Result<(), Error> {
    match action.id.as_str() {
        "refresh" => {}
        "switch-branch" => git.switch_branch(action.value.as_deref().unwrap_or(""))?,
        "pull" | "push" => {
            let strings = i18n::strings(&host::locale());
            let title = if action.id == "pull" {
                strings.pulling
            } else {
                strings.pushing
            };
            // A task raises this synchronous call's budget from 5s to 60s and
            // lets the user cancel the git process. It does not make the call
            // asynchronous: git still runs on this plugin's actor thread.
            let task = host::begin_task(title, true);
            task.report(0, None, Some(strings.task_starting));
            let selected = action.value.as_deref();
            let outcome = if action.id == "pull" {
                git.pull(selected)
            } else {
                git.push(selected)
            };
            if outcome.is_ok() && task.is_cancelled() {
                return Err(Error::Cancelled);
            }
            task.report(1, Some(1), Some(strings.task_done));
            outcome?;
        }
        "stage" => git.stage(&[required_path(action)?.to_owned()])?,
        "unstage" => git.unstage(&[required_path(action)?.to_owned()])?,
        "resolve-ours" | "resolve-theirs" => {
            let path = required_path(action)?;
            let conflicted =
                find_entry(&git.status()?, Section::Working, path).is_some_and(Entry::conflicted);
            if !conflicted {
                return Err(Error::Invalid("The file has no conflict.".into()));
            }
            git.resolve_conflict(path, action.id == "resolve-theirs")?;
        }
        "discard" => {
            let entries = git.status()?;
            let entry = find_entry(&entries, Section::Working, required_path(action)?)
                .ok_or_else(|| Error::NotFound("The file has no unstaged changes.".into()))?;
            git.discard(std::slice::from_ref(entry))?;
        }
        "stage-all" => git.stage_all()?,
        "unstage-all" => git.unstage_all()?,
        "discard-all" => {
            let entries = git.status()?;
            let working: Vec<Entry> = entries.into_iter().filter(Entry::working).collect();
            git.discard(&working)?;
        }
        "commit" => git.commit(message)?,
        "stage-hunk" | "stage-lines" | "discard-hunk" | "unstage-hunk" => {
            let section = action
                .section
                .ok_or_else(|| Error::Invalid("Missing section.".into()))?;
            let path = required_path(action)?;
            let hunk = action
                .hunk
                .ok_or_else(|| Error::Invalid("Missing hunk.".into()))?;
            let diff = git.diff(path, section, hide_whitespace)?;
            let patch = parse_patch(&diff);
            let selected: &[usize] = if action.id == "stage-lines" {
                &action.lines
            } else {
                &[]
            };
            let strings = i18n::strings(&host::locale());
            if action.id == "stage-lines" && selected.is_empty() {
                return Err(Error::Invalid(strings.select_lines_first.into()));
            }
            let built = build_partial_patch(&patch, 0, hunk, selected)
                .ok_or_else(|| Error::Invalid(strings.select_lines_first.into()))?;
            let patch_action = match action.id.as_str() {
                "stage-hunk" | "stage-lines" => PatchAction::Stage,
                "discard-hunk" => PatchAction::Discard,
                _ => PatchAction::Unstage,
            };
            git.apply_patch(patch_action, &built)?;
        }
        _ => {}
    }
    Ok(())
}

impl State {
    /// Read the repository for the view.
    ///
    /// The files and the branches are read again only when they can have
    /// changed: a click that only changes the view must not run `git status`
    /// over and over.
    fn snapshot(&mut self, git: &mut Git<'_>, repo: &str) -> Snapshot {
        let strings = i18n::strings(&host::locale());
        let mut failure = None;
        if self.files_dirty {
            let (entries, error) = match git.status() {
                Ok(entries) => (entries, None),
                Err(error) => (
                    Vec::new(),
                    Some(format!("{} {error}", strings.git_unavailable)),
                ),
            };
            self.entries = entries;
            failure = error;
            self.files_dirty = false;
        }
        if self.meta_dirty {
            self.branch = git.branch().unwrap_or_else(|_| "(unknown)".into());
            self.branches = git.branches().unwrap_or_default();
            self.remote_branches = git.remote_branches().unwrap_or_default();
            self.upstream = git.upstream().unwrap_or_default();
            self.author = git.author().unwrap_or_default();
            self.load_remote_branches(repo);
            self.meta_dirty = false;
        }

        // `vcs.read`: the commit the IDE is preparing right now.
        let mut included: Vec<String> = Vec::new();
        if let Ok(Some(draft)) = host::pending_commit() {
            // A draft prepared for another repository must not show up here.
            let owns_draft = draft.changes.is_empty()
                || draft.changes.iter().any(|change| {
                    change.repository.is_empty() || same_path(&change.repository, repo)
                });
            if owns_draft && self.message.is_empty() {
                self.message = draft.message;
            }
            // The draft belongs to the window's project, which can hold
            // several repositories. Only this repository's files count here.
            included = draft
                .changes
                .into_iter()
                .filter(|change| {
                    change.repository.is_empty() || same_path(&change.repository, repo)
                })
                .filter_map(|change| {
                    relative_to(repo, &change.path).or_else(|| {
                        // A draft can also name the file relative to the
                        // project rather than absolutely.
                        (!std::path::Path::new(&change.path).is_absolute())
                            .then(|| change.path.replace('\\', "/"))
                    })
                })
                .collect();
        }

        let entries = self.entries.clone();
        self.expanded
            .retain(|(section, path)| find_entry(&entries, *section, path).is_some());

        // A file tab shows only that file, so its diff is needed even when the
        // file is not expanded in the Summary list.
        let active_file = self
            .active_tab
            .split_once(':')
            .and_then(|(key, path)| {
                Section::from_key(key).map(|section| (section, path.to_owned()))
            })
            .filter(|(section, path)| find_entry(&entries, *section, path).is_some());
        let mut keys = self.expanded.clone();
        if let Some(key) = &active_file
            && !keys.contains(key)
        {
            keys.push(key.clone());
        }

        // One full diff per section replaces one `git diff` per expanded file:
        // at most two processes for any number of open files. The patch is
        // split by path and kept in the same cache the fingerprint uses.
        let mut cache = std::mem::take(&mut self.diffs);
        if self.diffs_dirty {
            cache.clear();
            self.diffs_dirty = false;
        }
        let missing: Vec<(Section, String)> = keys
            .iter()
            .filter(|(section, path)| !cache.iter().any(|(s, p, _)| s == section && p == path))
            .cloned()
            .collect();
        for section in [Section::Working, Section::Staged] {
            let wanted: Vec<String> = missing
                .iter()
                .filter(|(sec, _)| *sec == section)
                .map(|(_, path)| path.clone())
                .collect();
            if wanted.is_empty() {
                continue;
            }
            let diff = git
                .diff_all(section, self.hide_whitespace)
                .unwrap_or_default();
            let too_big = diff.len() > MAX_FULL_DIFF_BYTES;
            let files = if too_big {
                Vec::new()
            } else {
                parse_patch(&diff).files
            };
            // A patch with no `diff --git` header is a single-file fragment;
            // attribute it to the path that was asked for.
            let single = files.len() == 1 && patch_file_path(&files[0]).is_none();
            for path in wanted {
                let found = files
                    .iter()
                    .find(|file| patch_file_path(file).as_deref() == Some(path.as_str()))
                    .or_else(|| single.then_some(&files[0]));
                let patch = if too_big {
                    Patch {
                        files: Vec::new(),
                        oversized: true,
                    }
                } else {
                    match found {
                        None => Patch::default(),
                        Some(file) if file.byte_len() <= MAX_DIFF_BYTES => Patch {
                            files: vec![file.clone()],
                            oversized: false,
                        },
                        Some(_) => Patch {
                            files: Vec::new(),
                            oversized: true,
                        },
                    }
                };
                cache.push((section, path, patch));
            }
        }
        cache.retain(|(s, p, _)| keys.iter().any(|(ks, kp)| ks == s && kp == p));
        let patches: Vec<(Section, String, Patch)> = keys
            .iter()
            .filter_map(|(section, path)| {
                cache
                    .iter()
                    .find(|(s, p, _)| s == section && p == path)
                    .map(|(s, p, patch)| (*s, p.clone(), patch.clone()))
            })
            .collect();
        self.diffs = cache;
        Snapshot {
            entries,
            branch: self.branch.clone(),
            branches: self.branches.clone(),
            remote_branches: self.remote_branches.clone(),
            upstream: self.upstream.clone(),
            author: self.author.clone(),
            included,
            active_file,
            patches,
            failure,
        }
    }

    /// The parts of the view for a snapshot.
    fn regions(&self, snapshot: &Snapshot) -> ui::Regions {
        ui::render_regions(&RenderInput {
            strings: i18n::strings(&host::locale()),
            branch: &snapshot.branch,
            branches: &snapshot.branches,
            remote_branches: &snapshot.remote_branches,
            upstream: snapshot.upstream.as_deref(),
            pull_selection: self.pull_branch.as_deref(),
            push_selection: self.push_branch.as_deref(),
            author: &snapshot.author,
            entries: &snapshot.entries,
            active_tab: &self.active_tab,
            active_file: snapshot.active_file.clone(),
            expanded: &self.expanded,
            hide_whitespace: self.hide_whitespace,
            word_wrap: self.word_wrap,
            commands: &self.command_log,
            error: self.error.as_deref(),
        })
    }

    /// The counts shown in the status line of the tool window.
    fn status_line(&self, snapshot: &Snapshot) -> String {
        let strings = i18n::strings(&host::locale());
        let working = snapshot.entries.iter().filter(|e| e.working()).count();
        let staged = snapshot.entries.iter().filter(|e| e.staged()).count();
        format!(
            "{} {} · {} {} · {} {}",
            working,
            strings.working_directory,
            staged,
            strings.staged_files,
            snapshot.included.len(),
            strings.included_in_commit
        )
    }

    /// Remember the git commands that ran.
    fn record_commands(&mut self, commands: Vec<String>) {
        // Every git invocation is shown, including the reads behind a view.
        self.command_log.extend(commands);
        let excess = self.command_log.len().saturating_sub(COMMAND_LOG_LIMIT);
        if excess > 0 {
            self.command_log.drain(..excess);
        }
    }

    /// Run an action.
    ///
    /// Returns whether the page must be sent the new state: the actions that
    /// only change the view are handled by the page itself.
    fn apply_action(
        &mut self,
        sent: &mut Sent,
        action: &Action,
        ctx: &Invocation,
        repo: &str,
    ) -> Result<bool, Error> {
        // Actions that only change view state need no repository access.
        match action.id.as_str() {
            "toggle-all" => {
                let Some(section) = action.section else {
                    return Ok(false);
                };
                // The files of the section are known from the last read; the
                // status is read again when there was none yet.
                if self.entries.is_empty() {
                    let Some(project) = ctx.project() else {
                        return Ok(false);
                    };
                    let mut git = Git::new(&project, repo);
                    self.entries = git.status()?;
                    self.files_dirty = false;
                    self.record_commands(std::mem::take(&mut git.commands));
                }
                let paths: Vec<String> = self
                    .entries
                    .iter()
                    .filter(|entry| match section {
                        Section::Working => entry.working(),
                        Section::Staged => entry.staged(),
                    })
                    .map(|entry| entry.path.clone())
                    .collect();
                let all = !paths.is_empty()
                    && paths
                        .iter()
                        .all(|path| self.expanded.contains(&(section, path.clone())));
                if all {
                    self.expanded.retain(|(sec, _)| *sec != section);
                } else {
                    for path in &paths {
                        let key = (section, path.clone());
                        if !self.expanded.contains(&key) {
                            self.expanded.push(key);
                        }
                    }
                }
                // The page gets the new header and the diffs of the files.
                return Ok(true);
            }
            "expand" => {
                let Some(section) = action.section else {
                    return Ok(false);
                };
                let Ok(path) = required_path(action) else {
                    return Ok(false);
                };
                let key = (section, path.to_owned());
                match self.expanded.iter().position(|item| *item == key) {
                    Some(index) => {
                        self.expanded.remove(index);
                    }
                    None => {
                        self.expanded.push(key);
                    }
                }
                return Ok(true);
            }
            "expand-ctx" => {
                return self.expand_context(sent, action);
            }
            "hide-whitespace" => {
                self.hide_whitespace = !self.hide_whitespace;
                // The diffs are read again with the other whitespace.
                self.diffs_dirty = true;
                return Ok(true);
            }
            "word-wrap" => {
                self.word_wrap = !self.word_wrap;
                // The page toggles the class itself, so the markup that was
                // sent stays right and must not be sent again.
                for (_, _, _, html) in sent.inlines.iter_mut() {
                    *html = flip_word_wrap(html);
                }
                return Ok(false);
            }
            "ai-commit" => return self.generate_commit_message(action, ctx, repo),
            "copy" => {
                host::copy_to_clipboard(action.text.as_deref().unwrap_or(""))?;
                return Ok(false);
            }
            "open-in-editor" => {
                // The paths of the view are relative to the repository, not
                // to the folder that contains several repositories.
                let relative = required_path(action)?;
                let absolute = format!("{}/{}", repo.trim_end_matches(['/', '\\']), relative);
                let line = action.line.unwrap_or(1).saturating_sub(1);
                host::open_location(&absolute, line, 0)?;
                return Ok(false);
            }
            // The branch menu is opened by the page itself. A remote branch
            // choice is only persisted: the page already changed the select.
            "pull-branch" | "push-branch" => {
                self.save_action_branch(action, repo);
                return Ok(false);
            }
            "branches" => return Ok(false),
            _ => {}
        }

        let project = ctx
            .project()
            .ok_or_else(|| Error::Failed("Open a project first.".into()))?;
        self.save_action_branch(action, repo);
        let mut git = Git::new(&project, repo);
        let outcome = run_git_action(&mut git, action, &self.message, self.hide_whitespace);
        self.record_commands(std::mem::take(&mut git.commands));
        // A git action can have changed the repository even when the host
        // reports a failure or times out: a commit may land after the process
        // call returned. Never reuse the cached files or diffs in that case.
        *sent = Sent::default();
        self.files_dirty = true;
        self.meta_dirty = true;
        self.diffs_dirty = true;
        if action.id == "commit" && outcome.is_ok() {
            self.message.clear();
        }
        outcome?;
        Ok(true)
    }

    /// Send the unchanged lines of a hunk the page asks for.
    ///
    /// The collapsed context is not part of the diff: it is sent only when
    /// the user opens it, so a big diff stays small.
    fn expand_context(&mut self, sent: &mut Sent, action: &Action) -> Result<bool, Error> {
        let Some(section) = action.section else {
            return Ok(false);
        };
        let Some(path) = action.path.clone() else {
            return Ok(false);
        };
        let hunk = action.hunk.unwrap_or(0);
        let from = action.from.unwrap_or(0);
        let to = action.to.unwrap_or(0);
        if sent.has_context(section, &path, hunk, from, to) {
            return Ok(false);
        }
        let Some((_, _, patch)) = self
            .diffs
            .iter()
            .find(|(s, p, _)| *s == section && p == &path)
        else {
            return Ok(false);
        };
        let Some(file) = patch.files.first() else {
            return Ok(false);
        };
        let Some(hunk_data) = file.hunks.get(hunk) else {
            return Ok(false);
        };
        let options = ui::DiffOptions {
            strings: i18n::strings(&host::locale()),
            word_wrap: self.word_wrap,
        };
        let diff = FileDiff {
            section,
            path: path.as_str(),
            file,
        };
        let html = ui::render_context_lines(&options, &diff, hunk, hunk_data, from, to).concat();
        sent.set_context(section, &path, hunk, from, to);
        let payload = serde_json::json!({
            "t": "ctx",
            "sec": section.key(),
            "path": path,
            "hunk": hunk,
            "from": from,
            "to": to,
            "html": html,
        });
        host::post_view_message(VIEW, &payload.to_string())?;
        Ok(false)
    }
}

/// Send the content region: the summary with the groups, or the file a tab
/// shows.
///
/// The page patches its DOM, so only what changed is sent. The whole region
/// is sent again when the mode changes, because the page rebuilds it then.
fn push_content(
    state: &mut State,
    sent: &mut Sent,
    root: &str,
    snapshot: &Snapshot,
    regions: &ui::Regions,
) -> Result<(), Error> {
    if let Some(tab) = &regions.tab {
        if sent.mode != Some("tab") {
            *sent = Sent::default();
        }
        sent.mode = Some("tab");
        // The page rebuilds the region when another file is opened, so
        // the row is only sent again when it changed.
        let changed = match &sent.tab {
            Some((section, path, row)) => {
                *section != tab.section || path != &tab.path || row != &tab.row
            }
            None => true,
        };
        if changed {
            sent.tab = Some((tab.section, tab.path.clone(), tab.row.clone()));
            let payload = serde_json::json!({
                "t": "tab",
                "project": root,
                "key": state.active_tab.clone(),
                "sec": tab.section.key(),
                "path": tab.path,
                "row": tab.row,
            });
            host::post_view_message(VIEW, &payload.to_string())?;
        }
        let files = vec![(tab.section, tab.path.clone())];
        return push_inlines(state, sent, root, snapshot, &files);
    }

    if sent.mode != Some("summary") {
        *sent = Sent::default();
    }
    sent.mode = Some("summary");

    // The counts and the included paths are already shown by the group
    // headers and the status line, so the summary box is gone. An older page
    // may still have one: tell it once to drop the element.
    if !sent.summary_cleared {
        sent.summary_cleared = true;
        let payload = serde_json::json!({
            "t": "summary",
            "project": root,
            "html": "",
        });
        host::post_view_message(VIEW, &payload.to_string())?;
    }

    for group in &regions.groups {
        let files: GroupFiles = group
            .files
            .iter()
            .map(|file| (file.path.clone(), file.row.clone(), file.open))
            .collect();
        let head = group.head.clone();
        let changed = match sent.group(group.section) {
            Some(old) => *old != files,
            None => true,
        } || sent
            .groups
            .iter()
            .find(|(sec, _, _)| *sec == group.section)
            .map(|(_, old, _)| old != &head)
            .unwrap_or(true);
        if !changed {
            continue;
        }
        sent.set_group(group.section, head.clone(), files.clone());
        let items: Vec<serde_json::Value> = group
            .files
            .iter()
            .map(|file| {
                serde_json::json!({
                    "path": file.path,
                    "row": file.row,
                    "open": file.open,
                })
            })
            .collect();
        // A group with many files is split over several messages.
        let chunks = split_items(items, MESSAGE_LIMIT);
        let total = chunks.len();
        for (part, chunk) in chunks.into_iter().enumerate() {
            let payload = serde_json::json!({
                "t": "files",
                "project": root,
                "sec": group.section.key(),
                "head": head,
                "items": chunk,
                "part": part,
                "last": part + 1 == total,
            });
            host::post_view_message(VIEW, &payload.to_string())?;
        }
    }
    let files: Vec<(Section, String)> = snapshot
        .patches
        .iter()
        .map(|(section, path, _)| (*section, path.clone()))
        .collect();
    push_inlines(state, sent, root, snapshot, &files)
}

/// Send the diffs of the files that are shown.
///
/// A diff that did not change is not rendered again and not sent again, and a
/// diff that is too big for one message is split over several.
fn push_inlines(
    state: &State,
    sent: &mut Sent,
    root: &str,
    snapshot: &Snapshot,
    files: &[(Section, String)],
) -> Result<(), Error> {
    // The files that are not shown any more are forgotten, so their diff
    // is sent again when they are opened again.
    sent.inlines
        .retain(|(section, path, _, _)| files.contains(&(*section, path.clone())));

    for (section, path) in files {
        let Some((_, _, patch)) = snapshot
            .patches
            .iter()
            .find(|(s, p, _)| s == section && p == path)
        else {
            continue;
        };
        // The fingerprint says whether the diff changed: a diff that did not
        // change is not rendered again, which is what made a click slow.
        let fingerprint = patch.fingerprint();
        if sent.inline(*section, path) == Some(fingerprint) {
            continue;
        }
        let options = ui::DiffOptions {
            strings: i18n::strings(&host::locale()),
            word_wrap: state.word_wrap,
        };
        let fragments = if patch.oversized {
            vec![format!(
                r#"<div class="diff"><div class="diff-limit">{} <button data-act="open-in-editor" data-path="{}">{}</button></div></div>"#,
                ui::escape(options.strings.diff_too_large),
                ui::escape(path),
                ui::escape(options.strings.open_in_editor),
            )]
        } else {
            let file = FileDiff {
                section: *section,
                path: path.as_str(),
                file: patch.first(),
            };
            ui::render_inline_fragments(&options, &file)
        };
        let html = fragments.concat();
        sent.set_inline(*section, path, fingerprint, html);
        // The diff is new, so the context blocks of the file are gone: the
        // page asks for them again.
        sent.contexts
            .retain(|(s, p, _, _, _)| !(*s == *section && p == path));
        let payload = serde_json::json!({
            "t": "inline",
            "project": root,
            "sec": section.key(),
            "path": path,
            "open": true,
        });
        host::post_view_message(VIEW, &payload.to_string())?;
        let chunks = ui::pack_chunks(fragments, MESSAGE_LIMIT);
        let total = chunks.len();
        for (part, chunk) in chunks.into_iter().enumerate() {
            let payload = serde_json::json!({
                "t": "chunk",
                "project": root,
                "sec": section.key(),
                "path": path,
                "html": chunk,
                "part": part,
                "last": part + 1 == total,
            });
            host::post_view_message(VIEW, &payload.to_string())?;
        }
    }
    Ok(())
}

impl Merge {
    /// The project and the repository shown for this invocation.
    ///
    /// The worktrees are discovered once per project. A choice the user made
    /// is kept until a refresh finds different repositories.
    fn key_for(&mut self, ctx: &Invocation) -> Option<(String, String)> {
        let project = ctx.project()?;
        let root = project_root(&project);
        if !self.repos.contains_key(&root) {
            self.repos
                .insert(root.clone(), discover_repos(&project, &root));
        }
        let repos = self.repos.get(&root).cloned().unwrap_or_default();
        let chosen = self
            .selected
            .get(&root)
            .filter(|repo| repos.iter().any(|path| same_path(path, repo)))
            .cloned();
        let repo = match chosen {
            Some(repo) => repo,
            None => {
                let repo = default_repo(&root, &repos);
                self.selected.insert(root.clone(), repo.clone());
                repo
            }
        };
        Some((root, repo))
    }

    /// Remember the project and repository of this message.
    fn focus(&mut self, ctx: &Invocation) -> Option<(String, String)> {
        let key = self.key_for(ctx)?;
        self.current = Some(key.clone());
        Some(key)
    }

    /// Re-read the repository and send the new state to the page.
    ///
    /// Both the toolbar command and the button of the view use this path.
    /// Resetting only the page cache leaves the parsed status stale: a file
    /// staged and then edited stays out of the working group until `git
    /// status` runs again.
    fn refresh_state(&mut self, ctx: &Invocation) -> Result<(), Error> {
        if let Some(project) = ctx.project() {
            let root = project_root(&project);
            self.repos
                .insert(root.clone(), discover_repos(&project, &root));
        }
        if let Some(key) = self.focus(ctx) {
            let entry = self.projects.entry(key).or_default();
            entry.state.files_dirty = true;
            entry.state.meta_dirty = true;
            entry.state.diffs_dirty = true;
        }
        self.push_state(ctx)
    }

    /// Send the whole state to the page.
    ///
    /// The document of the view never changes, so the IDE keeps the frame
    /// instead of reloading it: the view updates in place and does not flash.
    fn push_state(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let strings = i18n::strings(&host::locale());
        let Some(project) = ctx.project() else {
            let payload = serde_json::json!({
                "t": "summary",
                "project": "",
                "html": format!(r#"<div class="empty">{}</div>"#, ui::escape(strings.no_project)),
            });
            host::post_view_message(VIEW, &payload.to_string())?;
            return Ok(());
        };
        let (root, repo) = self
            .key_for(ctx)
            .ok_or_else(|| Error::Failed("Open a project first.".into()))?;
        let repos = self
            .repos
            .get(&root)
            .cloned()
            .unwrap_or_else(|| vec![repo.clone()]);
        let options: Vec<(String, String)> = repos
            .iter()
            .map(|path| (repo_relative(&root, path), path.clone()))
            .collect();
        let label = repo_relative(&root, &repo);
        let repo_menu = ui::render_repo_menu(&options, &label);
        let entry = self
            .projects
            .entry((root.clone(), repo.clone()))
            .or_default();
        let mut git = Git::new(&project, &repo);
        let snapshot = entry.state.snapshot(&mut git, &repo);
        if let Some(failure) = &snapshot.failure {
            entry.state.error = Some(failure.clone());
        }

        // Seed the log once with the reads that built the first view. Action
        // commands are appended afterwards and stay visible across refreshes.
        let read_commands = std::mem::take(&mut git.commands);
        if entry.state.command_log.is_empty() {
            entry.state.record_commands(read_commands);
        }

        let regions = entry.state.regions(&snapshot);
        let payload = serde_json::json!({
            "t": "state",
            "project": root,
            "repo": label.clone(),
            "repo_label": label,
            "repo_menu": repo_menu,
            "tab": entry.state.active_tab.clone(),
            "branch": regions.branch,
            "branch_menu": regions.branch_menu,
            "pull_menu": regions.pull_menu,
            "push_menu": regions.push_menu,
            "push_disabled": regions.push_disabled,
            "ctx": regions.ctx,
            "tabs": regions.tabs,
            "commit": regions.commit,
            "status": regions.status,
            "cmdlog": regions.cmdlog,
            "author": regions.author,
            "message": entry.state.message.clone(),
            "included": snapshot.included.len(),
        });
        host::post_view_message(VIEW, &payload.to_string())?;

        // The content region: the summary with the groups, or the file a tab
        // shows. Only the parts that changed are sent.
        push_content(
            &mut entry.state,
            &mut entry.sent,
            &root,
            &snapshot,
            &regions,
        )?;

        // The status line of the tool window shows the counts. Asking for a
        // new render is safe: the document is the same, so the IDE keeps the
        // frame and the view does not flash.
        let status = entry.state.status_line(&snapshot);
        if status != entry.state.status {
            entry.state.status = status;
            host::refresh_view(VIEW);
        }
        Ok(())
    }
}

impl Plugin for Merge {
    fn run_command(
        &mut self,
        id: &str,
        ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "refresh" => {
                self.refresh_state(ctx)?;
                Ok(Some("Merge refreshed.".into()))
            }
            "open" => {
                host::reveal_view(VIEW)?;
                // Revealing an already mounted frame does not reload it.
                // Reread the repository and send a fresh state, just like the
                // toolbar's Refresh button.
                self.refresh_state(ctx)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        if !self.view_ready {
            return;
        }
        // The repository changed outside the plugin: the files and the diffs
        // must be read again, so the panel does not show a stale list.
        let repository_changed = events.iter().any(|event| {
            matches!(
                event,
                Event::VcsChanged(_) | Event::FileSaved(_) | Event::FilesChanged(_)
            )
        });
        if !repository_changed {
            return;
        }
        if let Some(key) = self.focus(ctx) {
            let entry = self.projects.entry(key).or_default();
            entry.state.files_dirty = true;
            entry.state.diffs_dirty = true;
            // The branch and the author change only when the repository
            // itself changed.
            if events
                .iter()
                .any(|event| matches!(event, Event::VcsChanged(_)))
            {
                entry.state.meta_dirty = true;
            }
        }
        // The state is sent to the page: the frame stays, so the view
        // updates in place instead of flashing.
        let _ = self.push_state(ctx);
    }
}

impl Views for Merge {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        ctx: &Invocation,
    ) -> Result<View, Error> {
        if view != VIEW {
            return Err(Error::NotFound(format!("view {view}")));
        }
        let strings = i18n::strings(&host::locale());
        // The document names the project: the messages of the IDE go to every
        // window, so the page has to know which ones belong to it.
        let root = root_of(ctx).unwrap_or_default();
        // The document is the same for every state of the repository: the IDE
        // keys the frame by its document, so a changed document reloads the
        // frame and the view flashes. The state is sent as a message instead.
        let html = ui::shell(strings, &root);
        let key = self.key_for(ctx);
        let status = key
            .and_then(|key| {
                self.projects
                    .get(&key)
                    .map(|project| project.state.status.clone())
            })
            .unwrap_or_default();
        Ok(View::new(Body::Html(html))
            .button(Button::new("refresh", strings.refresh).icon("refresh"))
            .status(&status))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view != VIEW {
            return Ok(());
        }
        match event {
            ViewEvent::Button(id) if id == "refresh" => self.refresh_state(ctx)?,
            ViewEvent::Message(raw) => {
                let Some(message) = protocol::parse(&raw) else {
                    return Ok(());
                };
                match message {
                    // The frame is ready and asks for the state.
                    Message::Ready => {
                        self.view_ready = true;
                        // The page is new, so it needs everything again,
                        // including a fresh read of the repository.
                        if let Some(key) = self.focus(ctx) {
                            self.projects.entry(key).or_default().sent = Sent::default();
                        }
                        self.refresh_state(ctx)?;
                    }
                    // Typing must not re-render: that would drop keyboard focus.
                    Message::Text(text) => {
                        // The project is remembered, so a keystroke does not
                        // ask the host for it.
                        let key = match self.current.clone() {
                            Some(key) => key,
                            None => match self.focus(ctx) {
                                Some(key) => key,
                                None => return Ok(()),
                            },
                        };
                        self.projects.entry(key).or_default().state.message = text;
                    }
                    Message::Tab { key: tab } => {
                        if let Some(key) = self.focus(ctx) {
                            self.projects.entry(key).or_default().state.active_tab = tab;
                        }
                        self.push_state(ctx)?;
                    }
                    Message::Select { section, path } => {
                        if let Some(key) = self.focus(ctx) {
                            self.projects.entry(key).or_default().state.active_tab =
                                format!("{}:{}", section.key(), path);
                        }
                        self.push_state(ctx)?;
                    }
                    Message::Action(action) => {
                        let request = action.request.clone();
                        let Some(key) = self.focus(ctx) else {
                            return Ok(());
                        };
                        let (root, repo) = key.clone();
                        if action.id == "switch-repo" {
                            // The page names a repository by its path relative
                            // to the folder. Only one we discovered is valid.
                            let chosen = action.value.clone().unwrap_or_default();
                            let allowed = self.repos.get(&root).cloned().unwrap_or_default();
                            let match_repo = allowed
                                .iter()
                                .find(|path| repo_relative(&root, path) == chosen)
                                .cloned();
                            let pushed = if let Some(chosen_path) = match_repo {
                                let next = (root.clone(), chosen_path.clone());
                                self.selected.insert(root.clone(), chosen_path);
                                {
                                    let entry = self.projects.entry(next).or_default();
                                    entry.state.files_dirty = true;
                                    entry.state.meta_dirty = true;
                                    entry.state.diffs_dirty = true;
                                    entry.sent = Sent::default();
                                }
                                self.push_state(ctx)
                            } else {
                                if let Some(entry) = self.projects.get_mut(&key) {
                                    entry.state.error = Some(
                                        i18n::strings(&host::locale()).unknown_repository.into(),
                                    );
                                }
                                self.push_state(ctx)
                            };
                            if let Some(request) = request {
                                let payload = serde_json::json!({
                                    "t": "done",
                                    "project": root,
                                    "request": request,
                                });
                                let _ = host::post_view_message(VIEW, &payload.to_string());
                            }
                            pushed?;
                            return Ok(());
                        }
                        let outcome = {
                            let entry = self.projects.entry(key.clone()).or_default();
                            entry.state.message = action.message.clone();
                            entry.state.error = None;
                            entry
                                .state
                                .apply_action(&mut entry.sent, &action, ctx, &repo)
                        };
                        // The actions that only change the view are handled in
                        // the page; the others changed the repository, so the
                        // state is sent again instead of reloading the frame.
                        let needs_state = match outcome {
                            Ok(needs) => needs,
                            Err(error) => {
                                if let Some(entry) = self.projects.get_mut(&key) {
                                    entry.state.error = Some(error.to_string());
                                }
                                true
                            }
                        };
                        let pushed = if needs_state {
                            self.push_state(ctx)
                        } else {
                            Ok(())
                        };
                        // The page waits for git: tell it when the action is
                        // over, also when it failed.
                        if let Some(request) = request {
                            let payload = serde_json::json!({
                                "t": "done",
                                "project": root,
                                "request": request,
                            });
                            let _ = host::post_view_message(VIEW, &payload.to_string());
                        }
                        pushed?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    }
}

register_plugin!(Merge, views);

#[cfg(test)]
mod tests {
    use super::*;
    use openidea_plugin::mock::MockHost;
    use openidea_plugin::{CommitChange, CommitDraft, ProcessOutput, RepositoryInfo};
    use std::sync::{Arc, Mutex};

    const PATCH: &str = concat!(
        "diff --git a/README.md b/README.md\n",
        "--- a/README.md\n",
        "+++ b/README.md\n",
        "@@ -1,2 +1,2 @@\n",
        " context\n",
        "-old\n",
        "+new\n",
    );

    /// A patch with a run of unchanged lines, so the context is collapsed.
    const PATCH_WITH_CONTEXT: &str = concat!(
        "diff --git a/README.md b/README.md\n",
        "--- a/README.md\n",
        "+++ b/README.md\n",
        "@@ -1,8 +1,8 @@\n",
        " c1\n",
        " c2\n",
        " c3\n",
        " c4\n",
        " c5\n",
        "-old\n",
        "+new\n",
    );

    /// A full diff with two named files, as one `git diff` call returns.
    const FULL_DIFF: &str = concat!(
        "diff --git a/README.md b/README.md\n",
        "--- a/README.md\n",
        "+++ b/README.md\n",
        "@@ -1 +1 @@\n",
        "-old\n",
        "+new\n",
        "diff --git a/lib.rs b/lib.rs\n",
        "--- a/lib.rs\n",
        "+++ b/lib.rs\n",
        "@@ -1 +1 @@\n",
        "-before\n",
        "+after\n",
    );

    /// Skip the `-C <worktree>` the plugin prefixes to every git command.
    fn git_args(args: &[String]) -> &[String] {
        if args.first().map(String::as_str) == Some("-C") {
            &args[2..]
        } else {
            args
        }
    }

    fn install_git_mock() -> MockHost {
        install_git_mock_with(PATCH)
    }

    /// A mock host whose `git diff` returns the given patch.
    fn install_git_mock_with(diff: &str) -> MockHost {
        let diff = diff.to_owned();
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "vcs.read",
            "events",
            "process:git",
            "storage",
            "clipboard",
            "process:claude",
            "process:codex",
        ]);
        host.on_process("git", move |args, _| {
            let args = git_args(&args);
            let output = match args.first().map(String::as_str) {
                Some("status") => " M README.md\0M  lib.rs\0".to_owned(),
                Some("rev-parse") => {
                    if args.iter().any(|arg| arg.as_str() == "@{upstream}") {
                        "origin/master\n".to_owned()
                    } else {
                        "master\n".to_owned()
                    }
                }
                Some("for-each-ref") => {
                    if args.iter().any(|arg| arg.as_str() == "refs/remotes/") {
                        "origin/main\norigin/master\nupstream/feature\n".to_owned()
                    } else {
                        "main\nmaster\n".to_owned()
                    }
                }
                Some("var") => "fanjx <f@example.com> 1700000000 +0000\n".to_owned(),
                Some("diff") => diff.clone(),
                _ => String::new(),
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: output,
                stderr: String::new(),
            })
        });
        host
    }

    /// A mock host whose `git status` can change between reads.
    fn install_git_mock_with_status(status: Arc<Mutex<String>>) -> MockHost {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "vcs.read",
            "events",
            "process:git",
            "storage",
            "clipboard",
            "process:claude",
            "process:codex",
        ]);
        host.on_process("git", move |args, _| {
            let args = git_args(&args);
            let output = match args.first().map(String::as_str) {
                Some("status") => status.lock().unwrap().clone(),
                Some("rev-parse") => {
                    if args.iter().any(|arg| arg.as_str() == "@{upstream}") {
                        "origin/master\n".to_owned()
                    } else {
                        "master\n".to_owned()
                    }
                }
                Some("for-each-ref") => {
                    if args.iter().any(|arg| arg.as_str() == "refs/remotes/") {
                        "origin/main\norigin/master\nupstream/feature\n".to_owned()
                    } else {
                        "main\nmaster\n".to_owned()
                    }
                }
                Some("var") => "fanjx <f@example.com> 1700000000 +0000\n".to_owned(),
                Some("diff") => PATCH.to_owned(),
                _ => String::new(),
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: output,
                stderr: String::new(),
            })
        });
        host
    }

    /// A mock host with fixed `git status` and `git diff` output.
    fn install_git_mock_with_status_and_diff(status: &str, diff: &str) -> MockHost {
        let status = status.to_owned();
        let diff = diff.to_owned();
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "vcs.read",
            "events",
            "process:git",
            "storage",
            "clipboard",
            "process:claude",
            "process:codex",
        ]);
        host.on_process("git", move |args, _| {
            let args = git_args(&args);
            let output = match args.first().map(String::as_str) {
                Some("status") => status.clone(),
                Some("rev-parse") => {
                    if args.iter().any(|arg| arg.as_str() == "@{upstream}") {
                        "origin/master\n".to_owned()
                    } else {
                        "master\n".to_owned()
                    }
                }
                Some("for-each-ref") => {
                    if args.iter().any(|arg| arg.as_str() == "refs/remotes/") {
                        "origin/main\norigin/master\nupstream/feature\n".to_owned()
                    } else {
                        "main\nmaster\n".to_owned()
                    }
                }
                Some("var") => "fanjx <f@example.com> 1700000000 +0000\n".to_owned(),
                Some("diff") => diff.clone(),
                _ => String::new(),
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: output,
                stderr: String::new(),
            })
        });
        host
    }

    /// The paths the page currently has in a file group.
    fn paths_in_group(host: &MockHost, section: &str) -> Vec<String> {
        messages(host, "files")
            .into_iter()
            .filter(|message| message["sec"] == section)
            .last()
            .and_then(|message| message["items"].as_array().cloned())
            .map(|items| {
                items
                    .iter()
                    .filter_map(|item| item["path"].as_str().map(str::to_owned))
                    .collect()
            })
            .unwrap_or_default()
    }

    fn html_of(view: View) -> String {
        match view.body {
            Body::Html(html) => html,
            other => panic!("expected HTML body, got {other:?}"),
        }
    }

    /// The key of the default repository of a project in the mock.
    fn key(root: &str) -> (String, String) {
        (root.to_owned(), root.to_owned())
    }

    /// The state of the project the mock is in.
    fn state_of(plugin: &Merge) -> &State {
        &plugin
            .projects
            .get(&key("/project"))
            .expect("the state of the project")
            .state
    }

    /// The last message the plugin posted to the view.
    fn last_message(host: &MockHost, kind: &str) -> serde_json::Value {
        messages(host, kind)
            .pop()
            .unwrap_or(serde_json::Value::Null)
    }

    /// Every message of a kind the plugin posted to the view.
    fn messages(host: &MockHost, kind: &str) -> Vec<serde_json::Value> {
        let needle = format!("\"t\":\"{kind}\"");
        host.view_messages()
            .into_iter()
            .filter(|(view, _)| view == VIEW)
            .map(|(_, text)| text)
            .filter(|text| text.contains(&needle))
            .map(|text| serde_json::from_str(&text).unwrap())
            .collect()
    }

    /// The raw text of every message of a kind the plugin posted.
    fn message_texts(host: &MockHost, kind: &str) -> Vec<String> {
        let needle = format!("\"t\":\"{kind}\"");
        host.view_messages()
            .into_iter()
            .filter(|(view, _)| view == VIEW)
            .map(|(_, text)| text)
            .filter(|text| text.contains(&needle))
            .collect()
    }

    /// How often `git diff` ran.
    fn diff_runs(host: &MockHost) -> usize {
        host.process_runs()
            .iter()
            .filter(|run| git_args(&run.args).first().map(String::as_str) == Some("diff"))
            .count()
    }

    /// How often `git status` ran.
    fn status_runs(host: &MockHost) -> usize {
        host.process_runs()
            .iter()
            .filter(|run| git_args(&run.args).first().map(String::as_str) == Some("status"))
            .count()
    }

    fn action(raw: &str) -> ViewEvent {
        ViewEvent::Message(raw.into())
    }

    #[test]
    fn renders_branch_controls_badges_and_empty_diffs() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        let html = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        assert!(html.contains("data-branches"));
        assert!(html.contains("data-act=\"pull\""));
        assert!(html.contains("id=\"content\""));
        assert!(
            !html.contains("Working Directory"),
            "the document holds no state, so the frame is never reloaded"
        );

        // The page asks for the state once it is ready.
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let state = last_message(&host, "state");
        for key in [
            "tab",
            "branch",
            "branch_menu",
            "ctx",
            "tabs",
            "commit",
            "status",
            "cmdlog",
            "author",
            "message",
        ] {
            assert!(state.get(key).is_some(), "the state has no {key}");
        }
        assert_eq!(state["branch"].as_str(), Some("master"));
        assert!(state["tabs"].as_str().unwrap().contains(">M<"));
        assert!(state["tabs"].as_str().unwrap().contains(">S<"));
        assert!(state["commit"].as_str().unwrap().contains("Commit 1 file"));
        assert!(
            state["cmdlog"]
                .as_str()
                .unwrap()
                .contains("git -C /project status --porcelain=v1")
        );
        // The content region comes in its own messages, so a click does not
        // rebuild the page.
        let summary = last_message(&host, "summary");
        assert!(summary["html"].as_str().is_some());
        assert!(
            messages(&host, "chunk").is_empty(),
            "no inline diff until expanded"
        );
    }

    #[test]
    fn remote_branch_choices_are_saved_per_repository_and_branch() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"pull-branch","value":"upstream/feature","msg":""}"#),
                &ctx,
            )
            .unwrap();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"push-branch","value":"origin/main","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let storage = host.storage();
        assert_eq!(
            storage
                .get(&remote_branch_key("pull", "/project", "master"))
                .map(String::as_str),
            Some("upstream/feature")
        );
        assert_eq!(
            storage
                .get(&remote_branch_key("push", "/project", "master"))
                .map(String::as_str),
            Some("origin/main")
        );

        // A new plugin instance is a new session: the restored choice wins
        // over the upstream and same-name defaults.
        let mut reopened = Merge::default();
        reopened
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let state = last_message(&host, "state");
        assert!(
            state["pull_menu"]
                .as_str()
                .unwrap()
                .contains("<option value=\"upstream/feature\" selected>")
        );
        assert!(
            state["push_menu"]
                .as_str()
                .unwrap()
                .contains("<option value=\"origin/main\" selected>")
        );
    }

    #[test]
    fn remote_branch_menus_are_sent_to_the_page() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let state = last_message(&host, "state");
        let pull = state["pull_menu"].as_str().expect("the pull menu");
        let push = state["push_menu"].as_str().expect("the push menu");
        for menu in [pull, push] {
            assert!(menu.contains("origin/main"));
            assert!(menu.contains("origin/master"));
            assert!(menu.contains("upstream/feature"));
        }
        assert!(pull.contains("<option value=\"origin/master\" selected>"));
        assert!(push.contains("<option value=\"origin/master\" selected>"));
        assert_eq!(state["push_disabled"].as_bool(), Some(false));
    }

    #[test]
    fn the_frame_is_never_reloaded() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        let first = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        for raw in [
            r#"{"t":"tab","key":"wd:README.md"}"#,
            r#"{"t":"act","id":"stage","path":"README.md","msg":""}"#,
            r#"{"t":"act","id":"commit","msg":"ship"}"#,
            r#"{"t":"act","id":"pull","msg":""}"#,
        ] {
            plugin.handle(VIEW, action(raw), &ctx).unwrap();
        }
        let last = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        assert_eq!(
            first, last,
            "the document never changes, so the IDE keeps the frame"
        );
    }

    #[test]
    fn typing_does_not_send_anything_and_vcs_changes_send_the_state() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"msg","v":"hello"}"#), &ctx)
            .unwrap();
        assert!(host.view_messages().is_empty());
        assert_eq!(state_of(&plugin).message, "hello");

        // The view is not open yet, so nothing is sent.
        plugin.handle_events(&[Event::VcsChanged("/project".into())], &ctx);
        assert!(host.view_messages().is_empty());

        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let before = host.view_messages().len();
        plugin.handle_events(&[Event::VcsChanged("/project".into())], &ctx);
        assert!(
            host.view_messages().len() > before,
            "a change of the repository sends the new state"
        );
    }

    #[test]
    fn triangle_expands_inline_without_changing_the_tab() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":"draft"}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            state_of(&plugin).active_tab,
            "summary",
            "expanding never switches tabs"
        );
        assert_eq!(
            state_of(&plugin).expanded,
            vec![(Section::Working, "README.md".to_owned())]
        );
        let inline = last_message(&host, "inline");
        assert_eq!(inline["path"].as_str(), Some("README.md"));
        assert_eq!(inline["open"].as_bool(), Some(true));
        let html: String = messages(&host, "chunk")
            .iter()
            .map(|chunk| chunk["html"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert!(html.contains("data-act=\"stage-hunk\""));
        assert!(html.contains("data-act=\"stage-lines\""));
        assert!(html.contains("class=\"dl add\""));
    }

    #[test]
    fn commit_clears_the_message() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"commit","msg":"ship it"}"#),
                &ctx,
            )
            .unwrap();
        assert!(state_of(&plugin).message.is_empty());
        assert!(
            host.process_runs()
                .iter()
                .any(|run| git_args(&run.args).first().map(String::as_str) == Some("commit"))
        );
    }

    #[test]
    fn ai_commit_fills_the_composer_from_the_staged_diff() {
        let host = install_git_mock();
        host.set_setting("backend", "\"claude\"");
        host.set_setting("claudeModel", "\"haiku\"");
        host.on_process("git", move |args, _| {
            let args = git_args(&args);
            let output = match args.first().map(String::as_str) {
                Some("status") => "M  README.md\0".to_owned(),
                Some("rev-parse") => "master\n".to_owned(),
                Some("for-each-ref") => String::new(),
                Some("var") => "Test <test@example.com>\n".to_owned(),
                Some("diff") => PATCH.to_owned(),
                _ => String::new(),
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: output,
                stderr: String::new(),
            })
        });
        host.on_process("claude", |args, stdin| {
            assert_eq!(args.first().map(String::as_str), Some("-p"));
            assert!(args.iter().any(|arg| arg == "--strict-mcp-config"));
            assert!(args.iter().any(|arg| arg == "--model=haiku"));
            assert!(stdin.unwrap_or_default().contains("+new"));
            Ok(ProcessOutput {
                status: Some(0),
                stdout: "```\nfix: update readme\n```\n".to_owned(),
                stderr: String::new(),
            })
        });

        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"ai-commit","msg":"readme hint"}"#),
                &ctx,
            )
            .unwrap();

        assert_eq!(state_of(&plugin).message, "fix: update readme");
        assert!(
            host.process_runs()
                .iter()
                .any(|run| run.program == "claude")
        );
    }

    #[test]
    fn git_actions_resend_the_file_lists() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        for id in ["commit", "push", "pull"] {
            let before = messages(&host, "files").len();
            let raw = format!(r#"{{"t":"act","id":"{id}","msg":"m"}}"#);
            plugin.handle(VIEW, action(&raw), &ctx).unwrap();
            let fresh = &messages(&host, "files")[before..];
            assert!(
                fresh.iter().any(|m| m["sec"].as_str() == Some("wd")),
                "{id} must refresh the working directory"
            );
            assert!(
                fresh.iter().any(|m| m["sec"].as_str() == Some("staged")),
                "{id} must refresh the staged files"
            );
        }
    }

    #[test]
    fn staging_selected_lines_uses_git_apply_cached() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"stage-lines","sec":"wd","path":"README.md","hunk":0,"lines":[2],"msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert!(state_of(&plugin).error.is_none());
        assert!(host.process_runs().iter().any(|run| {
            git_args(&run.args).first().map(String::as_str) == Some("apply")
                && run.args.iter().any(|a| a == "--cached")
        }));
    }

    #[test]
    fn branch_switch_pull_and_push_run_git() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        for raw in [
            r#"{"t":"act","id":"branches","msg":""}"#,
            r#"{"t":"act","id":"switch-branch","value":"main","msg":""}"#,
            r#"{"t":"act","id":"pull","msg":""}"#,
            r#"{"t":"act","id":"push","value":"origin/main","msg":""}"#,
        ] {
            plugin.handle(VIEW, action(raw), &ctx).unwrap();
        }
        let runs = host.process_runs();
        for expected in ["switch", "pull", "push"] {
            assert!(
                runs.iter()
                    .any(|run| git_args(&run.args).first().map(String::as_str) == Some(expected)),
                "missing {expected}"
            );
        }
    }

    #[test]
    fn push_without_a_matching_remote_branch_requires_an_explicit_choice() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "vcs.read",
            "events",
            "process:git",
            "storage",
            "clipboard",
            "process:claude",
            "process:codex",
        ]);
        host.on_process("git", move |args, _| {
            let args = git_args(&args);
            let output = match args.first().map(String::as_str) {
                Some("status") => String::new(),
                Some("rev-parse") => {
                    if args.iter().any(|arg| arg.as_str() == "@{upstream}") {
                        "origin/main\n".to_owned()
                    } else {
                        "feature/new\n".to_owned()
                    }
                }
                Some("for-each-ref") => {
                    if args.iter().any(|arg| arg.as_str() == "refs/remotes/") {
                        "origin/main\n".to_owned()
                    } else {
                        "main\n".to_owned()
                    }
                }
                Some("var") => "fanjx <f@example.com> 1700000000 +0000\n".to_owned(),
                _ => String::new(),
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: output,
                stderr: String::new(),
            })
        });
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let state = last_message(&host, "state");
        assert_eq!(state["push_disabled"].as_bool(), Some(true));
        let menu = state["push_menu"].as_str().unwrap();
        assert!(menu.contains(
            "<option value=\"\" selected disabled>Choose a remote branch first</option>"
        ));
        assert!(
            !menu.contains("value=\"origin/main\" selected"),
            "an unrelated remote branch must not be the default push target"
        );

        plugin
            .handle(VIEW, action(r#"{"t":"act","id":"push","msg":""}"#), &ctx)
            .unwrap();
        assert!(
            state_of(&plugin)
                .error
                .as_deref()
                .unwrap()
                .contains("Choose a remote branch first"),
            "an explicit destination is required"
        );
        assert!(
            !host
                .process_runs()
                .iter()
                .any(|run| git_args(&run.args).first().map(String::as_str) == Some("push")),
            "no push command ran"
        );
    }

    #[test]
    fn a_chosen_remote_branch_is_used_for_pull_and_push() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"pull","value":"upstream/feature","msg":""}"#),
                &ctx,
            )
            .unwrap();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"push","value":"origin/main","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let runs = host.process_runs();
        assert!(runs.iter().any(|run| {
            let args: Vec<&str> = git_args(&run.args).iter().map(String::as_str).collect();
            args == vec!["pull", "--no-rebase", "upstream", "feature"]
        }));
        assert!(runs.iter().any(|run| {
            let args: Vec<&str> = git_args(&run.args).iter().map(String::as_str).collect();
            args == vec!["push", "origin", "HEAD:main"]
        }));
    }

    #[test]
    fn commands_reveal_and_refresh_the_view() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin.run_command("open", &ctx, None).unwrap();
        assert_eq!(host.revealed_views(), vec![VIEW]);
        assert!(
            last_message(&host, "state")["tab"].is_string(),
            "opening the view sends a fresh state to the page"
        );
        plugin.run_command("refresh", &ctx, None).unwrap();
        assert!(
            last_message(&host, "state")["tab"].is_string(),
            "the refresh sends the state to the page"
        );
        assert!(
            last_message(&host, "summary")["html"].is_string(),
            "the refresh sends the content to the page"
        );
    }

    #[test]
    fn draft_message_prefills_the_composer() {
        let host = install_git_mock();
        host.set_commit_draft(Some(CommitDraft {
            revision: 3,
            message: "Add index to readme".into(),
            amend: false,
            changes: vec![CommitChange {
                path: "lib.rs".into(),
                ..CommitChange::default()
            }],
        }));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let state = last_message(&host, "state");
        assert!(
            state["message"]
                .as_str()
                .unwrap()
                .contains("Add index to readme")
        );
    }

    #[test]
    fn a_file_tab_shows_only_the_files_content() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"tab","key":"wd:README.md"}"#), &ctx)
            .unwrap();
        let tab = last_message(&host, "tab");
        assert_eq!(tab["key"].as_str(), Some("wd:README.md"));
        let row = tab["row"].as_str().unwrap();
        assert!(!row.contains("Working Directory"));
        assert!(!row.contains("Staged Files"));
        assert!(!row.contains("data-act=\"toggle-all\""));
        assert!(row.contains("README.md"));
        // The diff of the file comes in its own messages.
        let html: String = messages(&host, "chunk")
            .iter()
            .map(|chunk| chunk["html"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert!(html.contains("data-act=\"stage-hunk\""));
    }

    #[test]
    fn group_triangle_expands_and_collapses_every_file() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"toggle-all","sec":"wd","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            state_of(&plugin).expanded,
            vec![(Section::Working, "README.md".to_owned())]
        );
        let inline = last_message(&host, "inline");
        assert_eq!(inline["open"].as_bool(), Some(true));
        assert!(
            messages(&host, "chunk").iter().any(|chunk| chunk["html"]
                .as_str()
                .unwrap_or_default()
                .contains("stage-hunk")),
            "the diff of every file of the group is sent"
        );
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"toggle-all","sec":"wd","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert!(state_of(&plugin).expanded.is_empty());
    }

    #[test]
    fn a_big_diff_is_split_over_several_messages() {
        let mut diff = String::from("@@ -1 +1 @@\n");
        for line in 0..60_000 {
            diff.push_str(&format!("+line {line} of a very long file\n"));
        }
        let host = install_git_mock_with(&diff);
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let chunks = message_texts(&host, "chunk");
        assert!(chunks.len() > 1, "the diff is split over several messages");
        for text in &chunks {
            assert!(
                text.len() < 8 << 20,
                "every message fits the size the IDE allows"
            );
        }
        let parts = messages(&host, "chunk");
        let total = parts.len();
        for (index, chunk) in parts.iter().enumerate() {
            assert_eq!(
                chunk["part"].as_u64(),
                Some(index as u64),
                "the chunks keep their order"
            );
            assert_eq!(
                chunk["last"].as_bool(),
                Some(index + 1 == total),
                "only the final chunk closes the diff"
            );
        }
        let html: String = messages(&host, "chunk")
            .iter()
            .map(|chunk| chunk["html"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert!(html.contains("59999"), "the whole diff is sent");
    }

    #[test]
    fn a_click_does_not_send_the_diff_again() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let before = messages(&host, "chunk").len();
        assert!(before > 0, "the diff was sent");
        // Another tab is opened: the diff that did not change is not sent
        // again.
        plugin
            .handle(VIEW, action(r#"{"t":"tab","key":"summary"}"#), &ctx)
            .unwrap();
        assert_eq!(
            messages(&host, "chunk").len(),
            before,
            "a diff that did not change is not sent again"
        );
    }

    #[test]
    fn a_click_does_not_read_the_diff_again() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let before = diff_runs(&host);
        plugin
            .handle(VIEW, action(r#"{"t":"tab","key":"summary"}"#), &ctx)
            .unwrap();
        assert_eq!(
            diff_runs(&host),
            before,
            "the diff of a file that did not change is not read again"
        );
    }

    #[test]
    fn a_click_does_not_read_the_status_again() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let before = status_runs(&host);
        plugin
            .handle(VIEW, action(r#"{"t":"tab","key":"summary"}"#), &ctx)
            .unwrap();
        assert_eq!(
            status_runs(&host),
            before,
            "the files of a repository that did not change are not read again"
        );
    }

    #[test]
    fn the_refresh_reads_the_repository_again() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let before = status_runs(&host);
        plugin.run_command("refresh", &ctx, None).unwrap();
        assert!(
            status_runs(&host) > before,
            "the refresh reads the files again"
        );
    }

    #[test]
    fn the_word_wrap_toggle_does_not_send_the_diff_again() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let before = messages(&host, "chunk").len();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"word-wrap","msg":""}"#),
                &ctx,
            )
            .unwrap();
        plugin.run_command("refresh", &ctx, None).unwrap();
        assert_eq!(
            messages(&host, "chunk").len(),
            before,
            "the page toggles the class itself, so the diff is not sent again"
        );
    }

    #[test]
    fn a_collapsed_file_gets_its_diff_again() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        let expand = r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#;
        plugin.handle(VIEW, action(expand), &ctx).unwrap();
        let first = messages(&host, "chunk").len();
        assert!(first > 0, "the diff was sent");
        plugin.handle(VIEW, action(expand), &ctx).unwrap();
        plugin.handle(VIEW, action(expand), &ctx).unwrap();
        assert!(
            messages(&host, "chunk").len() > first,
            "the diff of a file that was opened again is sent again"
        );
    }

    #[test]
    fn every_git_action_is_listed_in_the_command_area() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        for raw in [
            r#"{"t":"act","id":"stage","path":"README.md","msg":""}"#,
            r#"{"t":"act","id":"commit","msg":"ship"}"#,
            r#"{"t":"act","id":"pull","msg":""}"#,
            r#"{"t":"act","id":"push","value":"origin/main","msg":""}"#,
        ] {
            plugin.handle(VIEW, action(raw), &ctx).unwrap();
        }
        let log = last_message(&host, "state")["cmdlog"]
            .as_str()
            .unwrap()
            .to_owned();
        for expected in [
            "git -C /project add -- README.md",
            "git -C /project commit -m ship",
            "git -C /project pull --no-rebase",
            "git -C /project push origin HEAD:main",
        ] {
            assert!(log.contains(expected), "missing command {expected}");
        }
    }

    #[test]
    fn a_git_action_reports_when_it_is_done() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"stage","path":"README.md","request":"r1","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let done = last_message(&host, "done");
        assert_eq!(done["request"].as_str(), Some("r1"));
        assert_eq!(done["project"].as_str(), Some("/project"));
    }

    #[test]
    fn a_timed_out_commit_still_refreshes_the_file_lists() {
        let status = Arc::new(Mutex::new(" M README.md\0".to_owned()));
        let runtime_status = Arc::clone(&status);
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "vcs.read",
            "events",
            "process:git",
            "storage",
            "clipboard",
            "process:claude",
            "process:codex",
        ]);
        host.on_process("git", move |args, _| {
            let args = git_args(&args);
            if args.first().map(String::as_str) == Some("commit") {
                // The host timed out, but the commit landed before it did.
                *runtime_status.lock().unwrap() = String::new();
                return Err(Error::Failed("git timed out after 4.7472542s".into()));
            }
            let output = match args.first().map(String::as_str) {
                Some("status") => runtime_status.lock().unwrap().clone(),
                Some("rev-parse") => "master\n".to_owned(),
                Some("for-each-ref") => {
                    if args.iter().any(|arg| arg.as_str() == "refs/remotes/") {
                        String::new()
                    } else {
                        "master\n".to_owned()
                    }
                }
                Some("var") => "fanjx <f@example.com> 1700000000 +0000\n".to_owned(),
                _ => String::new(),
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: output,
                stderr: String::new(),
            })
        });
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        assert!(
            paths_in_group(&host, "wd")
                .iter()
                .any(|path| path == "README.md"),
            "the file starts in the working group"
        );

        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"commit","msg":"ship"}"#),
                &ctx,
            )
            .unwrap();
        let state = last_message(&host, "state");
        assert!(
            state["status"]
                .as_str()
                .unwrap()
                .contains("git timed out after 4.7472542s"),
            "the timeout is still reported"
        );
        assert!(
            !paths_in_group(&host, "wd")
                .iter()
                .any(|path| path == "README.md"),
            "the timed-out commit still refreshed the working files"
        );
    }

    #[test]
    fn a_failed_action_also_reports_done() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"stage-hunk","request":"r2","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert!(
            state_of(&plugin).error.is_some(),
            "the error is still shown in the page"
        );
        assert_eq!(last_message(&host, "done")["request"].as_str(), Some("r2"));
    }

    #[test]
    fn the_redundant_summary_and_last_command_are_not_shown() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"stage","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let state = last_message(&host, "state");
        assert_eq!(
            last_message(&host, "summary")["html"].as_str(),
            Some(""),
            "the counts and the included paths are not shown twice"
        );
        assert!(
            !state["status"].as_str().unwrap().contains("git add"),
            "the last command is not repeated under the composer"
        );
        assert!(
            state["cmdlog"]
                .as_str()
                .unwrap()
                .contains("git -C /project add -- README.md"),
            "the full command log is still shown"
        );
    }

    #[test]
    fn the_state_is_keyed_by_project_root() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            state_of(&plugin).expanded,
            vec![(Section::Working, "README.md".to_owned())]
        );

        // Another project has its own state: the files of the first one are
        // not shown for it.
        host.set_project_root(Some("/other"));
        let other = host.invocation();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &other)
            .unwrap();
        let other_state = &plugin
            .projects
            .get(&key("/other"))
            .expect("the state of the other project")
            .state;
        assert!(
            other_state.expanded.is_empty(),
            "the state of the other project has nothing of the first one"
        );
        let state = last_message(&host, "state");
        assert_eq!(
            state["project"].as_str(),
            Some("/other"),
            "the state names the project it belongs to"
        );

        // The first project still has its own state.
        host.set_project_root(Some("/project"));
        let back = host.invocation();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &back)
            .unwrap();
        assert_eq!(
            state_of(&plugin).expanded,
            vec![(Section::Working, "README.md".to_owned())],
            "the state of the first project is still there"
        );
    }

    #[test]
    fn the_document_names_the_project() {
        let host = install_git_mock();
        host.set_project_root(Some("/other"));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        let html = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        assert!(
            html.contains("data-project=\"/other\""),
            "the page knows which project it shows"
        );
    }

    #[test]
    fn the_unchanged_context_is_only_sent_when_it_is_opened() {
        let host = install_git_mock_with(PATCH_WITH_CONTEXT);
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let html: String = messages(&host, "chunk")
            .iter()
            .map(|chunk| chunk["html"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert!(html.contains("data-expand-ctx"), "the block is collapsed");
        assert!(
            !html.contains("data-line=\"0\""),
            "the unchanged lines are not sent with the diff"
        );

        // The user opens the block: the lines come then.
        plugin
            .handle(
                VIEW,
                action(
                    r#"{"t":"act","id":"expand-ctx","sec":"wd","path":"README.md","hunk":0,"from":0,"to":5,"msg":""}"#,
                ),
                &ctx,
            )
            .unwrap();
        let context = last_message(&host, "ctx");
        assert_eq!(context["from"].as_u64(), Some(0));
        assert_eq!(context["to"].as_u64(), Some(5));
        let html = context["html"].as_str().unwrap();
        assert!(html.contains("data-line=\"0\""), "the lines are sent now");
        assert!(html.contains("data-line=\"4\""));
    }

    fn repositories(paths: &[&str]) -> Vec<RepositoryInfo> {
        paths
            .iter()
            .map(|path| RepositoryInfo {
                root: (*path).into(),
                ..RepositoryInfo::default()
            })
            .collect()
    }

    fn repo_state<'a>(plugin: &'a Merge, root: &str, repo: &str) -> &'a State {
        &plugin
            .projects
            .get(&(root.to_owned(), repo.to_owned()))
            .expect("the state of the repository")
            .state
    }

    #[test]
    fn several_repositories_in_one_folder_are_offered_by_relative_path() {
        let host = install_git_mock();
        host.set_vcs_repositories(repositories(&[
            "/project/team/zebra",
            "/project/team/alpha",
            "/parent",
        ]));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let state = last_message(&host, "state");
        assert_eq!(state["repo"].as_str(), Some("team/alpha"));
        assert_eq!(state["repo_label"].as_str(), Some("team/alpha"));
        let menu = state["repo_menu"].as_str().unwrap();
        assert!(menu.contains(r#"data-act="switch-repo""#));
        assert!(menu.contains(r#"data-value="team/alpha""#));
        assert!(menu.contains(r#"data-value="team/zebra""#));
        assert!(menu.contains(r#"title="/project/team/alpha""#));
        assert!(
            !menu.contains("/parent"),
            "a repository enclosing the folder is not a subproject"
        );
        assert!(
            host.process_runs()
                .iter()
                .any(|run| run.args[1] == "/project/team/alpha"),
            "git runs in the chosen worktree"
        );
    }

    #[test]
    fn switching_repository_keeps_each_repositorys_state() {
        let host = install_git_mock();
        host.set_vcs_repositories(repositories(&["/project/a", "/project/b"]));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            repo_state(&plugin, "/project", "/project/a").expanded,
            vec![(Section::Working, "README.md".to_owned())]
        );

        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"switch-repo","value":"b","request":"r9","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(last_message(&host, "state")["repo"].as_str(), Some("b"));
        assert_eq!(last_message(&host, "done")["request"].as_str(), Some("r9"));
        assert!(
            repo_state(&plugin, "/project", "/project/b")
                .expanded
                .is_empty()
        );
        assert!(host.process_runs().iter().any(|run| {
            run.args[1] == "/project/b"
                && git_args(&run.args).first().map(String::as_str) == Some("status")
        }));

        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"switch-repo","value":"a","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            repo_state(&plugin, "/project", "/project/a").expanded,
            vec![(Section::Working, "README.md".to_owned())],
            "the other repository did not lose its expanded file"
        );
    }

    #[test]
    fn the_selected_repository_owns_paths_and_the_commit_draft() {
        let host = install_git_mock();
        host.set_vcs_repositories(repositories(&["/project/a", "/project/b"]));
        host.set_commit_draft(Some(CommitDraft {
            message: "draft".into(),
            changes: vec![
                CommitChange {
                    repository: "/project/a".into(),
                    path: "/project/a/a.rs".into(),
                    ..CommitChange::default()
                },
                CommitChange {
                    repository: "/project/b".into(),
                    path: "/project/b/b.rs".into(),
                    ..CommitChange::default()
                },
            ],
            ..CommitDraft::default()
        }));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"switch-repo","value":"b","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let included = last_message(&host, "state")["included"].as_u64();
        assert_eq!(
            included,
            Some(1),
            "only the selected repository's draft is counted"
        );
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"open-in-editor","path":"README.md","line":3,"msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert!(
            host.opened_locations()
                .iter()
                .any(|(path, _, _)| path == "/project/b/README.md"),
            "a file of the selected repository opens in that repository"
        );
    }

    #[test]
    fn a_draft_of_another_repository_does_not_prefill_the_message() {
        let host = install_git_mock();
        host.set_vcs_repositories(repositories(&["/project/a", "/project/b"]));
        host.set_commit_draft(Some(CommitDraft {
            message: "only A".into(),
            changes: vec![CommitChange {
                repository: "/project/a".into(),
                path: "/project/a/a.rs".into(),
                ..CommitChange::default()
            }],
            ..CommitDraft::default()
        }));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"switch-repo","value":"b","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            last_message(&host, "state")["message"].as_str(),
            Some(""),
            "the draft of A is not shown for B"
        );
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"switch-repo","value":"a","msg":""}"#),
                &ctx,
            )
            .unwrap();
        assert_eq!(
            last_message(&host, "state")["message"].as_str(),
            Some("only A")
        );
    }

    #[test]
    fn the_dropdowns_hide_after_a_choice() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        let html = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        assert!(html.contains(r#"data-repos"#));
        assert!(html.contains(r#"id="repo-menu""#));
        assert!(html.contains(r#"id="branch-menu""#));
        assert!(
            html.contains("branchMenu.hidden=true") && html.contains("repoMenu.hidden=true"),
            "choosing an item closes both dropdowns"
        );
    }

    #[test]
    fn pull_and_push_raise_the_call_budget_with_a_task() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        for id in ["pull", "push"] {
            let raw = format!(r#"{{"t":"act","id":"{id}","msg":""}}"#);
            plugin.handle(VIEW, action(&raw), &ctx).unwrap();
        }
        let tasks = host.tasks();
        assert_eq!(tasks.len(), 2, "one task for each network action");
        assert!(tasks[0].title.contains("Pull"));
        assert!(tasks[1].title.contains("Push"));
        assert!(tasks.iter().all(|task| task.reports.len() >= 2));
        assert!(tasks.iter().all(|task| task.ended));
    }

    #[test]
    fn expanding_many_files_runs_one_diff_per_section() {
        let host = install_git_mock_with(FULL_DIFF);
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        for raw in [
            r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#,
            r#"{"t":"act","id":"expand","sec":"staged","path":"lib.rs","msg":""}"#,
        ] {
            plugin.handle(VIEW, action(raw), &ctx).unwrap();
        }
        assert_eq!(
            diff_runs(&host),
            2,
            "one full diff per section, not one process per file"
        );
        let inline = messages(&host, "inline");
        assert!(inline.iter().any(|item| item["path"] == "README.md"));
        assert!(inline.iter().any(|item| item["path"] == "lib.rs"));
        let html: String = messages(&host, "chunk")
            .iter()
            .map(|chunk| chunk["html"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert!(html.contains("new"), "the working file's diff is split out");
        assert!(
            html.contains("after"),
            "the staged file's diff is split out"
        );
    }

    #[test]
    fn an_oversized_diff_offers_the_editor_instead_of_rows() {
        let mut diff = String::from(
            "diff --git a/README.md b/README.md\n--- a/README.md\n+++ b/README.md\n@@ -1 +1 @@\n+",
        );
        diff.push_str(&"x".repeat(MAX_DIFF_BYTES + 1));
        diff.push('\n');
        let host = install_git_mock_with(&diff);
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"README.md","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let html: String = messages(&host, "chunk")
            .iter()
            .map(|chunk| chunk["html"].as_str().unwrap_or_default().to_owned())
            .collect();
        assert!(html.contains("diff-limit"));
        assert!(html.contains(r#"data-act="open-in-editor""#));
        assert!(!html.contains(r#"data-act="stage-hunk""#));
    }

    #[test]
    fn a_pull_conflict_is_shown_in_the_error_box() {
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "vcs.read",
            "events",
            "process:git",
            "storage",
            "clipboard",
            "process:claude",
            "process:codex",
        ]);
        host.on_process("git", move |args, _| {
            let args = git_args(&args);
            let (status, stdout) = match args.first().map(String::as_str) {
                Some("pull") => (
                    Some(1),
                    "CONFLICT (content): Merge conflict in README.md\n".to_owned(),
                ),
                Some("status") => (Some(0), " M README.md\0".to_owned()),
                Some("rev-parse") => (
                    Some(0),
                    if args.iter().any(|arg| arg.as_str() == "@{upstream}") {
                        "origin/master\n".to_owned()
                    } else {
                        "master\n".to_owned()
                    },
                ),
                Some("for-each-ref") => (
                    Some(0),
                    if args.iter().any(|arg| arg.as_str() == "refs/remotes/") {
                        "origin/master\n".to_owned()
                    } else {
                        "master\n".to_owned()
                    },
                ),
                Some("var") => (
                    Some(0),
                    "fanjx <f@example.com> 1700000000 +0000\n".to_owned(),
                ),
                _ => (Some(0), String::new()),
            };
            Ok(ProcessOutput {
                status,
                stdout,
                stderr: String::new(),
            })
        });
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"pull","value":"origin/main","msg":""}"#),
                &ctx,
            )
            .unwrap();
        let state = last_message(&host, "state");
        assert!(
            state["status"]
                .as_str()
                .unwrap()
                .contains("CONFLICT (content)"),
            "the conflict is sent to the error box"
        );
        assert!(
            state_of(&plugin)
                .error
                .as_deref()
                .unwrap()
                .contains("CONFLICT (content)")
        );
    }

    #[test]
    fn the_view_refresh_button_rereads_the_status() {
        let status = Arc::new(Mutex::new("M  README.md\0".to_owned()));
        let host = install_git_mock_with_status(Arc::clone(&status));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let before = status_runs(&host);
        assert!(
            !paths_in_group(&host, "wd")
                .iter()
                .any(|path| path == "README.md"),
            "a staged-only file starts outside the working group"
        );

        *status.lock().unwrap() = "MM README.md\0".to_owned();
        plugin
            .handle(VIEW, ViewEvent::Button("refresh".into()), &ctx)
            .unwrap();

        assert!(status_runs(&host) > before, "the button re-runs git status");
        assert!(
            paths_in_group(&host, "wd")
                .iter()
                .any(|path| path == "README.md"),
            "the edited file is added to the working group"
        );
    }

    #[test]
    fn reopening_the_view_rereads_the_status() {
        let status = Arc::new(Mutex::new("M  README.md\0".to_owned()));
        let host = install_git_mock_with_status(Arc::clone(&status));
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        let before = status_runs(&host);

        *status.lock().unwrap() = "MM README.md\0".to_owned();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();

        assert!(status_runs(&host) > before, "reopening re-runs git status");
        assert!(
            paths_in_group(&host, "wd")
                .iter()
                .any(|path| path == "README.md"),
            "the edited file is added to the working group"
        );
    }

    #[test]
    fn a_git_quoted_utf8_path_gets_its_worktree_diff_in_the_view() {
        // A staged file that was edited again: git status -z reports the real
        // UTF-8 name, while the default core.quotePath=true quotes the diff
        // header as octal UTF-8 bytes.
        let diff = concat!(
            "diff --git \"a/\\344\\270\\255\\346\\226\\207.txt\" \"b/\\344\\270\\255\\346\\226\\207.txt\"\n",
            "--- \"a/\\344\\270\\255\\346\\226\\207.txt\"\n",
            "+++ \"b/\\344\\270\\255\\346\\226\\207.txt\"\n",
            "@@ -1 +1 @@\n",
            "-before\n",
            "+AFTER_CONTENT_SENTINEL\n",
        );
        let host = install_git_mock_with_status_and_diff("MM 中文.txt\0", diff);
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"ready"}"#), &ctx)
            .unwrap();
        assert!(
            paths_in_group(&host, "wd")
                .iter()
                .any(|path| path == "中文.txt"),
            "the quoted path must match the status path"
        );

        plugin
            .handle(
                VIEW,
                action(r#"{"t":"act","id":"expand","sec":"wd","path":"中文.txt","msg":""}"#),
                &ctx,
            )
            .unwrap();

        let html: String = messages(&host, "chunk")
            .iter()
            .map(|chunk| chunk["html"].as_str().unwrap_or_default())
            .collect();
        assert!(
            html.contains("AFTER_CONTENT_SENTINEL"),
            "the full diff must be split to the real UTF-8 path"
        );
        assert!(html.contains(r#"data-act="stage-hunk""#));
        assert!(!html.contains("No changes"));
    }
}
