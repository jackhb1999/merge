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
        }
    }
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
            let built = build_partial_patch(&patch, hunk, selected)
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
                            patch: &patch,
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
                        patch: &patch,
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
        _ctx: &Invocation,
        _arg: Option<&str>,
    ) -> Result<Option<String>, Error> {
        match id {
            "refresh" => {
                host::refresh_view(VIEW);
                Ok(Some("Merge refreshed.".into()))
            }
            "open" => {
                host::reveal_view(VIEW)?;
                Ok(None)
            }
            _ => Err(Error::NotFound(format!("command {id}"))),
        }
    }

    fn handle_events(&mut self, events: &[Event], _ctx: &Invocation) {
        if events
            .iter()
            .any(|event| matches!(event, Event::VcsChanged(_)))
        {
            host::refresh_view(VIEW);
        }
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
        let Some(project) = ctx.project() else {
            return Ok(View::message(strings.no_project));
        };

        let mut git = Git::new(&project);
        let entries = match git.status() {
            Ok(entries) => entries,
            Err(error) => {
                let message = format!("{} {error}", strings.git_unavailable);
                self.record_commands(std::mem::take(&mut git.commands));
                return Ok(View::message(&message).status("Git is unavailable"));
            }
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
        let file_diffs: Vec<FileDiff<'_>> = patches
            .iter()
            .map(|(section, path, patch)| FileDiff {
                section: *section,
                path: path.as_str(),
                patch,
            })
            .collect();

        // Seed the log once with the reads that built the first view. Action
        // commands are appended afterwards and stay visible across refreshes.
        let read_commands = std::mem::take(&mut git.commands);
        if self.state.command_log.is_empty() {
            self.record_commands(read_commands);
        }

        let html = ui::render(&RenderInput {
            strings,
            branch: &branch,
            branches: &branches,
            author: &author,
            entries: &entries,
            message: &self.state.message,
            active_tab: &self.state.active_tab,
            active_file: active_file.clone(),
            expanded: &self.state.expanded,
            file_diffs: &file_diffs,
            hide_whitespace: self.state.hide_whitespace,
            word_wrap: self.state.word_wrap,
            included_paths: &included,
            commands: &self.state.command_log,
            error: self.state.error.as_deref(),
            info: self.state.info.as_deref(),
        });

        let working = entries.iter().filter(|entry| entry.working()).count();
        let staged = entries.iter().filter(|entry| entry.staged()).count();
        let status = format!(
            "{} {} · {} {} · {} {}",
            working,
            strings.working_directory,
            staged,
            strings.staged_files,
            included.len(),
            strings.included_in_commit
        );
        Ok(View::new(Body::Html(html))
            .button(Button::new("refresh", strings.refresh).icon("refresh"))
            .status(&status))
    }

    fn handle(&mut self, view: &str, event: ViewEvent, ctx: &Invocation) -> Result<(), Error> {
        if view != VIEW {
            return Ok(());
        }
        match event {
            ViewEvent::Button(id) if id == "refresh" => host::refresh_view(VIEW),
            ViewEvent::Message(raw) => {
                let Some(message) = protocol::parse(&raw) else {
                    return Ok(());
                };
                match message {
                    // Typing must not re-render: that would drop keyboard focus.
                    Message::Text(text) => self.state.message = text,
                    Message::Tab { key } => {
                        self.state.active_tab = key;
                        host::refresh_view(VIEW);
                    }
                    Message::Select { section, path } => {
                        self.state.active_tab = format!("{}:{}", section.key(), path);
                        host::refresh_view(VIEW);
                    }
                    Message::Action(action) => {
                        self.state.message = action.message.clone();
                        self.state.error = None;
                        self.state.info = None;
                        // Pure view state and editor/clipboard side effects do
                        // not need a re-render, which would flash the frame.
                        let refresh = !matches!(
                            action.id.as_str(),
                            "branches"
                                | "toggle-all"
                                | "expand"
                                | "word-wrap"
                                | "copy"
                                | "open-in-editor"
                        );
                        if let Err(error) = self.apply_action(&action, ctx) {
                            self.state.error = Some(error.to_string());
                        }
                        if refresh {
                            host::refresh_view(VIEW);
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

    fn action(raw: &str) -> ViewEvent {
        ViewEvent::Message(raw.into())
    }

    #[test]
    fn renders_branch_controls_badges_and_empty_diffs() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        let html = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        assert!(html.contains("⑂ master"));
        assert!(html.contains("data-branches"));
        assert!(html.contains("data-act=\"pull\""));
        assert!(html.contains("data-act=\"push\""));
        assert!(html.contains(">M<"));
        assert!(html.contains(">S<"));
        assert!(html.contains("Commit 1 file"));
        assert!(
            !html.contains("data-act=\"stage-hunk\""),
            "no inline diff until expanded"
        );
        assert!(html.contains("git status --porcelain=v1"));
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
        let html = html_of(plugin.render(VIEW, None, &ctx).unwrap());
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
    fn typing_does_not_refresh_and_vcs_changes_do() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"msg","v":"hello"}"#), &ctx)
            .unwrap();
        assert!(host.refreshed_views().is_empty());
        assert_eq!(plugin.state.message, "hello");
        plugin.handle_events(&[Event::VcsChanged("/project".into())], &ctx);
        assert_eq!(host.refreshed_views(), vec![VIEW]);
    }

    #[test]
    fn commands_reveal_and_refresh_the_view() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin.run_command("open", &ctx, None).unwrap();
        assert_eq!(host.revealed_views(), vec![VIEW]);
        plugin.run_command("refresh", &ctx, None).unwrap();
        assert_eq!(host.refreshed_views(), vec![VIEW]);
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
        let html = html_of(Merge::default().render(VIEW, None, &ctx).unwrap());
        assert!(html.contains("Add index to readme"));
    }

    #[test]
    fn a_file_tab_shows_only_the_files_content() {
        let host = install_git_mock();
        let ctx = host.invocation();
        let mut plugin = Merge::default();
        plugin
            .handle(VIEW, action(r#"{"t":"tab","key":"wd:README.md"}"#), &ctx)
            .unwrap();
        let html = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        assert!(!html.contains("Working Directory"));
        assert!(!html.contains("Staged Files"));
        assert!(html.contains("data-act=\"stage-hunk\""));
        assert!(html.contains("README.md"));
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
        let html = html_of(plugin.render(VIEW, None, &ctx).unwrap());
        for expected in [
            "git add -- README.md",
            "git commit -m ship",
            "git pull",
            "git push",
        ] {
            assert!(html.contains(expected), "missing command {expected}");
        }
    }
}
