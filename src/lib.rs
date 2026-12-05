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
        let mut patches: Vec<(Section, String, Patch)> = Vec::new();
        for (section, path) in &keys {
            let diff = git
                .diff(path, *section, self.state.hide_whitespace)
                .unwrap_or_default();
            patches.push((*section, path.clone(), parse_patch(&diff)));
        }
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
        let file_diffs: Vec<FileDiff<'_>> = snapshot
            .patches
            .iter()
            .map(|(section, path, patch)| FileDiff {
                section: *section,
                path: path.as_str(),
                file: patch.first(),
            })
            .collect();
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
            file_diffs: &file_diffs,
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
                "t": "state",
                "tab": self.state.active_tab.clone(),
                "content": format!(
                    r#"<div class="empty">{}</div>"#,
                    ui::escape(strings.no_project)
                ),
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
            "content": regions.content,
            "cmdlog": regions.cmdlog,
            "author": regions.author,
            "message": self.state.message.clone(),
        });
        host::post_view_message(VIEW, &payload.to_string())?;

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

    /// Send the content of the active tab, when the user opens another file.
    fn push_content(&mut self, ctx: &Invocation) -> Result<(), Error> {
        let Some(project) = ctx.project() else {
            return Ok(());
        };
        let mut git = Git::new(&project);
        let snapshot = self.snapshot(&mut git);
        let regions = self.regions(&snapshot);
        let payload = serde_json::json!({
            "t": "tab",
            "key": self.state.active_tab.clone(),
            "content": regions.content,
        });
        host::post_view_message(VIEW, &payload.to_string())?;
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
                let Some(project) = ctx.project() else {
                    return Ok(());
                };
                let mut git = Git::new(&project);
                let entries = git.status()?;
                let paths: Vec<String> = entries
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

                let mut files = Vec::new();
                if !all {
                    let options = ui::DiffOptions {
                        strings: i18n::strings(&host::locale()),
                        word_wrap: self.state.word_wrap,
                    };
                    for path in &paths {
                        let diff = git
                            .diff(path, section, self.state.hide_whitespace)
                            .unwrap_or_default();
                        let patch = parse_patch(&diff);
                        let file = FileDiff {
                            section,
                            path: path.as_str(),
                            file: patch.first(),
                        };
                        let html = ui::render_inline_diff(&options, &file);
                        files.push(serde_json::json!({ "path": path, "html": html }));
                    }
                }
                self.record_commands(std::mem::take(&mut git.commands));
                let payload = serde_json::json!({
                    "t": "inline-all",
                    "sec": section.key(),
                    "open": !all,
                    "files": files,
                });
                host::post_view_message(VIEW, &payload.to_string())?;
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
                let open = match self.state.expanded.iter().position(|item| *item == key) {
                    Some(index) => {
                        self.state.expanded.remove(index);
                        false
                    }
                    None => {
                        self.state.expanded.push(key);
                        true
                    }
                };
                let mut html = String::new();
                if open {
                    let Some(project) = ctx.project() else {
                        return Ok(());
                    };
                    let mut git = Git::new(&project);
                    let diff = git
                        .diff(path, section, self.state.hide_whitespace)
                        .unwrap_or_default();
                    let patch = parse_patch(&diff);
                    let file = FileDiff {
                        section,
                        path,
                        file: patch.first(),
                    };
                    let options = ui::DiffOptions {
                        strings: i18n::strings(&host::locale()),
                        word_wrap: self.state.word_wrap,
                    };
                    html = ui::render_inline_diff(&options, &file);
                    self.record_commands(std::mem::take(&mut git.commands));
                }
                // Incremental update: the frame keeps its scroll and focus.
                let payload = serde_json::json!({
                    "t": "inline",
                    "sec": section.key(),
                    "path": path,
                    "open": open,
                    "html": html,
                });
                host::post_view_message(VIEW, &payload.to_string())?;
                return Ok(());
            }
            "hide-whitespace" => {
                self.state.hide_whitespace = !self.state.hide_whitespace;
                return Ok(());
            }
            "word-wrap" => {
                self.state.word_wrap = !self.state.word_wrap;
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
                        self.push_content(ctx)?;
                    }
                    Message::Select { section, path } => {
                        self.state.active_tab = format!("{}:{}", section.key(), path);
                        self.push_content(ctx)?;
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
        let host = MockHost::install().with_capabilities(&[
            "project.read",
            "vcs.read",
            "events",
            "process:git",
            "clipboard",
        ]);
        host.on_process("git", |args, _| {
            let output = match args.first().map(String::as_str) {
                Some("status") => " M README.md\0M  lib.rs\0",
                Some("rev-parse") => "master\n",
                Some("for-each-ref") => "main\nmaster\n",
                Some("var") => "fanjx <f@example.com> 1700000000 +0000\n",
                Some("diff") => PATCH,
                _ => "",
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
        let needle = format!("\"t\":\"{kind}\"");
        let text = host
            .view_messages()
            .into_iter()
            .filter(|(view, _)| view == VIEW)
            .map(|(_, text)| text)
            .filter(|text| text.contains(&needle))
            .next_back()
            .unwrap_or_default();
        serde_json::from_str(&text).unwrap_or(serde_json::Value::Null)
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
            "content",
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
        assert!(
            !state["content"].as_str().unwrap().contains("stage-hunk"),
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
        let html = inline["html"].as_str().unwrap();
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
            last_message(&host, "state")["content"].is_string(),
            "the refresh sends the state to the page"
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
        let content = tab["content"].as_str().unwrap();
        assert!(!content.contains("Working Directory"));
        assert!(!content.contains("Staged Files"));
        assert!(content.contains("data-act=\"stage-hunk\""));
        assert!(content.contains("README.md"));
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
        assert!(host.view_messages().iter().any(|(view, text)| {
            view.as_str() == VIEW && text.contains("inline-all") && text.contains("\"open\":true")
        }));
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
