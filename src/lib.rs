//! Merge — a precise Git commit side bar for OpenIDEA.
//!
//! The view is a themed HTML body: a switchable branch header with pull/push,
//! tabs with M/S badges, a commit message box, and Working Directory / Staged
//! Files groups whose file triangles expand an inline diff. Hunks can be
//! staged, unstaged or discarded as a whole or line by line. Git state comes
//! from the approved `git` process; the IDE's pending commit draft is read
//! through `vcs.read`.

mod git;
mod highlight;
mod i18n;
mod protocol;
mod ui;

use git::{Entry, Git, Patch, PatchAction, Section, build_partial_patch, parse_patch};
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
    info: Option<String>,
    /// Whether the page asked for the state, so the view is open.
    view_ready: bool,
    /// The status line of the last read.
    status: String,
    /// The files of the last read, so a click does not need the status again.
    entries: Vec<Entry>,
    /// The diffs that were read, so a click does not run `git diff` again.
    diffs: Vec<(Section, String, Patch)>,
    /// Whether the diffs must be read again.
    diffs_dirty: bool,
    /// What the page already shows, so only the changed parts are sent.
    sent: Sent,
}

/// What the page shows, so only what changed is sent to it.
///
/// Sending the whole view on every click rebuilt the page and made it flash;
/// the page patches the parts that changed instead.
#[derive(Debug, Default)]
struct Sent {
    /// `summary` or `tab`: the mode of the content region.
    mode: Option<&'static str>,
    /// The markup of the summary box.
    summary: String,
    /// The groups: the section, the header and the files.
    groups: Vec<(Section, String, Vec<(String, String, bool)>)>,
    /// The diffs that were sent: the section, the path and the markup.
    inlines: Vec<(Section, String, String)>,
    /// The file a tab shows: the section, the path and the row.
    tab: Option<(Section, String, String)>,
}

impl Sent {
    /// The files of a group that were sent.
    fn group(&self, section: Section) -> Option<&Vec<(String, String, bool)>> {
        self.groups
            .iter()
            .find(|(sec, _, _)| *sec == section)
            .map(|(_, _, files)| files)
    }

    /// Remember the files of a group.
    fn set_group(&mut self, section: Section, head: String, files: Vec<(String, String, bool)>) {
        self.groups.retain(|(sec, _, _)| *sec != section);
        self.groups.push((section, head, files));
    }

    /// The markup of a diff that was sent.
    fn inline(&self, section: Section, path: &str) -> Option<&String> {
        self.inlines
            .iter()
            .find(|(sec, p, _)| *sec == section && p == path)
            .map(|(_, _, html)| html)
    }

    /// Remember the markup of a diff.
    fn set_inline(&mut self, section: Section, path: &str, html: String) {
        self.inlines
            .retain(|(sec, p, _)| !(*sec == section && p == path));
        self.inlines.push((section, path.to_owned(), html));
    }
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
            info: None,
            view_ready: false,
            status: String::new(),
            entries: Vec::new(),
            diffs: Vec::new(),
            diffs_dirty: true,
            sent: Sent::default(),
        }
    }
}

/// Everything the view shows, read from the repository.
struct Snapshot {
    entries: Vec<Entry>,
    branch: String,
    branches: Vec<String>,
    author: String,
    included: Vec<String>,
    active_file: Option<(Section, String)>,
    patches: Vec<(Section, String, Patch)>,
    /// Why the repository could not be read, if it could not.
    failure: Option<String>,
}

#[derive(Default)]
pub struct Merge {
    state: State,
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
        "pull" => git.pull()?,
        "push" => git.push()?,
        "stage" => git.stage(&[required_path(action)?.to_owned()])?,
        "unstage" => git.unstage(&[required_path(action)?.to_owned()])?,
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

impl Merge {
    /// Read the repository for the view.
    fn snapshot(&mut self, git: &mut Git<'_>) -> Snapshot {
        let strings = i18n::strings(&host::locale());
        let (entries, failure) = match git.status() {
            Ok(entries) => (entries, None),
            Err(error) => (
                Vec::new(),
                Some(format!("{} {error}", strings.git_unavailable)),
            ),
        };
        let branch = git.branch().unwrap_or_else(|_| "(unknown)".into());
        let branches = git.branches().unwrap_or_default();
        let author = git.author().unwrap_or_default();

        // `vcs.read`: the commit the IDE is preparing right now.
        let mut included: Vec<String> = Vec::new();
        if let Ok(Some(draft)) = host::pending_commit() {
            if self.state.message.is_empty() {
                self.state.message = draft.message;
            }
            included = draft
                .changes
                .into_iter()
                .map(|change| change.path)
                .collect();
        }

        self.state
            .expanded
            .retain(|(section, path)| find_entry(&entries, *section, path).is_some());

        // A file tab shows only that file, so its diff is needed even when the
        // file is not expanded in the Summary list.
        let active_file = self
            .state
            .active_tab
            .split_once(':')
            .and_then(|(key, path)| {
                Section::from_key(key).map(|section| (section, path.to_owned()))
            })
            .filter(|(section, path)| find_entry(&entries, *section, path).is_some());
        let mut keys = self.state.expanded.clone();
        if let Some(key) = &active_file
            && !keys.contains(key)
        {
            keys.push(key.clone());
        }

        // The diffs are read again only when the repository changed or when a
        // file was opened for the first time: a click must not run `git diff`
        // for every file that is expanded.
        let mut cache = std::mem::take(&mut self.state.diffs);
        if self.state.diffs_dirty {
            cache.clear();
            self.state.diffs_dirty = false;
        }
        for (section, path) in &keys {
            if cache.iter().any(|(s, p, _)| s == section && p == path) {
                continue;
            }
            let diff = git
                .diff(path, *section, self.state.hide_whitespace)
                .unwrap_or_default();
            cache.push((*section, path.clone(), parse_patch(&diff)));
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
        self.state.diffs = cache;
        self.state.entries = entries.clone();
        Snapshot {
            entries,
            branch,
            branches,
            author,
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
            author: &snapshot.author,
            entries: &snapshot.entries,
            message: &self.state.message,
            active_tab: &self.state.active_tab,
            active_file: snapshot.active_file.clone(),
            expanded: &self.state.expanded,
            hide_whitespace: self.state.hide_whitespace,
            word_wrap: self.state.word_wrap,
            included_paths: &snapshot.included,
            commands: &self.state.command_log,
            error: self.state.error.as_deref(),
            info: self.state.info.as_deref(),
        })
    }

    /// The counts shown in the status line of the tool window.
    fn status_line(&mut self, snapshot: &Snapshot) -> String {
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

    /// Send the whole state to the page.
    ///
    /// The document of the view never changes, so the IDE keeps the frame
    /// instead of reloading it: the view updates in place and does not flash.
    fn push_state(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let strings = i18n::strings(&host::locale());
        let Some(project) = ctx.project() else {
            let payload = serde_json::json!({
                "t": "summary",
                "html": format!(r#"<div class="empty">{}</div>"#, ui::escape(strings.no_project)),
            });
            host::post_view_message(VIEW, &payload.to_string())?;
            return Ok(());
        };

        let mut git = Git::new(&project);
        let snapshot = self.snapshot(&mut git);
        if let Some(failure) = &snapshot.failure {
            self.state.error = Some(failure.clone());
        }

        // Seed the log once with the reads that built the first view. Action
        // commands are appended afterwards and stay visible across refreshes.
        let read_commands = std::mem::take(&mut git.commands);
        if self.state.command_log.is_empty() {
            self.record_commands(read_commands);
        }

        let regions = self.regions(&snapshot);
        let payload = serde_json::json!({
            "t": "state",
            "tab": self.state.active_tab.clone(),
            "branch": regions.branch,
            "branch_menu": regions.branch_menu,
            "ctx": regions.ctx,
            "tabs": regions.tabs,
            "commit": regions.commit,
            "cursor": regions.cursor,
            "status": regions.status,
            "cmdlog": regions.cmdlog,
            "author": regions.author,
            "message": self.state.message.clone(),
        });
        host::post_view_message(VIEW, &payload.to_string())?;

        // The content region: the summary with the groups, or the file a tab
        // shows. Only the parts that changed are sent.
        self.push_content(&snapshot, &regions)?;

        // The status line of the tool window shows the counts. Asking for a
        // new render is safe: the document is the same, so the IDE keeps the
        // frame and the view does not flash.
        let status = self.status_line(&snapshot);
        if status != self.state.status {
            self.state.status = status;
            host::refresh_view(VIEW);
        }
        Ok(())
    }

    /// Send the content region: the summary with the groups, or the file a
    /// tab shows.
    ///
    /// The page patches its DOM, so only what changed is sent. The whole
    /// region is sent again when the mode changes, because the page rebuilds
    /// it then.
    fn push_content(&mut self, snapshot: &Snapshot, regions: &ui::Regions) -> Result<(), Error> {
        if let Some(tab) = &regions.tab {
            if self.state.sent.mode != Some("tab") {
                self.state.sent = Sent::default();
            }
            self.state.sent.mode = Some("tab");
            // The page rebuilds the region when another file is opened, so
            // the row is only sent again when it changed.
            let changed = match &self.state.sent.tab {
                Some((section, path, row)) => {
                    *section != tab.section || path != &tab.path || row != &tab.row
                }
                None => true,
            };
            if changed {
                self.state.sent.tab.clone_from(&Some((
                    tab.section,
                    tab.path.clone(),
                    tab.row.clone(),
                )));
                let payload = serde_json::json!({
                    "t": "tab",
                    "key": self.state.active_tab.clone(),
                    "sec": tab.section.key(),
                    "path": tab.path,
                    "row": tab.row,
                });
                host::post_view_message(VIEW, &payload.to_string())?;
            }
            let files = vec![(tab.section, tab.path.clone())];
            return self.push_inlines(snapshot, &files);
        }

        if self.state.sent.mode != Some("summary") {
            self.state.sent = Sent::default();
        }
        self.state.sent.mode = Some("summary");

        if self.state.sent.summary != regions.summary {
            self.state.sent.summary = regions.summary.clone();
            let payload = serde_json::json!({
                "t": "summary",
                "html": regions.summary,
            });
            host::post_view_message(VIEW, &payload.to_string())?;
        }

        for group in &regions.groups {
            let files: Vec<(String, String, bool)> = group
                .files
                .iter()
                .map(|file| (file.path.clone(), file.row.clone(), file.open))
                .collect();
            let head = group.head.clone();
            let changed = match self.state.sent.group(group.section) {
                Some(old) => *old != files,
                None => true,
            } || self
                .state
                .sent
                .groups
                .iter()
                .find(|(sec, _, _)| *sec == group.section)
                .map(|(_, old, _)| old != &head)
                .unwrap_or(true);
            if !changed {
                continue;
            }
            self.state
                .sent
                .set_group(group.section, head.clone(), files.clone());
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
        self.push_inlines(snapshot, &files)
    }

    /// Send the diffs of the files that are shown.
    ///
    /// A diff that did not change is not sent again, and a diff that is too
    /// big for one message is split over several.
    fn push_inlines(
        &mut self,
        snapshot: &Snapshot,
        files: &[(Section, String)],
    ) -> Result<(), Error> {
        // The files that are not shown any more are forgotten, so their diff
        // is sent again when they are opened again.
        self.state
            .sent
            .inlines
            .retain(|(section, path, _)| files.contains(&(*section, path.clone())));

        for (section, path) in files {
            let Some((_, _, patch)) = snapshot
                .patches
                .iter()
                .find(|(s, p, _)| s == section && p == path)
            else {
                continue;
            };
            let options = ui::DiffOptions {
                strings: i18n::strings(&host::locale()),
                word_wrap: self.state.word_wrap,
            };
            let file = FileDiff {
                section: *section,
                path: path.as_str(),
                file: patch.first(),
            };
            let fragments = ui::render_inline_fragments(&options, &file);
            let html = fragments.concat();
            if self.state.sent.inline(*section, path) == Some(&html) {
                continue;
            }
            self.state.sent.set_inline(*section, path, html);
            let payload = serde_json::json!({
                "t": "inline",
                "sec": section.key(),
                "path": path,
                "open": true,
            });
            host::post_view_message(VIEW, &payload.to_string())?;
            for chunk in ui::pack_chunks(fragments, MESSAGE_LIMIT) {
                let payload = serde_json::json!({
                    "t": "chunk",
                    "sec": section.key(),
                    "path": path,
                    "html": chunk,
                });
                host::post_view_message(VIEW, &payload.to_string())?;
            }
        }
        Ok(())
    }

    fn record_commands(&mut self, commands: Vec<String>) {
        // Every git invocation is shown, including the reads behind a view.
        self.state.command_log.extend(commands);
        let excess = self
            .state
            .command_log
            .len()
            .saturating_sub(COMMAND_LOG_LIMIT);
        if excess > 0 {
            self.state.command_log.drain(..excess);
        }
    }

    fn apply_action(&mut self, action: &Action, ctx: &Invocation) -> Result<(), Error> {
        // Actions that only change view state need no repository access.
        match action.id.as_str() {
            "toggle-all" => {
                let Some(section) = action.section else {
                    return Ok(());
                };
                // The files of the section are known from the last read; the
                // status is read again when there was none yet.
                if self.state.entries.is_empty() {
                    let Some(project) = ctx.project() else {
                        return Ok(());
                    };
                    let mut git = Git::new(&project);
                    self.state.entries = git.status()?;
                    self.record_commands(std::mem::take(&mut git.commands));
                }
                let paths: Vec<String> = self
                    .state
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
                        .all(|path| self.state.expanded.contains(&(section, path.clone())));
                if all {
                    self.state.expanded.retain(|(sec, _)| *sec != section);
                } else {
                    for path in &paths {
                        let key = (section, path.clone());
                        if !self.state.expanded.contains(&key) {
                            self.state.expanded.push(key);
                        }
                    }
                }
                // The page gets the new header and the diffs of the files.
                self.push_state(ctx)?;
                return Ok(());
            }
            "expand" => {
                let Some(section) = action.section else {
                    return Ok(());
                };
                let Ok(path) = required_path(action) else {
                    return Ok(());
                };
                let key = (section, path.to_owned());
                match self.state.expanded.iter().position(|item| *item == key) {
                    Some(index) => {
                        self.state.expanded.remove(index);
                    }
                    None => {
                        self.state.expanded.push(key);
                    }
                }
                self.push_state(ctx)?;
                return Ok(());
            }
            "hide-whitespace" => {
                self.state.hide_whitespace = !self.state.hide_whitespace;
                // The diffs are read again with the other whitespace.
                self.state.diffs_dirty = true;
                return Ok(());
            }
            "word-wrap" => {
                self.state.word_wrap = !self.state.word_wrap;
                // The page toggles the class itself, so the markup that was
                // sent stays right and must not be sent again.
                for (_, _, html) in self.state.sent.inlines.iter_mut() {
                    *html = flip_word_wrap(html);
                }
                return Ok(());
            }
            "copy" => {
                host::copy_to_clipboard(action.text.as_deref().unwrap_or(""))?;
                return Ok(());
            }
            "open-in-editor" => {
                let project = ctx
                    .project()
                    .ok_or_else(|| Error::Failed("Open a project first.".into()))?;
                let root = project.root()?;
                let relative = required_path(action)?;
                let absolute = format!("{}/{}", root.trim_end_matches(['/', '\\']), relative);
                let line = action.line.unwrap_or(1).saturating_sub(1);
                host::open_location(&absolute, line, 0)?;
                return Ok(());
            }
            _ => {}
        }

        let project = ctx
            .project()
            .ok_or_else(|| Error::Failed("Open a project first.".into()))?;
        let mut git = Git::new(&project);
        let outcome = run_git_action(
            &mut git,
            action,
            &self.state.message,
            self.state.hide_whitespace,
        );
        let last_command = git.commands.last().cloned();
        self.record_commands(std::mem::take(&mut git.commands));
        outcome?;
        // The repository changed, so the diffs must be read again.
        self.state.diffs_dirty = true;
        if action.id == "commit" {
            self.state.message.clear();
        }
        self.state.info = last_command;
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
                self.push_state(ctx)?;
                Ok(Some("Merge refreshed.".into()))
            }
            "open" => {
                host::reveal_view(VIEW)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], ctx: &Invocation) {
        if !self.state.view_ready {
            return;
        }
        if events
            .iter()
            .any(|event| matches!(event, Event::VcsChanged(_)))
        {
            // The repository changed outside the plugin, so the diffs must be
            // read again.
            self.state.diffs_dirty = true;
            // The state is sent to the page: the frame stays, so the view
            // updates in place instead of flashing.
            let _ = self.push_state(ctx);
        }
    }
}

impl Views for Merge {
    fn render(
        &mut self,
        view: &str,
        _viewport: Option<Viewport>,
        _ctx: &Invocation,
    ) -> Result<View, Error> {
        if view != VIEW {
            return Err(Error::NotFound(format!("view {view}")));
        }
        let strings = i18n::strings(&host::locale());
        // The document is the same for every state of the repository: the IDE
        // keys the frame by its document, so a changed document reloads the
        // frame and the view flashes. The state is sent as a message instead.
        let html = ui::shell(strings);
        let status = self.state.status.clone();
        Ok(View::new(Body::Html(html))
            .button(Button::new("refresh", strings.refresh).icon("refresh"))
            .status(&status))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view != VIEW {
            return Ok(());
        }
        match event {
            ViewEvent::Button(id) if id == "refresh" => self.push_state(ctx)?,
            ViewEvent::Message(raw) => {
                let Some(message) = protocol::parse(&raw) else {
                    return Ok(());
                };
                match message {
                    // The frame is ready and asks for the state.
                    Message::Ready => {
                        self.state.view_ready = true;
                        self.push_state(ctx)?;
                    }
                    // Typing must not re-render: that would drop keyboard focus.
                    Message::Text(text) => self.state.message = text,
                    Message::Tab { key } => {
                        self.state.active_tab = key;
                        self.push_state(ctx)?;
                    }
                    Message::Select { section, path } => {
                        self.state.active_tab = format!("{}:{}", section.key(), path);
                        self.push_state(ctx)?;
                    }
                    Message::Action(action) => {
                        self.state.message = action.message.clone();
                        self.state.error = None;
                        self.state.info = None;
                        if let Err(error) = self.apply_action(&action, ctx) {
                            self.state.error = Some(error.to_string());
                        }
                        // Actions that only change the view are handled in the
                        // page; the others changed the repository, so the
                        // state is sent again instead of reloading the frame.
                        if !matches!(
                            action.id.as_str(),
                            "branches"
                                | "toggle-all"
                                | "expand"
                                | "word-wrap"
                                | "copy"
                                | "open-in-editor"
                        ) {
                            self.push_state(ctx)?;
                        }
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
    use openidea_plugin::{CommitChange, CommitDraft, ProcessOutput};

    const PATCH: &str = concat!(
        "diff --git a/README.md b/README.md\n",
        "--- a/README.md\n",
        "+++ b/README.md\n",
        "@@ -1,2 +1,2 @@\n",
        " context\n",
        "-old\n",
        "+new\n",
    );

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
            "clipboard",
        ]);
        host.on_process("git", move |args, _| {
            let output = match args.first().map(String::as_str) {
                Some("status") => " M README.md\0M  lib.rs\0".to_owned(),
                Some("rev-parse") => "master\n".to_owned(),
                Some("for-each-ref") => "main\nmaster\n".to_owned(),
                Some("var") => "fanjx <f@example.com> 1700000000 +0000\n".to_owned(),
                Some("diff") => diff.clone(),
                _ => String::new(),
            };
            Ok(ProcessOutput {
                status: Some(0),
                stdout: output.into(),
                stderr: String::new(),
            })
        });
        host
    }

    fn html_of(view: View) -> String {
        match view.body {
            Body::Html(html) => html,
            other => panic!("expected HTML body, got {other:?}"),
        }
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
            .filter(|run| run.args.first().map(String::as_str) == Some("diff"))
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
            "cursor",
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
                .contains("git status --porcelain=v1")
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
        assert_eq!(plugin.state.message, "hello");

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
            plugin.state.active_tab, "summary",
            "expanding never switches tabs"
        );
        assert_eq!(
            plugin.state.expanded,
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
        assert!(plugin.state.message.is_empty());
        assert!(
            host.process_runs()
                .iter()
                .any(|run| run.args.first().map(String::as_str) == Some("commit"))
        );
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
        assert!(plugin.state.error.is_none());
        assert!(host.process_runs().iter().any(|run| {
            run.args.first().map(String::as_str) == Some("apply")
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
            r#"{"t":"act","id":"push","msg":""}"#,
        ] {
            plugin.handle(VIEW, action(raw), &ctx).unwrap();
        }
        let runs = host.process_runs();
        for expected in ["switch", "pull", "push"] {
            assert!(
                runs.iter()
                    .any(|run| run.args.first().map(String::as_str) == Some(expected)),
                "missing {expected}"
            );
        }
    }

    #[test]
    fn commands_reveal_and_refresh_the_view() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin.run_command("open", &ctx, None).unwrap();
        assert_eq!(host.revealed_views(), vec![VIEW]);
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
            plugin.state.expanded,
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
        assert!(plugin.state.expanded.is_empty());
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
        plugin.run_command("refresh", &ctx, None).unwrap();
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
        plugin.run_command("refresh", &ctx, None).unwrap();
        assert_eq!(
            diff_runs(&host),
            before,
            "the diff of a file that did not change is not read again"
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
            r#"{"t":"act","id":"push","msg":""}"#,
        ] {
            plugin.handle(VIEW, action(raw), &ctx).unwrap();
        }
        let log = last_message(&host, "state")["cmdlog"]
            .as_str()
            .unwrap()
            .to_owned();
        for expected in [
            "git add -- README.md",
            "git commit -m ship",
            "git pull",
            "git push",
        ] {
            assert!(log.contains(expected), "missing command {expected}");
        }
    }
}
